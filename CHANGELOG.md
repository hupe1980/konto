# Changelog

konto follows [Semantic Versioning](https://semver.org); while it is 0.x, a minor version
may break the API, the HTTP contract or the configuration, and says so here. The database
schema moves forward by migration and is never edited.

## 0.2.0

konto speaks the Open Utility Stack's profiles, and the published crates know none of them.

- **Breaking, crates:** `konto-bill` no longer maps `rated-charge@1` (`Charge::from_rated_charge`,
  `RatedCharge` are gone) and `konto-collect`'s `CollectionTerms` has no profile version;
  the new unpublished `konto-stack` maps the profiles for kontod. `VatTreatment::Exempt`,
  `ReverseCharge` and `OutOfScope` carry an `Exemption` with a text, a VATEX code or both.
  A `Section` carries `facts` and `legal_basis`; the HTML and PDF bills show the facts.
- **Breaking, kontod:** sections arrive as `bill-section@1`, one per contract; terms as
  `collection-terms@1`. Charges follow the current `rated-charge@1`: `account`,
  `corrects`, `quantity` and `unit_price`, `tax_exemption`, and the period's `zone`.
  Migration 2 records sections per contract, so engines deliver their sections again.
- **The bill's digest is the stack's:** SHA-256 over the RFC 8785 form of its `bill@1`
  document, served at `GET /v1/bills/{number}/document` and named in the bill's answer.
  The household bill digests to the stack catalogue's
  `sha256:29910f2fa36bb69a2f419edfead0be64622d9ae4b4153b5d261c1a0787555e23`.
- **Erasure:** `POST /v1/accounts/{account}/erasure` erases what no law requires konto to
  keep, answers the `erasure@1` to emit with every engine contract and what konto
  retains, and collects the engines' confirmations (`KONTO_PUBLIC_URL`).
- Exempt and reverse-charge lines are billed with their exemption (BT-120, BT-121).

## 0.1.0

A preview, not for production billing.

- **Crates** on crates.io: `konto-core`, `konto-bill`, `konto-ledger`, `konto-collect` and
  `konto-render`; the `konto` command line (`cargo install konto`, or the binaries on the
  GitHub release) checks, renders and compares bills offline.
- **kontod**, the service, built from source: the charge inbox, review-then-confirm
  sealing, XRechnung 3.0 or EN 16931 and PDF/A-3b with the e-invoice embedded, the ledger
  and statement, payment allocation, collections against each sector's terms, delivery
  through a courier; SQLite or PostgreSQL with versioned migrations.
- **Customers** sign in with passkeys, share an account read-only until a date, manage
  their SEPA mandate and bill delivery, and see the accounts of every company of a group
  in one place.
- **The Kundenportal**: React and Tailwind on mako's design tokens, with „Rechnung
  nachrechnen“ running konto's own code as WebAssembly.

Known limits are listed in the [security guide](https://hupe1980.github.io/konto/docs/security/#known-limits).
