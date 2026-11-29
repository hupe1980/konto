# Changelog

konto follows [Semantic Versioning](https://semver.org); while it is 0.x, a minor version
may break the API, the HTTP contract or the configuration, and says so here. The database
schema moves forward by migration and is never edited.

## 0.1.0

A preview, not for production billing.

- **Crates** on crates.io: `konto-core`, `konto-bill`, `konto-ledger`, `konto-collect` and
  `konto-render`; the `konto` command line (`cargo install konto`) checks, renders and
  compares bills offline.
- **kontod**, the service, as binaries for Linux, macOS and Windows on the GitHub
  release: the charge inbox, review-then-confirm sealing, XRechnung 3.0 or EN 16931 and
  PDF/A-3b with the e-invoice embedded, the ledger and statement, payment allocation,
  collections against each sector's terms, delivery through a courier; SQLite or
  PostgreSQL with versioned migrations.
- **Customers** sign in with passkeys, share an account read-only until a date, manage
  their SEPA mandate and bill delivery, and see the accounts of every company of a group
  in one place.
- **The Kundenportal**: React and Tailwind on mako's design tokens, with „Rechnung
  nachrechnen“ running konto's own code as WebAssembly.

Known limits are listed in the [security guide](https://hupe1980.github.io/konto/docs/security/#known-limits).
