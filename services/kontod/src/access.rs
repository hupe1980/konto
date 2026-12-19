//! Customer access: invitations, passkey ceremonies, sessions and grants.
//!
//! A person gets access by an invitation: a clerk invites an account's holder, a holder
//! invites a delegate. Registering a passkey with the invitation starts the grant; signing
//! in with the passkey alone (no name typed) starts an 8-hour session. Codes and session
//! tokens are random and stored only as their SHA-256; ceremony state stays on the server,
//! for 5 minutes and one finish. Grants are read on every request, so a revoked or ended
//! delegation stops at once.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use konto_core::{AccountId, CreditorId, Digest, Refusal, RefusalKind, day, format_date_de};
use serde::Deserialize;
use serde_json::{Value, json};
use time::{Date, OffsetDateTime};
use webauthn_rs::prelude::{
    DiscoverableAuthentication, Passkey, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Uuid,
};

use crate::auth::{
    Access, Caller, Customer, Person, SESSION_COOKIE, Staff, Steward, unknown_account,
};
use crate::config::Role;
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::{AppState, Signin};
use crate::store::{Grant, Invitation, NewCredential, NewSession, PasskeyRow, Registration};

/// How long an invitation can be used.
const INVITATION_SECONDS: i64 = 14 * 24 * 3600;
/// How long a session lasts, from sign-in.
pub const SESSION_SECONDS: i64 = 8 * 3600;
/// How long a ceremony waits for its finish.
pub(crate) const CEREMONY_SECONDS: i64 = 5 * 60;
/// Open ceremonies across the deployment.
pub const MAX_CEREMONIES: i64 = 10_000;
/// The latest end of a delegation, in days after it is granted.
const MAX_DELEGATION_DAYS: i64 = 366;
/// The longest name an invitation carries.
const MAX_NAME: usize = 100;
/// The kind of an invitation and a grant that make a person staff: a clerk of the
/// creditor, for no account in particular.
pub(crate) const STAFF: &str = "clerk";
/// The account a staff invitation and grant name: none.
pub(crate) const ANY_ACCOUNT: &str = "*";

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

fn failed() -> Problem {
    refused(
        RefusalKind::SigninFailed,
        "Die Anmeldung mit dem Passkey ist fehlgeschlagen.",
    )
}

fn invalid_invitation() -> Problem {
    refused(
        RefusalKind::InvitationInvalid,
        "Der Einladungscode ist ungültig, schon verwendet oder abgelaufen.",
    )
}

fn not_signed_in() -> Problem {
    refused(
        RefusalKind::NotSignedIn,
        "Sie sind nicht angemeldet; bitte mit Ihrem Passkey anmelden.",
    )
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], Problem> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Problem::Internal)?;
    Ok(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

pub(crate) fn hash(secret: &str) -> String {
    Digest::of(secret.as_bytes()).to_string()
}

/// Crockford's base32 alphabet: no I, L, O or U, so a code read from paper types back.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A new invitation code: 160 random bits as 32 characters in groups of four.
fn new_code() -> Result<String, Problem> {
    let bytes = random::<20>()?;
    let mut bits = 0u32;
    let mut held = 0u32;
    let mut text = String::with_capacity(39);
    for byte in bytes {
        bits = (bits << 8) | u32::from(byte);
        held += 8;
        while held >= 5 {
            held -= 5;
            if text.len() % 5 == 4 {
                text.push('-');
            }
            text.push(char::from(CROCKFORD[((bits >> held) & 31) as usize]));
        }
    }
    Ok(text)
}

/// A typed code in its canonical form: case, spaces and dashes ignored, O read as 0 and
/// I or L as 1.
fn canonical(code: &str) -> String {
    let mut out = String::with_capacity(39);
    for c in code.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if out.len() % 5 == 4 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

/// An instant as `2026-11-29T14:00:00Z`.
pub(crate) fn stamp(seconds: i64) -> String {
    OffsetDateTime::from_unix_timestamp(seconds).map_or_else(
        |_| String::new(),
        |t| {
            format!(
                "{}T{:02}:{:02}:{:02}Z",
                day::format(t.date()),
                t.hour(),
                t.minute(),
                t.second()
            )
        },
    )
}

pub(crate) fn name(text: &str) -> Result<String, Problem> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_NAME || text.chars().any(char::is_control) {
        return Err(refused(
            RefusalKind::InvalidText,
            format!("Der Name muss 1 bis {MAX_NAME} Zeichen ohne Steuerzeichen haben."),
        ));
    }
    Ok(text.to_owned())
}

/// A grant is current until the end of its last day (UTC).
fn current(grant: &Grant, today: Date) -> bool {
    grant
        .ends
        .as_deref()
        .and_then(day::parse)
        .is_none_or(|ends| today <= ends)
}

fn session_cookie(token: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={SESSION_SECONDS}"
    )
}

fn cleared_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0")
}

impl AppState {
    pub(crate) fn now(&self) -> OffsetDateTime {
        self.clock.now()
    }

    /// Today in Germany, on kontod's clock.
    pub(crate) fn today(&self) -> time::Date {
        self.clock.today()
    }

    /// The real time in Unix seconds, for what other machines judge.
    pub(crate) fn transport(&self) -> i64 {
        self.clock.transport().unix_timestamp()
    }

    pub(crate) fn signin(&self) -> Result<&Signin, Problem> {
        self.signin.as_ref().ok_or_else(|| {
            refused(
                RefusalKind::SigninOff,
                "Die Anmeldung für Kunden ist hier nicht eingerichtet.",
            )
        })
    }

    /// The caller a session token belongs to, with the grants current now, at the creditor
    /// the request names (or the only one the grants are at).
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotSignedIn`] for a missing, ended or expired session.
    pub async fn session_caller(
        &self,
        token: &str,
        named: Option<&str>,
    ) -> Result<Caller, Problem> {
        if self.signin.is_none() {
            return Err(Problem::Unauthorized);
        }
        self.session_by_hash(&hash(token), named).await
    }

    async fn issue(
        &self,
        caller: &Caller,
        account: &str,
        kind: &str,
        name: String,
        ends: Option<Date>,
    ) -> Result<Value, Problem> {
        self.in_group(&caller.creditor)?;
        let code = new_code()?;
        let now = self.now().unix_timestamp();
        let invitation = Invitation {
            hash: hash(&code),
            id: hex(&random::<16>()?),
            creditor: caller.creditor.to_string(),
            account: account.to_string(),
            kind: kind.to_owned(),
            name,
            ends: ends.map(day::format),
            issued_by: caller.actor.clone(),
            issued: now,
            expires: now + INVITATION_SECONDS,
            ended: None,
        };
        self.store
            .put_invitation(&invitation)
            .await
            .map_err(|e| db(&e))?;
        Ok(json!({
            "id": invitation.id,
            "account": invitation.account,
            "kind": kind,
            "name": invitation.name,
            "ends": invitation.ends,
            "code": code,
            "expires": stamp(invitation.expires),
        }))
    }

    /// Refuse a creditor whose customers do not sign in here.
    fn in_group(&self, creditor: &CreditorId) -> Result<(), Problem> {
        if self.signin()?.creditors.contains(creditor) {
            Ok(())
        } else {
            Err(refused(
                RefusalKind::SigninOff,
                format!("Für {creditor} ist die Anmeldung für Kunden hier nicht eingerichtet."),
            ))
        }
    }

    /// An open invitation of a creditor in the sign-in group; any other is no code here.
    pub(crate) async fn valid_invitation(&self, code: &str) -> Result<Invitation, Problem> {
        let now = self.now().unix_timestamp();
        let group = &self.signin()?.creditors;
        self.store
            .invitation(&hash(&canonical(code)))
            .await
            .map_err(|e| db(&e))?
            .filter(|i| i.ended.is_none() && i.expires > now)
            .filter(|i| group.iter().any(|c| c.as_str() == i.creditor))
            .ok_or_else(invalid_invitation)
    }

    pub(crate) async fn open(
        &self,
        kind: &str,
        invitation: Option<&str>,
        state: &impl serde::Serialize,
    ) -> Result<String, Problem> {
        let id = hex(&random::<16>()?);
        let state = serde_json::to_string(state).map_err(|_| Problem::Internal)?;
        let now = self.now().unix_timestamp();
        let opened = self
            .store
            .open_ceremony(
                &id,
                kind,
                invitation,
                &state,
                (now, now + CEREMONY_SECONDS),
                MAX_CEREMONIES,
            )
            .await
            .map_err(|e| db(&e))?;
        if !opened {
            return Err(refused(
                RefusalKind::SigninUnavailable,
                "Gerade melden sich sehr viele an; bitte in wenigen Minuten erneut versuchen.",
            ));
        }
        Ok(id)
    }

    pub(crate) async fn take<T: serde::de::DeserializeOwned>(
        &self,
        id: &str,
        kind: &str,
    ) -> Result<(Option<String>, T), Problem> {
        let (invitation, state) = self
            .store
            .take_ceremony(id, kind, self.now().unix_timestamp())
            .await
            .map_err(|e| db(&e))?
            .ok_or_else(failed)?;
        let state = serde_json::from_str(&state).map_err(|_| Problem::Internal)?;
        Ok((invitation, state))
    }

    /// A new session for a person: the token and its cookie.
    pub(crate) fn new_session(&self) -> Result<(String, String, i64), Problem> {
        let token = hex(&random::<32>()?);
        let expires = self.now().unix_timestamp() + SESSION_SECONDS;
        Ok((hash(&token), session_cookie(&token), expires))
    }

    async fn signed_in(&self, cookie: String, token_hash: &str) -> Result<Response, Problem> {
        let caller = self.session_by_hash(token_hash, None).await?;
        Ok((
            [(header::SET_COOKIE, cookie)],
            Json(me(self, &caller).await?),
        )
            .into_response())
    }

    /// The caller of a stored session, with the grants current now.
    async fn session_by_hash(
        &self,
        token_hash: &str,
        named: Option<&str>,
    ) -> Result<Caller, Problem> {
        let session = self
            .store
            .session(token_hash)
            .await
            .map_err(|e| db(&e))?
            .ok_or_else(not_signed_in)?;
        let now = self.now();
        if session.expires <= now.unix_timestamp() {
            self.store
                .end_session(token_hash)
                .await
                .map_err(|e| db(&e))?;
            return Err(not_signed_in());
        }
        let name = self
            .store
            .person(&session.person)
            .await
            .map_err(|e| db(&e))?
            .ok_or_else(not_signed_in)?;
        let group = &self.signin()?.creditors;
        // A grant of a creditor that has left the sign-in group reaches nothing here.
        let (staff, customer): (Vec<Grant>, Vec<Grant>) = self
            .store
            .grants_of(&session.person)
            .await
            .map_err(|e| db(&e))?
            .into_iter()
            .filter(|g| current(g, now.date()))
            .partition(|g| g.kind == STAFF);
        let staff = workplaces(staff, group);
        // A staff grant at the addressed creditor makes the session a clerk there.
        let acting = match named {
            Some(named) => staff.iter().find(|c| c.as_str() == named).cloned(),
            None if staff.len() == 1 => staff.first().cloned(),
            None => None,
        };
        if let Some(creditor) = acting {
            return Ok(Caller {
                home: creditor.clone(),
                creditor,
                actor: format!("person:{}", session.person),
                role: Role::Clerk,
                engine: None,
                customer: None,
                staff: Some(Staff {
                    person: session.person,
                    name,
                    session: token_hash.to_owned(),
                    method: session.method,
                    creditors: staff,
                }),
            });
        }
        let all = accesses(customer, group);
        let mut held = all.iter().map(|g| &g.creditor);
        let only = held
            .next()
            .filter(|first| held.all(|c| c == *first))
            .cloned();
        let (creditor, unchosen) = match (named, only) {
            // The name only selects among the person's own grants; any other reaches nothing.
            (Some(named), _) => (
                CreditorId::new(named).map_err(|_| unknown_creditor())?,
                false,
            ),
            (None, Some(only)) => (only, false),
            (None, None) => (
                group.first().cloned().ok_or(Problem::Internal)?,
                !all.is_empty(),
            ),
        };
        // Staff at several creditors names the one to work at.
        let unchosen = unchosen || (named.is_none() && staff.len() > 1);
        let grants = all
            .iter()
            .filter(|g| g.creditor == creditor)
            .cloned()
            .collect();
        Ok(Caller {
            home: creditor.clone(),
            creditor,
            actor: format!("person:{}", session.person),
            role: Role::Customer,
            engine: None,
            staff: None,
            customer: Some(Customer {
                person: session.person,
                name,
                session: token_hash.to_owned(),
                method: session.method,
                authenticated: session.authenticated,
                grants,
                all,
                unchosen,
                staff,
            }),
        })
    }
}

fn unknown_creditor() -> Problem {
    Problem::NotFound("Kein solcher Gläubiger.".into())
}

/// What a signed-in person sees about themselves: every account at every creditor, with
/// what is open and how it is paid.
async fn me(state: &AppState, caller: &Caller) -> Result<Value, Problem> {
    let company = |c: &CreditorId| {
        json!({
            "creditor": c,
            "company": state.sellers.get(c).map(|s| s.name.clone()),
        })
    };
    if let Some(s) = &caller.staff {
        return Ok(json!({
            "person": s.person,
            "name": s.name,
            "signin": { "method": s.method, "confirmed_until": null },
            "staff": s.creditors.iter().map(company).collect::<Vec<_>>(),
            "working_at": company(&caller.creditor),
            "accounts": [],
        }));
    }
    let Some(c) = &caller.customer else {
        return Ok(json!({}));
    };
    let mut accounts = Vec::with_capacity(c.all.len());
    for g in &c.all {
        let seller = state.sellers.get(&g.creditor).ok_or(Problem::Internal)?;
        let (open, _) = crate::routes::open_on(state, &g.creditor, &g.account, g.holder).await?;
        let mandate = match &seller.creditor_id {
            Some(_) => state
                .store
                .mandate(g.creditor.as_str(), g.account.as_str())
                .await
                .map_err(|e| db(&e))?,
            None => None,
        };
        let payment = match mandate {
            // A delegate reads the account, not the holder's bank details.
            Some(_) if !g.holder => "Wird per SEPA-Lastschrift eingezogen.".to_owned(),
            Some(m) => format!(
                "Wird per SEPA-Lastschrift von {} eingezogen (Mandat {}).",
                crate::settings::masked(&m.iban),
                m.reference
            ),
            None => format!(
                "Per Überweisung auf {}, Verwendungszweck: die Rechnungsnummer.",
                grouped(&seller.iban)
            ),
        };
        accounts.push(json!({
            "creditor": g.creditor,
            "company": seller.name,
            "account": g.account,
            "kind": if g.holder { "holder" } else { "delegate" },
            "ends": g.ends.map(day::format),
            "ends_de": g.ends.map(format_date_de),
            "open": open,
            "payment_de": payment,
        }));
    }
    // Until when a change needs no confirmation; none for a session that never confirmed.
    let confirmed_until =
        (c.authenticated > 0).then(|| stamp(c.authenticated + crate::settings::STEP_UP_SECONDS));
    Ok(json!({
        "person": c.person,
        "name": c.name,
        "signin": { "method": c.method, "confirmed_until": confirmed_until },
        "staff": c.staff.iter().map(company).collect::<Vec<_>>(),
        "working_at": null,
        "accounts": accounts,
    }))
}

/// `DE89370400440532013000` → `DE89 3704 0044 0532 0130 00`.
pub(crate) fn grouped(iban: &str) -> String {
    let chars: Vec<char> = iban.chars().collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The body of a clerk's invitation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HolderInvitation {
    /// The holder's name; the account's recorded holder when absent.
    #[serde(default)]
    name: Option<String>,
}

/// `POST /v1/accounts/{account}/invitations`: a holder invitation, shown once.
pub(crate) async fn invite_holder(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(account): Path<AccountId>,
    Body(body): Body<HolderInvitation>,
) -> Result<(StatusCode, Json<Value>), Problem> {
    let holder_name = if let Some(n) = body.name {
        name(&n)?
    } else {
        let (buyer, _) = state
            .store
            .holder(caller.creditor.as_str(), account.as_str())
            .await
            .map_err(|e| db(&e))?
            .ok_or_else(|| {
                refused(
                    RefusalKind::HolderMissing,
                    format!("Für {account} ist kein Kontoinhaber hinterlegt; den Namen mitgeben."),
                )
            })?;
        let buyer: konto_bill::Buyer =
            serde_json::from_str(&buyer).map_err(|_| Problem::Internal)?;
        name(&buyer.name)?
    };
    let issued = state
        .issue(&caller, account.as_str(), "holder", holder_name, None)
        .await?;
    Ok((StatusCode::CREATED, Json(issued)))
}

/// A body carrying an invitation code.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WithInvitation {
    invitation: String,
}

#[derive(serde::Serialize, Deserialize)]
struct RegisterState {
    person: Uuid,
    registration: PasskeyRegistration,
}

/// `POST /v1/signin/register`: start setting up a passkey with an invitation.
pub(crate) async fn register_start(
    State(state): State<AppState>,
    Body(body): Body<WithInvitation>,
) -> Result<Json<Value>, Problem> {
    let signin = state.signin()?;
    let invitation = state.valid_invitation(&body.invitation).await?;
    let person = Uuid::from_bytes(random::<16>()?);
    let (options, registration) = signin
        .webauthn
        .start_passkey_registration(person, &invitation.name, &invitation.name, None)
        .map_err(|e| {
            tracing::error!("passkey: {e}");
            Problem::Internal
        })?;
    let mut options = serde_json::to_value(options).map_err(|_| Problem::Internal)?;
    // Sign-in names no user, so the passkey must be discoverable: a resident key.
    if let Some(selection) = options.pointer_mut("/publicKey/authenticatorSelection") {
        selection["residentKey"] = json!("required");
        selection["requireResidentKey"] = json!(true);
    }
    let ceremony = state
        .open(
            "register",
            Some(&invitation.hash),
            &RegisterState {
                person,
                registration,
            },
        )
        .await?;
    Ok(Json(json!({ "ceremony": ceremony, "options": options })))
}

/// A ceremony's finish: its id and the browser's credential.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Finish<T> {
    ceremony: String,
    credential: T,
}

/// A passkey's key in the store: its credential id in hex.
fn credential_id(passkey: &Passkey) -> String {
    hex(passkey.cred_id().as_ref())
}

/// `POST /v1/signin/register/finish`: store the passkey, start the grant and a session.
pub(crate) async fn register_finish(
    State(state): State<AppState>,
    Body(body): Body<Finish<RegisterPublicKeyCredential>>,
) -> Result<Response, Problem> {
    let signin = state.signin()?;
    let (invitation, ceremony): (_, RegisterState) = state.take(&body.ceremony, "register").await?;
    let passkey = signin
        .webauthn
        .finish_passkey_registration(&body.credential, &ceremony.registration)
        .map_err(|e| {
            tracing::warn!("passkey registration: {e}");
            failed()
        })?;
    let invitation = state
        .store
        .invitation(&invitation.ok_or_else(failed)?)
        .await
        .map_err(|e| db(&e))?
        .filter(|i| i.ended.is_none() && i.expires > state.now().unix_timestamp())
        .ok_or_else(invalid_invitation)?;
    let (token_hash, cookie, expires) = state.new_session()?;
    let now = state.now().unix_timestamp();
    let registration = Registration {
        invitation,
        person: ceremony.person.to_string(),
        new_person: true,
        credential: Some(NewCredential::Passkey {
            id: credential_id(&passkey),
            body: serde_json::to_string(&passkey).map_err(|_| Problem::Internal)?,
        }),
        session: Some(NewSession {
            hash: token_hash.clone(),
            expires,
            method: "passkey",
            authenticated: now,
        }),
        now,
    };
    if !state
        .store
        .register(&registration)
        .await
        .map_err(|e| db(&e))?
    {
        return Err(invalid_invitation());
    }
    state.signed_in(cookie, &token_hash).await
}

/// `POST /v1/signin`: start a sign-in; the browser offers the passkeys it holds.
pub(crate) async fn signin_start(State(state): State<AppState>) -> Result<Json<Value>, Problem> {
    let signin = state.signin()?;
    let (options, authentication) = signin
        .webauthn
        .start_discoverable_authentication()
        .map_err(|e| {
            tracing::error!("passkey: {e}");
            Problem::Internal
        })?;
    let mut options = serde_json::to_value(options).map_err(|_| Problem::Internal)?;
    // The library asks for autofill (conditional) mediation; a button opens the dialog.
    if let Some(o) = options.as_object_mut() {
        o.remove("mediation");
    }
    let ceremony = state.open("signin", None, &authentication).await?;
    Ok(Json(json!({ "ceremony": ceremony, "options": options })))
}

/// `POST /v1/signin/finish`: verify the passkey and start a session.
pub(crate) async fn signin_finish(
    State(state): State<AppState>,
    Body(body): Body<Finish<PublicKeyCredential>>,
) -> Result<Response, Problem> {
    let signin = state.signin()?;
    let (_, authentication): (_, DiscoverableAuthentication) =
        state.take(&body.ceremony, "signin").await?;
    let (person, credential) = signin
        .webauthn
        .identify_discoverable_authentication(&body.credential)
        .map_err(|_| failed())?;
    let id = hex(credential);
    let mut row: PasskeyRow = state
        .store
        .passkey(&id)
        .await
        .map_err(|e| db(&e))?
        .filter(|row| row.person == person.to_string())
        .ok_or_else(failed)?;
    let mut passkey: Passkey = serde_json::from_str(&row.body).map_err(|_| Problem::Internal)?;
    let result = signin
        .webauthn
        .finish_discoverable_authentication_v2(&body.credential, authentication, &passkey)
        .map_err(|e| {
            tracing::warn!("passkey sign-in: {e}");
            failed()
        })?;
    passkey.update_credential(&result);
    row.body = serde_json::to_string(&passkey).map_err(|_| Problem::Internal)?;
    let (token_hash, cookie, expires) = state.new_session()?;
    let now = state.now().unix_timestamp();
    let session = NewSession {
        hash: token_hash.clone(),
        expires,
        method: "passkey",
        authenticated: now,
    };
    state
        .store
        .signed_in(&row, &session, now)
        .await
        .map_err(|e| db(&e))?;
    state.signed_in(cookie, &token_hash).await
}

/// `POST /v1/signout`: end the session and clear the cookie. For a session the provider
/// signed in, answer its logout address, so a shared device does not sign the next person
/// in through the provider's own session.
pub(crate) async fn signout(
    State(state): State<AppState>,
    Person(caller): Person,
) -> Result<Response, Problem> {
    let (session, method) = match (&caller.customer, &caller.staff) {
        (Some(c), _) => (&c.session, &c.method),
        (None, Some(s)) => (&s.session, &s.method),
        (None, None) => return Err(Problem::Unauthorized),
    };
    state.store.end_session(session).await.map_err(|e| db(&e))?;
    let provider = state.signin()?.oidc.as_ref();
    let end_session = match provider {
        Some(p) if method == "oidc" => p.end_session(state.transport()).await,
        _ => None,
    };
    // The browser forgets what it kept of the account, on a shared computer too.
    Ok((
        [
            (header::SET_COOKIE, cleared_cookie()),
            (
                header::HeaderName::from_static("clear-site-data"),
                r#""cache", "cookies", "storage""#.to_owned(),
            ),
        ],
        Json(json!({ "end_session": end_session })),
    )
        .into_response())
}

/// `GET /v1/me`: the signed-in person and the accounts they may read.
pub(crate) async fn me_read(
    State(state): State<AppState>,
    Person(caller): Person,
) -> Result<Json<Value>, Problem> {
    Ok(Json(me(&state, &caller).await?))
}

/// `POST /v1/me/invitations`: add an invitation's account to the signed-in person.
pub(crate) async fn redeem(
    State(state): State<AppState>,
    Person(caller): Person,
    Body(body): Body<WithInvitation>,
) -> Result<Json<Value>, Problem> {
    // A customer links another account; a staff member joins another company's staff.
    let (person, session) = match (&caller.customer, &caller.staff) {
        (Some(c), _) => (&c.person, &c.session),
        (None, Some(s)) => (&s.person, &s.session),
        (None, None) => return Err(Problem::Unauthorized),
    };
    // Any creditor of the sign-in group: the person links their accounts themselves.
    let invitation = state.valid_invitation(&body.invitation).await?;
    let registration = Registration {
        invitation,
        person: person.clone(),
        new_person: false,
        credential: None,
        session: None,
        now: state.now().unix_timestamp(),
    };
    if !state
        .store
        .register(&registration)
        .await
        .map_err(|e| db(&e))?
    {
        return Err(invalid_invitation());
    }
    let caller = state.session_by_hash(session, None).await?;
    Ok(Json(me(&state, &caller).await?))
}

/// The creditors of a person's staff grants that are still in the sign-in group, once each.
fn workplaces(
    grants: Vec<Grant>,
    group: &std::collections::BTreeSet<CreditorId>,
) -> Vec<CreditorId> {
    let mut staff: Vec<CreditorId> = grants
        .into_iter()
        .filter_map(|g| CreditorId::new(g.creditor).ok())
        .filter(|c| group.contains(c))
        .collect();
    staff.sort();
    staff.dedup();
    staff
}

/// A person's account grants, of the creditors still in the sign-in group.
fn accesses(grants: Vec<Grant>, group: &std::collections::BTreeSet<CreditorId>) -> Vec<Access> {
    grants
        .into_iter()
        .filter_map(|g| {
            Some(Access {
                creditor: CreditorId::new(g.creditor)
                    .ok()
                    .filter(|c| group.contains(c))?,
                account: AccountId::new(g.account).ok()?,
                holder: g.kind == "holder",
                ends: g.ends.as_deref().and_then(day::parse),
                id: g.id,
            })
        })
        .collect()
}

fn held(caller: &Caller) -> impl Iterator<Item = &AccountId> {
    caller
        .customer
        .iter()
        .flat_map(|c| c.grants.iter())
        .filter(|g| g.holder)
        .map(|g| &g.account)
}

/// The accounts the person holds at every creditor.
fn held_everywhere(caller: &Caller) -> impl Iterator<Item = &Access> {
    caller
        .customer
        .iter()
        .flat_map(|c| c.all.iter())
        .filter(|g| g.holder)
}

/// `GET /v1/me/delegations`: who else may read the accounts the person holds, at every
/// creditor.
pub(crate) async fn delegations(
    State(state): State<AppState>,
    Person(caller): Person,
) -> Result<Json<Value>, Problem> {
    let now = state.now();
    let mut out = Vec::new();
    for held in held_everywhere(&caller) {
        let (creditor, account) = (held.creditor.as_str(), &held.account);
        for grant in state
            .store
            .grants_on(creditor, account.as_str())
            .await
            .map_err(|e| db(&e))?
        {
            if grant.kind != "delegate" || !current(&grant, now.date()) {
                continue;
            }
            out.push(delegation(
                &grant.id,
                held,
                &grant.name,
                grant.ends.as_deref(),
                "active",
                None,
            ));
        }
        for i in state
            .store
            .open_invitations(creditor, account.as_str())
            .await
            .map_err(|e| db(&e))?
        {
            if i.kind == "delegate" && i.expires > now.unix_timestamp() {
                out.push(delegation(
                    &i.id,
                    held,
                    &i.name,
                    i.ends.as_deref(),
                    "pending",
                    Some(i.expires),
                ));
            }
        }
    }
    Ok(Json(json!({ "delegations": out })))
}

fn delegation(
    id: &str,
    held: &Access,
    name: &str,
    ends: Option<&str>,
    status: &str,
    expires: Option<i64>,
) -> Value {
    let ends = ends.and_then(day::parse);
    json!({
        "id": id,
        "creditor": held.creditor,
        "account": held.account,
        "name": name,
        "ends": ends.map(day::format),
        "ends_de": ends.map(format_date_de),
        "status": status,
        "expires": expires.map(stamp),
    })
}

/// The body of a holder's share.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Share {
    account: AccountId,
    name: String,
    #[serde(with = "day")]
    ends: Date,
}

/// `POST /v1/me/delegations`: share an account read-only until a date.
pub(crate) async fn share(
    State(state): State<AppState>,
    Person(caller): Person,
    Body(body): Body<Share>,
) -> Result<(StatusCode, Json<Value>), Problem> {
    caller.scope(&state.policy, &body.account)?;
    if !held(&caller).any(|a| *a == body.account) {
        return Err(refused(
            RefusalKind::RoleForbidden,
            "Nur der Kontoinhaber kann den Zugang teilen.",
        ));
    }
    let today = state.now().date();
    let latest = today
        .checked_add(time::Duration::days(MAX_DELEGATION_DAYS))
        .ok_or(Problem::Internal)?;
    if body.ends <= today || body.ends > latest {
        return Err(refused(
            RefusalKind::InvalidPeriod,
            format!(
                "Das Enddatum muss nach dem {} und spätestens am {} liegen.",
                format_date_de(today),
                format_date_de(latest)
            ),
        ));
    }
    let delegate = name(&body.name)?;
    let issued = state
        .issue(
            &caller,
            body.account.as_str(),
            "delegate",
            delegate,
            Some(body.ends),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(issued)))
}

/// `DELETE /v1/me/delegations/{id}`: revoke a delegation, active or pending, on an account
/// the person holds at any creditor.
pub(crate) async fn unshare(
    State(state): State<AppState>,
    Person(caller): Person,
    Path(id): Path<String>,
) -> Result<StatusCode, Problem> {
    let now = state.now().unix_timestamp();
    for held in held_everywhere(&caller) {
        let (creditor, account) = (held.creditor.as_str(), held.account.as_str());
        let grants = state
            .store
            .grants_on(creditor, account)
            .await
            .map_err(|e| db(&e))?;
        if grants.iter().any(|g| g.id == id && g.kind == "delegate")
            && state
                .store
                .revoke_grant(creditor, account, &id, &caller.actor, now)
                .await
                .map_err(|e| db(&e))?
        {
            return Ok(StatusCode::NO_CONTENT);
        }
        let pending = state
            .store
            .open_invitations(creditor, account)
            .await
            .map_err(|e| db(&e))?;
        if pending.iter().any(|i| i.id == id && i.kind == "delegate")
            && state
                .store
                .end_invitation(creditor, account, &id, &caller.actor, now)
                .await
                .map_err(|e| db(&e))?
        {
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    Err(Problem::NotFound(format!("Keine Freigabe {id}.")))
}

/// `GET /v1/accounts/{account}/access`: who may read the account, with which passkeys.
pub(crate) async fn access(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    let (people, invitations) = people_on(&state, &caller, account.as_str()).await?;
    Ok(Json(
        json!({ "account": account, "people": people, "invitations": invitations }),
    ))
}

/// The people holding a grant on `account` (`*` for staff), with how each signs in, and the
/// open invitations to it.
async fn people_on(
    state: &AppState,
    caller: &Caller,
    account: &str,
) -> Result<(Vec<Value>, Vec<Value>), Problem> {
    let creditor = caller.creditor.as_str();
    let now = state.now();
    let mut people = Vec::new();
    for grant in state
        .store
        .grants_on(creditor, account)
        .await
        .map_err(|e| db(&e))?
    {
        let passkeys: Vec<Value> = state
            .store
            .passkeys_of(&grant.person)
            .await
            .map_err(|e| db(&e))?
            .into_iter()
            .map(|k| json!({ "id": k.id, "created": stamp(k.created), "used": k.used.map(stamp) }))
            .collect();
        // The provider's subject stays out of every answer.
        let identities: Vec<Value> = state
            .store
            .identities_of(&grant.person)
            .await
            .map_err(|e| db(&e))?
            .into_iter()
            .map(|i| {
                json!({
                    "id": i.id,
                    "issuer": i.issuer,
                    "created": stamp(i.created),
                    "used": i.used.map(stamp),
                })
            })
            .collect();
        people.push(json!({
            "grant": grant.id,
            "person": grant.person,
            // What this creditor's invitation called the person, never another's.
            "name": grant.name,
            "kind": grant.kind,
            "ends": grant.ends,
            "current": current(&grant, now.date()),
            "granted_by": grant.granted_by,
            "granted": stamp(grant.granted),
            "passkeys": passkeys,
            "identities": identities,
        }));
    }
    let invitations: Vec<Value> = state
        .store
        .open_invitations(creditor, account)
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .filter(|i| i.expires > now.unix_timestamp())
        .map(|i| {
            json!({
                "id": i.id,
                "kind": i.kind,
                "name": i.name,
                "ends": i.ends,
                "issued_by": i.issued_by,
                "expires": stamp(i.expires),
            })
        })
        .collect();
    Ok((people, invitations))
}

/// A colleague to invite as staff.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StaffInvitation {
    name: String,
}

/// `POST /v1/staff/invitations`: a staff invitation, shown once.
pub(crate) async fn invite_staff(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Body(body): Body<StaffInvitation>,
) -> Result<(StatusCode, Json<Value>), Problem> {
    let issued = state
        .issue(&caller, ANY_ACCOUNT, STAFF, name(&body.name)?, None)
        .await?;
    Ok((StatusCode::CREATED, Json(issued)))
}

/// `GET /v1/staff`: the creditor's staff, how each signs in, open staff invitations, and
/// the grants ended last with who ended them.
pub(crate) async fn staff(
    State(state): State<AppState>,
    Steward(caller): Steward,
) -> Result<Json<Value>, Problem> {
    let (people, invitations) = people_on(&state, &caller, ANY_ACCOUNT).await?;
    let mut ended = Vec::new();
    for (g, by, at) in state
        .store
        .ended_grants_on(caller.creditor.as_str(), ANY_ACCOUNT)
        .await
        .map_err(|e| db(&e))?
    {
        // A colleague reads who ended a grant by name, not by a person id.
        ended.push(json!({
            "grant": g.id,
            "name": g.name,
            "granted_by": crate::desk::who(&state, &g.granted_by).await?,
            "granted": stamp(g.granted),
            "ended_by": crate::desk::who(&state, &by).await?,
            "ended": stamp(at),
        }));
    }
    Ok(Json(json!({
        "staff": people,
        "invitations": invitations,
        "ended": ended,
        "me": caller.staff.as_ref().map(|s| &s.person),
    })))
}

/// `DELETE /v1/staff/{id}`: end a staff grant or withdraw a staff invitation, at once. A
/// staff member never ends the creditor's last staff grant; a clerk token may.
pub(crate) async fn end_staff(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(id): Path<String>,
) -> Result<StatusCode, Problem> {
    let creditor = caller.creditor.as_str();
    if caller.staff.is_some() {
        let current = state
            .store
            .grants_on(creditor, ANY_ACCOUNT)
            .await
            .map_err(|e| db(&e))?;
        if current.len() == 1 && current.iter().any(|g| g.id == id) {
            return Err(refused(
                RefusalKind::StaffLast,
                "Das ist der letzte Zugang am Arbeitsplatz; zuerst eine Kollegin oder einen Kollegen einladen.",
            ));
        }
    }
    let now = state.now().unix_timestamp();
    let ended = state
        .store
        .revoke_grant(creditor, ANY_ACCOUNT, &id, &caller.actor, now)
        .await
        .map_err(|e| db(&e))?
        || state
            .store
            .end_invitation(creditor, ANY_ACCOUNT, &id, &caller.actor, now)
            .await
            .map_err(|e| db(&e))?;
    if ended {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Problem::NotFound(
            "Kein solcher Zugang am Arbeitsplatz.".into(),
        ))
    }
}

/// `DELETE /v1/accounts/{account}/access/{id}`: revoke a grant or end a pending invitation.
pub(crate) async fn revoke(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path((account, id)): Path<(AccountId, String)>,
) -> Result<StatusCode, Problem> {
    let creditor = caller.creditor.as_str();
    let now = state.now().unix_timestamp();
    let revoked = state
        .store
        .revoke_grant(creditor, account.as_str(), &id, &caller.actor, now)
        .await
        .map_err(|e| db(&e))?
        || state
            .store
            .end_invitation(creditor, account.as_str(), &id, &caller.actor, now)
            .await
            .map_err(|e| db(&e))?;
    if revoked {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(unknown_account(&account))
    }
}

/// `DELETE /v1/passkeys/{id}`: remove a passkey (a lost device) and end its sessions.
pub(crate) async fn remove_passkey(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(id): Path<String>,
) -> Result<StatusCode, Problem> {
    if state
        .store
        .remove_passkey(caller.creditor.as_str(), &id)
        .await
        .map_err(|e| db(&e))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Problem::NotFound(format!("Kein Passkey {id}.")))
    }
}

/// `DELETE /v1/identities/{id}`: remove a login link and end its sessions; the login then
/// signs in only with a new invitation.
pub(crate) async fn remove_identity(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(id): Path<String>,
) -> Result<StatusCode, Problem> {
    if state
        .store
        .remove_identity(caller.creditor.as_str(), &id)
        .await
        .map_err(|e| db(&e))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Problem::NotFound(format!("Keine Verknüpfung {id}.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_160_bits_in_groups_and_read_back_from_paper() {
        let code = new_code().unwrap();
        assert_eq!(code.len(), 39, "{code}");
        assert_eq!(code.matches('-').count(), 7);
        assert!(
            code.chars()
                .all(|c| c == '-' || CROCKFORD.contains(&(c as u8)))
        );
        assert_ne!(code, new_code().unwrap());
        let typed = code
            .to_lowercase()
            .replace('-', " ")
            .replace('0', "o")
            .replace('1', "l");
        assert_eq!(canonical(&typed), code);
        assert_eq!(canonical(&code), code);
    }

    #[test]
    fn a_stamp_is_utc() {
        assert_eq!(stamp(1_800_000_000), "2027-01-15T08:00:00Z");
    }
}
