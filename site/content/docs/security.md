+++
title = "Security"
description = "How konto protects tenants, money and personal data, the limits it states openly, and how to report a vulnerability."
weight = 130

[extra]
seo_title = "Security: tenants, Cedar policy and data protection"
topic = "Reference"
+++

konto handles money and personal data for several legal entities at once. This page says
how it protects them, and where its protection ends.

## Who may do what

kontod decides every request with [Cedar](https://www.cedarpolicy.com/) policies, one file
an auditor reads: `services/kontod/policy/konto.cedar`, checked at start against its schema
`konto.cedarschema`. Each route asks the policy with the caller (role, creditor, a
producer's engine, a customer's accounts), the route's action and what it addresses (the
creditor, an account, an engine's orders). What the policies do not permit is denied.

- **One tenant per creditor.** The policy's `forbid` refuses every action on another
  creditor's data, whatever the role; the handlers use only the creditor it allowed, and
  another creditor's account or bill answers like one that does not exist. A test removes
  that one rule and sees a token read another creditor's account, so the rule is proven to
  be what keeps tenants apart.
- **Least privilege.** `producer`, `courier`, `portal`, `adapter`, `subscriber`,
  `accounting`, `bank` and a customer's session reach only their routes, decided before the body is
  read; a producer pulls only its own engine's orders and reads only its own engine's
  events, a delegate reads but does not change an account. Tests call every route with every
  role and with a customer's session.
- **Only hashes are configured.** kontod stores the SHA-256 of each token and compares
  every configured hash in constant time.

## Customers

- **Passkeys, no passwords.** Customers sign in with a passkey that requires user
  verification; konto checks origin, challenge, signature and counter with webauthn-rs.
  A ceremony is held by the server for 5 minutes and finishes once.
- **Or the operator's login, checked like a passkey.** With a provider configured, kontod
  is its confidential client: authorization code with PKCE and a nonce, the sign-in bound
  to the browser by its own cookie, ID tokens with asymmetric signatures only, checked on
  kontod's clock. A login links to accounts only with an invitation; konto keeps its
  issuer and subject, no profile and no token.
- **Secrets only as hashes.** Invitation codes (160 bits, 14 days, one use) and session
  tokens (256 bits, 8 hours) are stored as SHA-256 only.
- **A cookie no script reads.** The session is a `__Host-` cookie, HttpOnly, Secure and
  SameSite=Strict; calls that change something also need the sign-in origin.
- **A fresh sign-in for money.** Changing the mandate or the delivery address needs a
  sign-in within 15 minutes, with a passkey or a provider login whose `auth_time` says so;
  a mandate is stored with the text agreed to, ended and never edited, and every change to
  holder, payment and delivery is logged with actor and time. Customers see the IBAN masked.
- **An engine cannot redirect another's bills.** An engine states a holder only for its own
  contracts, and the holder id stated first leads the account: a statement by another
  engine is kept and not used, until the operator resolves it.
- **Read on every request.** A session reads only the accounts of its current grants;
  revoking a delegation or removing a passkey or a login takes effect on the next request.
  Every other account or bill answers like one that does not exist.
- **Several companies, still apart.** A person may hold accounts at every creditor of the
  sign-in group (`KONTO_SIGNIN_CREDITORS`), linked by the person alone. Each request
  reaches one creditor's grants; a clerk sees only its creditor's grants and the names
  its own invitations gave.
- **Staff as people.** A colleague invited to the [Desk](@/docs/desk.md) signs in like a
  customer and acts as `clerk` at the inviting creditor only, recorded as the person, so
  four eyes are two people. Ending their access refuses their session's next request; the
  last access of a creditor cannot be ended from a session. Search treats `%` and `_` as
  text and answers at most 20 accounts.

## Money

- **Review, then confirm.** Sealing and allocation bind the effect, the actor and every
  input they read with HMAC-SHA-256; a forged, foreign, reused or stale review is refused.
- **The IBAN comes from configuration only.** No route can change the seller's IBAN or
  creditor identifier, so a stolen token cannot redirect payments. Both are checked at
  start.
- **A suspension is a person's decision, for bound sites only.** Only an approval with a
  reason, naming sites bound to the account at the contract's engine, creates a suspension
  order; no other code path can construct one. Bindings are written only by the `adapter`
  and clerks; a bound site is refused to another account until it is revoked, and an engine
  reads only its own sites. Revoking a site, or a payment that clears the arrears, lifts it,
  each site once. The reason stays in konto; the engine gets the reviewer, the decision
  date, the evidence digest and, on request, the claims decided on.
- **Money out takes two people.** A payout account is entered by the holder (signed in
  within 15 minutes) or a clerk and paid to only after another clerk verified that exact
  revision; a change is unverified again. A payout run is reviewed, then confirmed, and pays
  each credit once; its transfer file is rebuilt from the stored run, byte for byte.
- **The bank's files are checked before they book.** A [bank file](@/docs/bank.md) of
  another account than the creditor's configured IBAN is refused, a statement whose balances
  or batch details do not add up is refused whole, and a file is read within fixed limits
  (16 MiB, 10,000 lines). A line books only when exactly one account matches; anything else
  waits for a clerk. A debit run collects only what a bill announced under the current
  mandate, and its file, like a payout run's, is rebuilt from the stored run. A ledger import
  is proven to the cent before any of it is booked.
- **The general ledger gets what the books hold, once.** An [Übergabe](@/docs/general-ledger.md)
  is cut only after a proof that the journal extends the head of the previous one, carries a
  digest over its content that is checked again on every read, and holds no name or IBAN.
  One is open at a time, enforced by the database, so concurrent cuts make one; a posted
  Übergabe keeps the general ledger's reference. Its
  [DATEV batches](@/docs/general-ledger.md#datev) are rendered only from a row that still has
  its digest, and no field in them can start a spreadsheet formula.
- **Writes are idempotent on request.** An `Idempotency-Key` belongs to the token or session
  that sent it; a retry gets the first answer, a concurrent one `409`, so a payment is never
  booked twice.

## Events

- **Signed by the sender's key.** The event inbox accepts only Standard Webhooks
  signatures (`v1`, HMAC-SHA-256 over id, timestamp and the exact body) by a key the
  operator configured for that sender, compared in constant time before the body is
  parsed, with a timestamp at most 5 minutes from kontod's clock. Two keys per sender allow
  a rotation without downtime. The keys come from the environment and are never logged.
- **In the sender's lane.** An event acts only for its sender's creditor and engine: a
  `source` outside the sender's prefix is refused, terms and sections must name the
  sender's engine, and an order outcome changes only an order konto handed to that engine.
- **Once.** Each event is applied once per sender, source and id; the same id with other
  content is refused `422`.
- **Read tolerantly, kept strictly.** A field konto does not know is ignored, never stored
  or passed on; only the sector extensions of a product or a site are echoed into orders.
- **Written with the fact, sent to whom it concerns.** konto's own events are written in
  the transaction of their fact and carry ids, states and dates, never a name, an address,
  an IBAN or an amount. Each is addressed to the operator, an engine or both: an engine
  reads and receives only events about its own contracts, a bill never reaches an engine,
  and no event reaches another creditor. Pushed events are signed with the subscriber's
  key, go only to https (or this machine) and follow no redirect; probes and metrics are
  on their own listener, and no metric label names a customer.

## Documents

- The HTML bill has no script, escapes every text it did not write and is served with a
  Content-Security-Policy that allows no script, no foreign resource and no framing.
- The PDF is typeset in a sandbox that sees only its template and the bill as data; no
  producer text is evaluated as markup.
- The Kundenportal renders every server text as React text; its guards fail the build on
  any HTML or code sink, and a browser check runs it under a strict Content-Security-Policy.

## Supply chain

Every dependency is locked, and `cargo deny` checks advisories, licences and sources on
every change. An advisory is ignored only with its exposure stated and a date for the
next review. The Kundenportal pins every npm package to an exact version in a lockfile,
installs with `npm ci`, and ships nothing at run time beyond React.

## Operators and NIS2

Whether an operator is a besonders wichtige or wichtige Einrichtung, with its risk
management, reporting and registration duties, is the operator's question: the BSI-Gesetz
addresses those duties to the Einrichtung and its management, and a supplier enters them
through the Einrichtung's supply-chain measures [BSIG § 30 Abs. 1, Abs. 2 Satz 2 Nr. 4].
konto supplies what such measures ask of software: locked dependencies with advisories
checked, a stated security policy, the limits below.

## Known limits

konto does not protect against the following:

- **A digest is not a signature.** A bill's SHA-256 proves that it is consistent, not who
  issued it. The PDF is not signed, so a forged PDF would still recompute; the bill in
  the customer's portal is the authoritative copy.
- **Stored journal heads are plain digests.** Replaying the stored commands finds a
  changed or lost command, but not someone with write access to the database who rewrites
  a head together with its command. Restrict database access.
- **Customers through a portal token are scoped by the operator.** Where the operator's
  backend reads kontod with a `portal` token instead of [customer sign-in](@/docs/sign-in.md),
  that backend decides which accounts a customer may read.
- **Transport is the deployment's.** kontod speaks plain HTTP behind your TLS terminator;
  the courier's channel (SMTP with TLS and DKIM, a print house) carries the bills.

## Pages and headers

Every answer of kontod carries the same baseline, set in one place:
`X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`,
`Cross-Origin-Opener-Policy: same-origin`, a `Permissions-Policy` that turns off every
browser feature except passkeys, and, with an `https://` public URL,
`Strict-Transport-Security` for a year (`KONTO_HSTS` adds `includeSubDomains` and
`preload`). A JSON answer is `Content-Security-Policy: default-src 'none'`; every `/v1`
answer is `Cache-Control: no-store`.

- **The portal runs no script it did not ship.** Its page carries a fresh nonce on every
  load and a policy of `'strict-dynamic'`, Trusted Types, no inline style, no plugins, no
  `<base>`, no framing and forms only to itself; the page itself is never cached.
- **A change comes from kontod's own pages.** A session's `POST`, `PUT` or `DELETE` is
  refused `403 foreign_origin` unless `Sec-Fetch-Site`, where sent, is `same-origin` or
  `none`, and `Origin`, where sent, is the sign-in origin. At least one of the two must be
  there.
- **Signing out forgets everything.** The answer carries `Clear-Site-Data: "cache",
  "cookies", "storage"`.
- **Two clerks never overwrite each other.** Holder and settings carry a strong `ETag`; a
  change without `If-Match` is `428`, a stale one `412` ([HTTP API](@/docs/api.md#requests)).

## Report a vulnerability

Report it privately as described in
[SECURITY.md](https://github.com/hupe1980/konto/blob/main/SECURITY.md), not in a public issue.

A running kontod names the operator's contact at `/.well-known/security.txt` [RFC 9116].

### security.txt {#security-txt}

The file is the operator's, signed by the operator; kontod never writes one. Draft it:

```sh
KONTO_PUBLIC_URL=https://konto.example kontod security-txt \
  --contact mailto:security@stadtwerke.example --expires 2027-12-01 \
  --policy https://stadtwerke.example/security --preferred-languages "de, en" > security.txt
gpg --clearsign security.txt   # writes security.txt.asc
```

The draft has one `Canonical` per public host (`KONTO_PUBLIC_URL`, `KONTO_SIGNIN_ORIGIN`,
or every `--host`) and `Expires` at the end of the named day, at most a year ahead
[RFC 9116 § 2.5.5]. `--encryption`, `--acknowledgments` and `--csaf` add those fields. Name
the signed file in `KONTO_SECURITY_TXT`. kontod reads it on every request, so a renewed file
is served without a restart, and serves it unchanged. `/security.txt` redirects there
[RFC 9116 § 3].

A file is served only when it has a `Contact`, exactly one `Expires` no more than a year
ahead, and a `Canonical` for kontod's own public URL; otherwise the answer is 404 and
`/readyz` says why. `/readyz` warns 30 days before `Expires`. An expired file is still
served, and `/readyz` says so. None of this makes kontod unready.
