# AGENTS.md

Instructions for every coding agent (and person) working in this repository.
`README.md` says what konto is. It is not restated here.

## Ground rules

- **Accounts, not contracts.** konto holds party, site, contract account,
  mandate, ledger, bill and dunning. The sector contract, its rating and its
  law stay in the engines (mako, telco, emob). konto never learns what a
  Konzessionsabgabe or a Sperrung is; it receives priced lines and a section
  to place.
- **Published crates know no umbrella.** No profile name, URN or `contracts/` reference
  in a crate on crates.io; the profiles map onto konto's types in kontod (`publish =
  false`), in its `profiles` module.
- **Dependencies point down.** konto may use the money layer (`doubleentry`,
  `billing`, `en16931`, `sepa`, `rutmf`, `datev`). It never depends on an engine, and
  no engine depends on konto. They meet through role contracts only.
- **Breaking changes go into the next minor version.** konto is a 0.x preview:
  no compatibility shims, no deprecations; every breaking change is stated in
  `CHANGELOG.md`.
- **One baseline schema until production.** No konto database is in production,
  so the schema is the single baseline in `services/kontod/src/store.rs`, edited in
  place; kontod refuses an older database and it is recreated. From the first
  production deployment on, a change is a new migration at the end of `MIGRATIONS`
  and a released migration is never edited.
- **A tracked file stands on its own.** The design notes (`concepts/`) and the
  feature specifications (`specs/`) are local and gitignored. Never point into
  them: no paths, no decision, task or requirement ids, no milestones. State
  the reason in a clause where the reader is, or leave it out.
- **Every legal claim cites its primary source**, as `[EnWG § 40 Abs. 1]`,
  from the published text, never from memory.
- **Never discard work you did not make.** No `git checkout`, `restore`,
  `reset --hard`, `stash` or `clean` over changes you have not read.

## Language

**English** for everything developers read: identifiers, files, comments,
docs, commit messages, logs and tests. **German** for everything a customer or
clerk sees, with German dates, numbers and money (`31.12.2026`, `1.234,56 €`).
German domain terms without an exact English word keep their German name
(`Abschlag`, `Gutschrift`, `Sperrung`).

## Comments and docs

Concise. Comment the *why* the code cannot say, never the *what*. Docs state
the current truth: no history, no backlog, no "next steps".

The guides live in `site/content/docs/` and change with the code they describe.
`just site` checks every internal link; a test keeps the HTTP API and refusal-code pages
equal to the router and `RefusalKind`. READMEs stay short and point to the guides.

## Build and test

```bash
just ci     # the gate: format, lint, purity, boundaries, tests, time budgets, WebAssembly, Kundenportal, site, licences, docs
just msrv   # build on the minimum supported Rust version
```

Nothing is done until `just ci` passes.
