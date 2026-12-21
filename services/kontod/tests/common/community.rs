//! Two months of an energy community: a plant, three members, and what their producers send
//! konto, computed here from readings, a key and prices.
//!
//! Per quarter hour the plant's generation is the pool; each member is offered its share of
//! it, cut to six decimals, and takes at most what it used. What nobody took is the surplus.
//! The community bills its share; another company, the residual supplier, bills what the
//! community did not cover. October's bills are corrected in November, because a meter had
//! read three quarter hours too high, and the supplier's October price was raised afterwards:
//! it reverses its October lines and rates them anew. The months hold what such bills must
//! survive: the day with 25 hours, shares that do not divide evenly, a surplus, two companies,
//! a credit, a correction by the difference and one by reversal and new rating.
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
    /// Its account at the community.
    pub account: &'static str,
    /// Its account at the residual supplier.
    pub residual: &'static str,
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
        residual: "VN-7000101",
        name: "Familie Berger",
        street: "Lindenweg 3",
        share: 4_375,
        base: 55,
        busy: [(6, 8, 4), (11, 13, 5), (17, 22, 8)],
    },
    Member {
        account: "VK-4000102",
        residual: "VN-7000102",
        name: "Bäckerei Sonntag GmbH",
        street: "Lindenweg 8",
        share: 3_125,
        base: 210,
        busy: [(2, 6, 9), (6, 11, 6), (14, 17, 3)],
    },
    Member {
        account: "VK-4000103",
        residual: "VN-7000103",
        name: "Deniz Yildiz",
        street: "Lindenweg 12",
        share: 2_500,
        base: 40,
        busy: [(7, 9, 3), (12, 14, 2), (18, 23, 7)],
    },
];

/// The prices in euro per kilowatt hour: from the community, from the residual supplier, and
/// what the plant receives for what the members took and for the rest.
pub const PRICES: [(&str, &str); 4] = [
    ("gemeinschaft", "0.135"),
    ("reststrom", "0.318"),
    ("anteil", "0.125"),
    ("ueberschuss", "0.0786"),
];

/// The residual price October was first billed at, before it was raised from 1 October on.
pub const RESIDUAL_FIRST: &str = "0.312";

/// The residual supplier's monthly fixed price, in euro.
pub const BASE_PRICE: &str = "9.90";

/// Who bills a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Company {
    /// The community: its share to the members, the plant's Gutschrift.
    Community,
    /// The residual supplier: what the community did not cover.
    Supplier,
}

impl Company {
    pub const fn creditor(self) -> &'static str {
        match self {
            Self::Community => super::A,
            Self::Supplier => super::NORD,
        }
    }

    /// The token a portal reads this company's bills with.
    pub const fn portal(self) -> &'static str {
        match self {
            Self::Community => super::TOKEN_PORTAL,
            Self::Supplier => super::TOKEN_NORD_PORTAL,
        }
    }

    /// Who bills `account`.
    pub fn of(account: &str) -> Self {
        if MEMBERS.iter().any(|m| m.residual == account) {
            Self::Supplier
        } else {
            Self::Community
        }
    }
}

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
    pub company: Company,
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
    company: Company,
    account: &'static str,
    product: &'static str,
    /// Euro per kilowatt hour.
    price: &'static str,
    contract: String,
    section: &'static str,
    description: String,
    factors: Vec<(&'static str, Vec<i64>)>,
    rule: String,
}

/// How a line stands to an earlier one.
enum Kind<'a> {
    First,
    /// The difference to the values first billed, at the same price.
    Difference(&'a [i64]),
    /// The earlier line, brought to zero: its whole trace after it is every quarter hour at zero.
    Reversal,
    /// The whole quantity again, beside the reversal of the earlier line.
    Rerating,
}

impl Rated<'_> {
    fn reference(&self) -> String {
        format!("{}/{}/{}", self.product, self.account, self.month.key)
    }

    /// The line of `values` as `kind` has it.
    fn line(&self, values: &[i64], kind: &Kind<'_>) -> Line {
        let month = self.month;
        let sum = |v: &[i64]| v.iter().sum::<i64>();
        let price: Decimal = self.price.parse().unwrap();
        let evidence = match kind {
            Kind::Reversal => json!({
                "profile": "community-month.rating-evidence@1",
                "contract": self.contract,
                "trace": {
                    "from": local::utc_text(month.from()), "step_minutes": 15, "unit": "KWH",
                    "values": texts(&vec![0; values.len()]),
                },
            }),
            _ => json!({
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
            }),
        };
        let quantity = match kind {
            Kind::First | Kind::Rerating => sum(values),
            Kind::Difference(before) => sum(values) - sum(before),
            Kind::Reversal => -sum(values),
        };
        let quantity = Decimal::new(quantity, 6).normalize();
        let net = (quantity * price).normalize();
        let reference = self.reference();
        let (suffix, description) = match kind {
            Kind::First => ("", self.description.clone()),
            Kind::Difference(_) => (
                "/korrektur",
                format!("Korrektur {}: {}", month.name, self.description),
            ),
            Kind::Reversal => ("/storno", format!("{}: {}", month.name, self.description)),
            Kind::Rerating => ("/neu", format!("{}: {}", month.name, self.description)),
        };
        let mut charge = json!({
            "profile": "rated-charge@1",
            "client_reference": format!("{reference}{suffix}"),
            "source_reference": self.contract, "account": self.account,
            "product": self.product, "section": self.section,
            "service_period": { "from": month.start, "to": last(month), "zone": "Europe/Berlin" },
            "quantity": { "value": quantity.to_string(), "unit": "KWH" },
            "unit_price": money(price), "net_amount": money(net),
            "tax_category": "S", "tax_rate": "0.19",
            "description": description,
            "rating_evidence_digest": format!("sha256:{}", jcs::digest(&evidence).unwrap()),
        });
        if !matches!(kind, Kind::First) {
            charge["corrects"] = json!(reference);
        }
        Line {
            company: self.company,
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
    format!("mako:vertrag/{}", member.residual)
}

/// The plant's feed-in contract.
pub const FEED_IN: &str = "mako:einspeisung/LINDENHOF";

fn percent(share: i64) -> String {
    Decimal::new(share, 2)
        .normalize()
        .to_string()
        .replace('.', ",")
}

/// Every line of a month for members and plant. With `correcting` the corrections instead:
/// the community's lines whose readings the fault had touched, by the difference; the
/// supplier's lines, whose price was raised, by reversal and new rating.
fn lines(month: &Month, faulty: bool, correcting: bool) -> Vec<Line> {
    let pool = generation(month);
    let mut out = Vec::new();
    let price = |product: &str| PRICES.iter().find(|(p, _)| *p == product).unwrap().1;
    for m in &MEMBERS {
        let used = consumption(month, m, faulty);
        let allocated = allocate(&pool, &used, m.share);
        let shared = Rated {
            month,
            company: Company::Community,
            account: m.account,
            product: "gemeinschaft",
            price: price("gemeinschaft"),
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
        let residual = |used: &[i64], allocated: &[i64], price: &'static str| Rated {
            month,
            company: Company::Supplier,
            account: m.residual,
            product: "reststrom",
            price,
            contract: supply(m),
            section: "strom",
            description: "Strom aus dem Netz".into(),
            factors: vec![
                ("Ihr Verbrauch", used.to_vec()),
                ("Aus der Gemeinschaft", allocated.to_vec()),
            ],
            rule: "In jeder Viertelstunde Ihr Verbrauch ohne den Strom aus der Gemeinschaft."
                .into(),
        };
        let first_price = if month.key == OCTOBER.key {
            RESIDUAL_FIRST
        } else {
            price("reststrom")
        };
        if correcting {
            let first_used = consumption(month, m, true);
            let old = allocate(&pool, &first_used, m.share);
            if old != allocated {
                out.push(shared.line(&allocated, &Kind::Difference(&old)));
            }
            if first_price != price("reststrom") {
                let rated = residual(&first_used, &old, first_price);
                out.push(rated.line(&minus(&first_used, &old), &Kind::Reversal));
                out.push(
                    residual(&used, &allocated, price("reststrom"))
                        .line(&minus(&used, &allocated), &Kind::Rerating),
                );
            }
            continue;
        }
        out.push(shared.line(&allocated, &Kind::First));
        out.push(
            residual(&used, &allocated, first_price).line(&minus(&used, &allocated), &Kind::First),
        );
        out.push(base_price(month, m));
    }
    out.extend(plant(month, &pool, faulty, correcting));
    out
}

/// The plant's two lines, or with `correcting` their corrections by the difference.
fn plant(month: &Month, pool: &[i64], faulty: bool, correcting: bool) -> Vec<Line> {
    let mut out = Vec::new();
    let price = |product: &str| PRICES.iter().find(|(p, _)| *p == product).unwrap().1;
    let taken = |faulty: bool| -> Vec<i64> {
        let mut sum = vec![0; pool.len()];
        for m in &MEMBERS {
            for (s, a) in
                sum.iter_mut()
                    .zip(allocate(pool, &consumption(month, m, faulty), m.share))
            {
                *s += a;
            }
        }
        sum
    };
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
            negated(&minus(pool, &now)),
            negated(&minus(pool, &was)),
            "In jeder Viertelstunde die Erzeugung ohne den Strom an die Gemeinschaft.",
        ),
    ] {
        let kind = if correcting {
            Kind::Difference(&before)
        } else {
            Kind::First
        };
        out.push(
            Rated {
                month,
                company: Company::Community,
                account: PLANT,
                product,
                price: price(product),
                contract: FEED_IN.into(),
                section: "einspeisung",
                description: description.into(),
                factors: vec![
                    ("Erzeugung der Anlage", pool.to_vec()),
                    ("An die Gemeinschaft", now.clone()),
                ],
                rule: rule.into(),
            }
            .line(&values, &kind),
        );
    }
    out
}

/// A fixed amount: it has no quantity, so nothing to follow through a day.
fn base_price(month: &Month, member: &Member) -> Line {
    let reference = format!("grundpreis/{}/{}", member.residual, month.key);
    Line {
        company: Company::Supplier,
        account: member.residual,
        charge: json!({
            "profile": "rated-charge@1", "client_reference": reference,
            "source_reference": supply(member), "account": member.residual,
            "product": "grundpreis", "section": "strom",
            "service_period": { "from": month.start, "to": last(month), "zone": "Europe/Berlin" },
            "net_amount": money(BASE_PRICE.parse().unwrap()), "tax_category": "S", "tax_rate": "0.19",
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

/// A company's sections, one per contract.
pub fn sections(company: Company) -> Vec<Value> {
    let section =
        |contract: String, key: &str, ordinal: u32, title: &str, law: &str, text: String| {
            json!({
                "profile": "bill-section@1", "key": key, "producer": "mako", "contract": contract,
                "ordinal": ordinal, "title": title, "legal_basis": [law],
                "blocks": [{ "id": "hinweis", "text": text }],
            })
        };
    if company == Company::Supplier {
        return MEMBERS
            .iter()
            .map(|m| {
                section(
                    supply(m),
                    "strom",
                    1,
                    "Strom aus dem Netz",
                    "§ 40 EnWG",
                    "Was die Gemeinschaft in einer Viertelstunde nicht deckt, liefern wir aus dem Netz."
                        .into(),
                )
            })
            .collect();
    }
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
    /// The residual supplier's contract engine.
    SupplierProducer,
    /// The residual supplier's clerk.
    SupplierClerk,
}

impl Who {
    /// The test suite's token for it.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Producer => super::TOKEN_P,
            Self::Clerk => super::TOKEN_A,
            Self::Second => super::TOKEN_D,
            Self::SupplierProducer => super::TOKEN_NORD_P,
            Self::SupplierClerk => super::TOKEN_NORD,
        }
    }

    const fn producer(company: Company) -> Self {
        match company {
            Company::Community => Self::Producer,
            Company::Supplier => Self::SupplierProducer,
        }
    }

    const fn clerk(company: Company) -> Self {
        match company {
            Company::Community => Self::Clerk,
            Company::Supplier => Self::SupplierClerk,
        }
    }
}

fn party(name: &str, street: &str) -> Value {
    json!({
        "name": name,
        "address": { "lines": [street], "post_code": "12345", "city": "Musterstadt", "country": "DE" },
    })
}

/// Who pays and who is paid: the members' holders at both companies, the plant's holder,
/// site and verified payout account, and each company's sections.
pub async fn open(send: &impl AsyncFn(Who, &'static str, String, Value) -> Value) {
    for m in &MEMBERS {
        for (who, account) in [
            (Who::Producer, m.account),
            (Who::SupplierProducer, m.residual),
        ] {
            let doc = super::stated(
                &format!("mako:holder/{account}"),
                &[&format!("mako:vertrag/{account}")],
                &party(m.name, m.street),
                "2026-10-01",
            );
            send(who, "POST", format!("/v1/accounts/{account}/holder"), doc).await;
        }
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
    for company in [Company::Community, Company::Supplier] {
        let body = json!({ "sections": sections(company) });
        send(Who::producer(company), "POST", "/v1/sections".into(), body).await;
    }
}

/// Deliver lines with their evidence; a reversal and its new rating in one delivery.
pub async fn deliver(
    send: &impl AsyncFn(Who, &'static str, String, Value) -> Value,
    lines: &[Line],
) {
    let corrects = |line: &Line| line.charge.get("corrects").cloned();
    let batches = lines.chunk_by(|a, b| {
        a.account == b.account && corrects(a).is_some() && corrects(a) == corrects(b)
    });
    for batch in batches {
        let (company, account) = (batch[0].company, batch[0].account);
        let charges: Vec<&Value> = batch.iter().map(|l| &l.charge).collect();
        let body = json!({ "account": account, "charges": charges });
        send(Who::producer(company), "POST", "/v1/charges".into(), body).await;
    }
    for line in lines {
        if let Some(evidence) = &line.evidence {
            let charge = line.reference().replace('/', "%2F");
            send(
                Who::producer(line.company),
                "PUT",
                format!("/v1/charges/{charge}/evidence"),
                evidence.clone(),
            )
            .await;
        }
    }
}

/// The corrected member's account at the residual supplier.
pub const CORRECTED_RESIDUAL: &str = MEMBERS[0].residual;

/// Seal a month for every member at both companies and for the plant; their bills' numbers
/// by account, the community's first.
pub async fn seal(
    send: &impl AsyncFn(Who, &'static str, String, Value) -> Value,
    month: &Month,
) -> Vec<(&'static str, String)> {
    // The corrected member pays its supplier an instalment, deducted with its tax.
    let payment = json!({
        "id": format!("abschlag/{}", month.key), "account": CORRECTED_RESIDUAL,
        "creditor": super::NORD, "date": format!("{}-15", month.key),
        "description": format!("Abschlag {} 2026", month.name),
        "amount": "45.00", "tax": "7.18",
    });
    send(Who::SupplierClerk, "POST", "/v1/payments".into(), payment).await;
    let mut numbers = Vec::new();
    let accounts = MEMBERS
        .iter()
        .map(|m| (m.account, "E-2026"))
        .chain([(PLANT, "G-2026")])
        .chain(MEMBERS.iter().map(|m| (m.residual, "N-2026")));
    for (account, series) in accounts {
        let who = Who::clerk(Company::of(account));
        let mut body = json!({
            "period": { "start": month.start, "end": month.end },
            "issue_date": month.issued, "due_date": month.due, "series": series,
        });
        let bills = format!("/v1/accounts/{account}/bills");
        let review = send(who, "POST", format!("{bills}/review"), body.clone()).await;
        body["number"] = review["number"].clone();
        body["review"] = review["review"].clone();
        let bill = send(who, "POST", format!("{bills}/confirm"), body).await;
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

/// The month as an independent checker takes it: the readings, the key, the companies and
/// the prices the bills must follow from. Quantities are decimal strings in kilowatt hours.
pub fn inputs() -> Value {
    let month = |m: &Month| {
        json!({
            "from": local::utc_text(m.from()), "step_minutes": 15,
            "period": { "from": m.start, "to": last(m), "zone": "Europe/Berlin" },
            "generation": texts(&generation(m)),
            "members": MEMBERS.iter().map(|p| json!({
                "account": p.account, "residual_account": p.residual,
                "share": Decimal::new(p.share, 4).normalize().to_string(),
                "consumption_first": texts(&consumption(m, p, m.key == OCTOBER.key)),
                "consumption": texts(&consumption(m, p, false)),
            })).collect::<Vec<_>>(),
        })
    };
    let company = |c: Company, name: &str, products: &[&str]| json!({ "creditor": c.creditor(), "name": name, "products": products });
    json!({
        "about": "Per quarter hour: pool = generation; offered = pool x share, cut toward zero at six decimals; taken = min(offered, consumption); the rest of the pool is surplus; residual = consumption - taken. The community bills gemeinschaft to each member's account and anteil and ueberschuss to the plant; the residual supplier bills reststrom and the monthly base_price to each member's residual_account. October was first billed from consumption_first, with reststrom at prices_first. In November the community corrects its October lines by the difference; the supplier reverses each October reststrom line and bills it anew from consumption at prices.",
        "plant": PLANT,
        "companies": [
            company(Company::Community, "Stadtwerke Musterstadt GmbH", &["gemeinschaft", "anteil", "ueberschuss"]),
            company(Company::Supplier, "Musterwerke Nord GmbH", &["reststrom", "grundpreis"]),
        ],
        "prices": PRICES.iter().map(|(p, price)| ((*p).to_owned(), json!(price))).collect::<serde_json::Map<_, _>>(),
        "prices_first": { "reststrom": RESIDUAL_FIRST },
        "base_price": BASE_PRICE,
        "months": [month(&OCTOBER), month(&NOVEMBER)],
    })
}
