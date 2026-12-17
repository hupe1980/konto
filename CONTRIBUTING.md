# Contributing to konto

By opening a pull request, you license your contribution under the [Platform Contributor License Agreement](CLA.md).

## Before you open a pull request

```sh
just ci        # the gate: format, lint, purity, boundaries, tests, time budgets, WebAssembly, Kundenportal, site, licences, docs
just test-db   # kontod on PostgreSQL in Docker, when you touched the store
```

Nothing is merged until `just ci` passes. [AGENTS.md](AGENTS.md) holds the rules every change
follows: English for developers, German for customers and clerks, every legal claim with its
primary source, and the guides in `site/content/docs/` changed with the code they describe.
State every breaking change in [CHANGELOG.md](CHANGELOG.md).

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md), never in an issue.
