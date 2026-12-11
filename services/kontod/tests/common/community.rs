//! Two months of an energy community: a plant, three members, and what their producer sends
//! konto, computed here from readings, a key and prices.
//!
//! Per quarter hour the plant's generation is the pool; each member is offered its share of
//! it, cut to six decimals, and takes at most what it used. What nobody took is the surplus.
//! October's bills are corrected in November, because a meter had read three quarter hours
//! too high. The months hold what such bills must survive: the day with 25 hours, shares that
//! do not divide evenly, a surplus, a supply beside the community, a credit and a correction.
//!
//! The numbers are invented and every run makes the same ones.

#![allow(dead_code, reason = "each user takes a different part")]

use konto_core::{Digest, Period, day, jcs, local};
use rust_decimal::Decimal;
use serde_json::{Value, json};

/// The plant's account: its remuneration is a Gutschrift.
pub const PLANT: &str = "VK-4000100";
/// The member whose October is corrected.
pub const CORRECTED: &str = "VK-4000101";
/// The corrected quarter hours: 12.10.2026 from 12:00, three of them.
pub const FAULT: (&str, usize, usize) = ("2026-10-12", 48, 3);

/// A participant: a share of the pool in ten-thousandths and a way of using power.
#[derive(Debug, Clone, Copy)]
pub struct Member {
    pub account: &'static str,
    pub name: &'static str,
    pub street: &'static str,
    /// Its share of the pool, in ten-thousandths; the three make 10,000.
    pub share: i64,
    /// Watt hours it uses in a quiet quarter hour.
    base: i64,
    /// Its busy hours, `(from, to, times the base)`.
    busy: [(i64, i64, i64); 3],
}

/// The three members.
pub const MEMBERS: [Member; 3] = [
    Member {
        account: CORRECTED,
        name: "Familie Berger",
        street: "Lindenweg 3",
        share: 4_375,
        base: 55,
        busy: [(6, 8, 4), (11, 13, 5), (17, 22, 8)],
    },
    Member {
        account: "VK-4000102",
        name: "Bäckerei Sonntag GmbH",
        street: "Lindenweg 8",
        share: 3_125,
        base: 210,
        busy: [(2, 6, 9), (6, 11, 6), (14, 17, 3)],
    },
    Member {
        account: "VK-4000103",
        name: "Deniz Yildiz",
        street: "Lindenweg 12",
        share: 2_500,
        base: 40,
        busy: [(7, 9, 3), (12, 14, 2), (18, 23, 7)],
    },
];

/// The prices in euro per kilowatt hour: from the community, beside it, and what the plant
/// receives for what the members took and for the rest.
pub const PRICES: [(&str, &str); 4] = [
    ("gemeinschaft", "0.135"),
    ("reststrom", "0.312"),
    ("anteil", "0.125"),
    ("ueberschuss", "0.0786"),
];

/// A billed month.
#[derive(Debug, Clone, Copy)]
pub struct Month {
    pub key: &'static str,
    pub name: &'static str,
    pub start: &'static str,
    pub end: &'static str,
    pub issued: &'static str,
    pub due: &'static str,
    /// Sunlight in minutes of the UTC day, and the best quarter hour's watt hours.
    sun: (i64, i64, i64),
}

pub const OCTOBER: Month = Month {
    key: "2026-10",
    name: "Oktober",
    start: "2026-10-01",
    end: "2026-11-01",
    issued: "2026-11-05",
    due: "2026-11-19",
    sun: (330, 1_005, 4_200),
};
pub const NOVEMBER: Month = Month {
    key: "2026-11",
    name: "November",
    start: "2026-11-01",
    end: "2026-12-01",
    issued: "2026-12-04",
    due: "2026-12-18",
    sun: (390, 945, 2_600),
};

impl Month {
    pub fn period(&self) -> Period {
        Period::new(
            day::parse(self.start).unwrap(),
            day::parse(self.end).unwrap(),
        )
        .unwrap()
    }

    /// The first instant, in seconds since 1970.
    fn from(&self) -> i64 {
        local::day_start(self.period().start())
    }

    /// How many quarter hours it has.
    pub fn quarters(&self) -> usize {
        let seconds = local::day_start(self.period().end()) - self.from();
        usize::try_from(seconds / 900).unwrap()
    }
}

/// A number between 0 and 99 that only depends on `seed` and `n`.
fn noise(seed: &str, n: usize) -> i64 {
    let digest = Digest::of(format!("{seed}/{n}").as_bytes());
    i64::from(digest.as_bytes()[0]) * 100 / 256
}

/// Generation per quarter hour, in millionths of a kilowatt hour.
pub fn generation(month: &Month) -> Vec<i64> {
    let (rise, set, peak) = month.sun;
    (0..month.quarters())
        .map(|i| {
            let at = month.from() + i64::try_from(i).unwrap() * 900;
            let minute = at.rem_euclid(86_400) / 60;
            if minute <= rise || minute >= set {
                return 0;
            }
            let today = usize::try_from(at / 86_400).unwrap();
            // A clear 12.10., so that the corrected hour is one the sun could serve.
            let clear = local::utc_text(at).starts_with(FAULT.0);
            let sky = if clear {
                92
            } else {
                20 + noise("sky", today) * 8 / 10
            };
            let height =
                4 * (minute - rise) * (set - minute) * 1_000 / ((set - rise) * (set - rise));
            peak * height / 1_000 * sky / 100 * 1_000
        })
        .collect()
}

/// A member's consumption per quarter hour, in millionths of a kilowatt hour, as finally
/// established or, with `faulty`, as October's bill first had it.
pub fn consumption(month: &Month, member: &Member, faulty: bool) -> Vec<i64> {
    let mut out = Vec::with_capacity(month.quarters());
    let mut date = month.period().start();
    while date < month.period().end() {
        let next = date.next_day().unwrap();
        let seconds = local::day_start(next) - local::day_start(date);
        for i in 0..seconds / 900 {
            let hour: i64 = local::clock_label(date, i * 900)[..2].parse().unwrap();
            let times = member
                .busy
                .iter()
                .find(|(from, to, _)| (*from..*to).contains(&hour))
                .map_or(1, |(_, _, times)| *times);
            let wobble = 80 + noise(member.account, out.len()) * 4 / 10;
            let mut value = member.base * times * wobble / 100;
            let (day_text, first, count) = FAULT;
            let fault = i64::try_from(first).unwrap()..i64::try_from(first + count).unwrap();
            if faulty
                && member.account == CORRECTED
                && day::format(date) == day_text
                && fault.contains(&i)
            {
                value += 250;
            }
            out.push(value * 1_000);
        }
        date = next;
    }
    out
}

/// What each member takes per quarter hour: its share of the pool, cut toward zero at six
/// decimals, and at most what it used.
pub fn allocate(pool: &[i64], used: &[i64], share: i64) -> Vec<i64> {
    offered(pool, share)
        .iter()
        .zip(used)
        .map(|(offered, used)| *offered.min(used))
        .collect()
}

fn offered(pool: &[i64], share: i64) -> Vec<i64> {
    pool.iter().map(|p| p * share / 10_000).collect()
}

fn minus(a: &[i64], b: &[i64]) -> Vec<i64> {
    a.iter().zip(b).map(|(a, b)| a - b).collect()
}

fn kwh(value: i64) -> String {
    Decimal::new(value, 6).normalize().to_string()
}

fn texts(values: &[i64]) -> Vec<String> {
    values.iter().map(|v| kwh(*v)).collect()
}

/// A rated line and its evidence document.
#[derive(Debug, Clone)]
pub struct Line {
    pub account: &'static str,
    pub charge: Value,
    pub evidence: Option<Value>,
}

impl Line {
    pub fn reference(&self) -> &str {
        self.charge["client_reference"].as_str().unwrap()
    }
}

struct Rated<'a> {
    month: &'a Month,
    account: &'static str,
    product: &'static str,
    contract: String,
    section: &'static str,
    description: String,
    factors: Vec<(&'static str, Vec<i64>)>,
    rule: String,
}

impl Rated<'_> {
    /// The line of `values`, or the correction from `before` to them.
    fn line(&self, values: &[i64], before: Option<&[i64]>) -> Line {
        let month = self.month;
        let price = PRICES.iter().find(|(p, _)| *p == self.product).unwrap().1;
        let sum = |v: &[i64]| v.iter().sum::<i64>();
        let quantity = Decimal::new(sum(values) - before.map_or(0, sum), 6).normalize();
        let price_value: Decimal = price.parse().unwrap();
        let net = (quantity * price_value).normalize();
        let evidence = json!({
            "profile": "community-month.rating-evidence@1",
            "contract": self.contract,
            "trace": {
                "from": local::utc_text(month.from()), "step_minutes": 15, "unit": "KWH",
                "values": texts(values),
                "factors": self.factors.iter().map(|(label, values)| json!({
                    "label": label, "unit": "KWH", "values": texts(values),
                })).collect::<Vec<_>>(),
                "rule": self.rule,
            },
        });
        let reference = format!("{}/{}/{}", self.product, self.account, month.key);
        let mut charge = json!({
            "profile": "rated-charge@1",
            "client_reference": if before.is_some() { format!("{reference}/korrektur") } else { reference.clone() },
            "source_reference": self.contract, "account": self.account,
            "product": self.product, "section": self.section,
            "service_period": { "from": month.start, "to": last(month), "zone": "Europe/Berlin" },
            "quantity": { "value": quantity.to_string(), "unit": "KWH" },
            "unit_price": money(price_value), "net_amount": money(net),
            "tax_category": "S", "tax_rate": "0.19",
            "description": if before.is_some() { format!("Korrektur {}: {}", month.name, self.description) } else { self.description.clone() },
            "rating_evidence_digest": format!("sha256:{}", jcs::digest(&evidence).unwrap()),
        });
        if before.is_some() {
            charge["corrects"] = json!(reference);
        }
        Line {
            account: self.account,
            charge,
            evidence: Some(evidence),
        }
    }
}

fn money(value: Decimal) -> Value {
    json!({ "currency": "EUR", "value": value.to_string(), "scale": value.scale() })
}

fn last(month: &Month) -> String {
    day::format(month.period().end().previous_day().unwrap())
}

fn supply(member: &Member) -> String {
    format!("mako:vertrag/{}", member.account)
}

/// The plant's feed-in contract.
pub const FEED_IN: &str = "mako:einspeisung/LINDENHOF";

fn percent(share: i64) -> String {
    Decimal::new(share, 2)
        .normalize()
        .to_string()
        .replace('.', ",")
}

/// Every line of a month for members and plant. `before` gives the corrections instead: the
/// lines whose readings the fault had touched, from the faulty values to the right ones.
fn lines(month: &Month, faulty: bool, correcting: bool) -> Vec<Line> {
    let pool = generation(month);
    let mut out = Vec::new();
    let taken = |faulty: bool| -> Vec<i64> {
        let mut sum = vec![0; pool.len()];
        for m in &MEMBERS {
            for (s, a) in
                sum.iter_mut()
                    .zip(allocate(&pool, &consumption(month, m, faulty), m.share))
            {
                *s += a;
            }
        }
        sum
    };
    for m in &MEMBERS {
        let used = consumption(month, m, faulty);
        let allocated = allocate(&pool, &used, m.share);
        let shared = Rated {
            month,
            account: m.account,
            product: "gemeinschaft",
            contract: format!("mako:gemeinschaft/LINDENHOF/{}", m.account),
            section: "gemeinschaft",
            description: "Solarstrom aus der Gemeinschaft".into(),
            factors: vec![
                ("Ihr Verbrauch", used.clone()),
                ("Erzeugung der Anlage", pool.clone()),
                ("Ihr Anteil daran", offered(&pool, m.share)),
            ],
            rule: format!(
                "In jeder Viertelstunde {} % der Erzeugung, auf sechs Nachkommastellen abgeschnitten, höchstens aber Ihr Verbrauch.",
                percent(m.share)
            ),
        };
        if correcting {
            let old = allocate(&pool, &consumption(month, m, true), m.share);
            if old != allocated {
                out.push(shared.line(&allocated, Some(&old)));
            }
            continue;
        }
        out.push(shared.line(&allocated, None));
        out.push(
            Rated {
                month,
                account: m.account,
                product: "reststrom",
                contract: supply(m),
                section: "strom",
                description: "Strom aus dem Netz".into(),
                factors: vec![
                    ("Ihr Verbrauch", used.clone()),
                    ("Aus der Gemeinschaft", allocated.clone()),
                ],
                rule: "In jeder Viertelstunde Ihr Verbrauch ohne den Strom aus der Gemeinschaft."
                    .into(),
            }
            .line(&minus(&used, &allocated), None),
        );
        out.push(base_price(month, m));
    }
    let negated = |v: &[i64]| v.iter().map(|v| -v).collect::<Vec<_>>();
    let (now, was) = (taken(faulty), taken(true));
    for (product, description, values, before, rule) in [
        (
            "anteil",
            "Strom an die Gemeinschaft",
            negated(&now),
            negated(&was),
            "In jeder Viertelstunde die Summe dessen, was die Mitglieder aus der Anlage bezogen haben.",
        ),
        (
            "ueberschuss",
            "Überschuss ins Netz",
            negated(&minus(&pool, &now)),
            negated(&minus(&pool, &was)),
            "In jeder Viertelstunde die Erzeugung ohne den Strom an die Gemeinschaft.",
        ),
    ] {
        out.push(
            Rated {
                month,
                account: PLANT,
                product,
                contract: FEED_IN.into(),
                section: "einspeisung",
                description: description.into(),
                factors: vec![
                    ("Erzeugung der Anlage", pool.clone()),
                    ("An die Gemeinschaft", now.clone()),
                ],
                rule: rule.into(),
            }
            .line(&values, correcting.then_some(&before[..])),
        );
    }
    out
}

/// A fixed amount: it has no quantity, so nothing to follow through a day.
fn base_price(month: &Month, member: &Member) -> Line {
    let reference = format!("grundpreis/{}/{}", member.account, month.key);
    Line {
        account: member.account,
        charge: json!({
            "profile": "rated-charge@1", "client_reference": reference,
            "source_reference": supply(member), "account": member.account,
            "product": "grundpreis", "section": "strom",
            "service_period": { "from": month.start, "to": last(month), "zone": "Europe/Berlin" },
            "net_amount": money(Decimal::new(990, 2)), "tax_category": "S", "tax_rate": "0.19",
            "description": "Grundpreis Netzstrom",
            "rating_evidence_digest": format!("sha256:{}", Digest::of(reference.as_bytes())),
        }),
        evidence: None,
    }
}

/// October as first billed, with the faulty readings.
pub fn october() -> Vec<Line> {
    lines(&OCTOBER, true, false)
}

/// November, and the corrections of October.
pub fn november() -> Vec<Line> {
    let mut out = lines(&OCTOBER, false, true);
    out.extend(lines(&NOVEMBER, false, false));
    out
}

/// The lines' sections, one per contract.
pub fn sections() -> Vec<Value> {
    let section =
        |contract: String, key: &str, ordinal: u32, title: &str, law: &str, text: String| {
            json!({
                "profile": "bill-section@1", "key": key, "producer": "mako", "contract": contract,
                "ordinal": ordinal, "title": title, "legal_basis": [law],
                "blocks": [{ "id": "hinweis", "text": text }],
            })
        };
    let mut out = vec![section(
        FEED_IN.into(),
        "einspeisung",
        1,
        "Solaranlage Lindenhof",
        "§ 42c EnWG",
        "Was die Mitglieder in derselben Viertelstunde nicht verbrauchen, geht als Überschuss ins Netz.".into(),
    )];
    for m in &MEMBERS {
        out.push(section(
            format!("mako:gemeinschaft/LINDENHOF/{}", m.account),
            "gemeinschaft",
            1,
            "Energiegemeinschaft Lindenhof",
            "§ 42c EnWG",
            format!(
                "Ihr vereinbarter Anteil an der Erzeugung: {} %.",
                percent(m.share)
            ),
        ));
        out.push(section(
            supply(m),
            "strom",
            2,
            "Strom aus dem Netz",
            "§ 40 EnWG",
            "Was die Gemeinschaft in einer Viertelstunde nicht deckt, liefern wir aus dem Netz."
                .into(),
        ));
    }
    out
}

/// Who a request is sent as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// The contract engine.
    Producer,
    /// A clerk.
    Clerk,
    /// Another clerk, for the second pair of eyes.
    Second,
}

impl Who {
    /// The test suite's token for it.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Producer => super::TOKEN_P,
            Self::Clerk => super::TOKEN_A,
            Self::Second => super::TOKEN_D,
        }
    }
}

fn party(name: &str, street: &str) -> Value {
    json!({
        "name": name,
        "address": { "lines": [street], "post_code": "12345", "city": "Musterstadt", "country": "DE" },
    })
}

/// Who pays and who is paid: the members' and the plant's holders, the plant's site and its
/// verified payout account.
pub async fn open(send: &impl AsyncFn(Who, &'static str, String, Value) -> Value) {
    for m in &MEMBERS {
        let body = json!({ "buyer": party(m.name, m.street) });
        send(
            Who::Clerk,
            "PUT",
            format!("/v1/accounts/{}/holder", m.account),
            body,
        )
        .await;
    }
    let site = json!({
        "account": PLANT, "engine": "mako", "contract": FEED_IN, "component": "LINDENHOF/1",
        "product": "p-lindenhof", "purpose": "feed-in",
    });
    send(Who::Clerk, "POST", "/v1/sites".into(), site).await;
    let mut buyer = party("Solargemeinschaft Lindenhof GbR", "Lindenweg 1");
    buyer["vat_id"] = json!("DE987654321");
    let holder = json!({
        "buyer": buyer, "self_billing": { "agreed_on": "2026-09-15", "vat_id": "DE987654321" },
    });
    let account = format!("/v1/accounts/{PLANT}");
    send(Who::Clerk, "PUT", format!("{account}/holder"), holder).await;
    let payee =
        json!({ "iban": "DE02120300000000202051", "name": "Solargemeinschaft Lindenhof GbR" });
    let entered = send(
        Who::Clerk,
        "PUT",
        format!("{account}/payout-account"),
        payee,
    )
    .await;
    let revision = json!({ "revision": entered["payout_account"]["revision"] });
    send(
        Who::Second,
        "POST",
        format!("{account}/payout-account/verification"),
        revision,
    )
    .await;
    send(
        Who::Producer,
        "POST",
        "/v1/sections".into(),
        json!({ "sections": sections() }),
    )
    .await;
}

/// Deliver lines with their evidence.
pub async fn deliver(
    send: &impl AsyncFn(Who, &'static str, String, Value) -> Value,
    lines: &[Line],
) {
    for line in lines {
        let body = json!({ "account": line.account, "charges": [line.charge] });
        send(Who::Producer, "POST", "/v1/charges".into(), body).await;
        if let Some(evidence) = &line.evidence {
            let charge = line.reference().replace('/', "%2F");
            send(
                Who::Producer,
                "PUT",
                format!("/v1/charges/{charge}/evidence"),
                evidence.clone(),
            )
            .await;
        }
    }
}

/// Seal a month for every member and the plant; their bills' numbers by account.
pub async fn seal(
    send: &impl AsyncFn(Who, &'static str, String, Value) -> Value,
    month: &Month,
) -> Vec<(&'static str, String)> {
    // The corrected member pays an instalment, so its bill deducts one with its tax.
    let payment = json!({
        "id": format!("abschlag/{}", month.key), "account": CORRECTED, "creditor": super::A,
        "date": format!("{}-15", month.key), "description": format!("Abschlag {} 2026", month.name),
        "amount": "45.00", "tax": "7.18",
    });
    send(Who::Clerk, "POST", "/v1/payments".into(), payment).await;
    let mut numbers = Vec::new();
    for (account, series) in MEMBERS
        .iter()
        .map(|m| (m.account, "E-2026"))
        .chain([(PLANT, "G-2026")])
    {
        let mut body = json!({
            "period": { "start": month.start, "end": month.end },
            "issue_date": month.issued, "due_date": month.due, "series": series,
        });
        let bills = format!("/v1/accounts/{account}/bills");
        let review = send(Who::Clerk, "POST", format!("{bills}/review"), body.clone()).await;
        body["number"] = review["number"].clone();
        body["review"] = review["review"].clone();
        let bill = send(Who::Clerk, "POST", format!("{bills}/confirm"), body).await;
        let number = &bill["status"]["number"];
        numbers.push((
            account,
            format!("{series}-{:06}", number["sequence"].as_u64().unwrap()),
        ));
    }
    numbers
}

/// Open the community, then deliver and seal both months, each after `begin`; every bill's
/// number by account.
pub async fn live(
    send: &impl AsyncFn(Who, &'static str, String, Value) -> Value,
    begin: &impl AsyncFn(&Month),
) -> Vec<(&'static str, String)> {
    begin(&OCTOBER).await;
    open(send).await;
    deliver(send, &october()).await;
    let mut numbers = seal(send, &OCTOBER).await;
    begin(&NOVEMBER).await;
    deliver(send, &november()).await;
    numbers.extend(seal(send, &NOVEMBER).await);
    numbers
}

/// Both months on a kontod in this process, with the test suite's tokens.
pub async fn months(app: &axum::Router) -> Vec<(&'static str, String)> {
    let send = async |who: Who, method: &'static str, path: String, body: Value| {
        let (status, value, _) =
            super::call(app, method, &path, Some(who.token()), Some(&body)).await;
        assert!(status.is_success(), "{method} {path}: {value}");
        value
    };
    live(&send, &async |_| {}).await
}

/// The month as an independent checker takes it: the readings, the key and the prices the
/// bills must follow from. Quantities are decimal strings in kilowatt hours.
pub fn inputs() -> Value {
    let month = |m: &Month| {
        json!({
            "from": local::utc_text(m.from()), "step_minutes": 15,
            "period": { "from": m.start, "to": last(m), "zone": "Europe/Berlin" },
            "generation": texts(&generation(m)),
            "members": MEMBERS.iter().map(|p| json!({
                "account": p.account, "share": Decimal::new(p.share, 4).normalize().to_string(),
                "consumption_first": texts(&consumption(m, p, m.key == OCTOBER.key)),
                "consumption": texts(&consumption(m, p, false)),
            })).collect::<Vec<_>>(),
        })
    };
    json!({
        "about": "Per quarter hour: pool = generation; offered = pool x share, cut toward zero at six decimals; taken = min(offered, consumption); the rest of the pool is surplus. October was first billed from consumption_first and is corrected in November.",
        "plant": PLANT,
        "prices": PRICES.iter().map(|(p, price)| ((*p).to_owned(), json!(price))).collect::<serde_json::Map<_, _>>(),
        "months": [month(&OCTOBER), month(&NOVEMBER)],
    })
}
