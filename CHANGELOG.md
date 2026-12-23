# Changelog

konto follows [Semantic Versioning](https://semver.org); while it is 0.x, a minor version
may break the API, the HTTP contract or the configuration, and says so here.

## 0.22.0

A bank channel: every confirmed run reaches the bank once over EBICS, and the bank's files
come back by themselves.

**Breaking**

- `POST /v1/bank/files` is decided by the action `bank.transmit`, held by `clerk` and `bank`.
- `konto-core`: `RefusalKind::TransmissionSettled`; `ALL` has 92 kinds.
- The database schema is new; recreate the database.

**Added**

- `ebicsd`: sends confirmed direct debit (pain.008) and payout (pain.001) runs to the bank
  over EBICS 3.0, claimed before the first byte so that none goes twice, and delivers camt.053,
  camt.054 and pain.002 to kontod, acknowledged at the bank only once kontod answered. A file
  kontod refuses is kept in a quarantine. A run whose upload answer was lost is settled from
  the bank's customer protocol (HAC), found by its file's SHA-256. `ebicsd check` names what
  works.
- The role `bank` for ebicsd's token, and the bank outbox: `GET /v1/bank/outbox`,
  `GET /v1/bank/outbox/{run}` (the file, with its SHA-256), and `…/claim`, `…/sent`,
  `…/failed`, `…/requeue`. A run states its `transmission`; a second report of a different
  outcome is refused `409 transmission_settled`.
- The Desk lists a run the bank channel could not settle; a clerk reports it sent or sends it
  again.
- The image target `ebicsd`.

## 0.21.0

A holder named in one piece, the day they agreed to e-mail, and refusals that name the field.

**Breaking**

- A profile document konto cannot take is refused `422 document_invalid`, whose detail names
  the member's path (`party: unknown field nickname`); it was `invalid_text` or
  `event_invalid`. `event_invalid` is the CloudEvents envelope only.
- `konto-core`: `RefusalKind::DocumentInvalid`; `ALL` has 91 kinds.
- `de.konto.holder.changed` to e-mail carries `delivery.consented_on`, the day of the change.

**Added**

- `account-holder@1`: a person as `full_name`, for a system with one name field; the bill
  names it as given. Both name forms, or neither, are refused.
- `account-holder@1`: `delivery.consented_on` is kept as the day of consent to e-mail
  [UStG § 14 Abs. 1 Satz 5]; refused for `post` and `peppol` and for a day still to come.

## 0.20.0

Each engine learns what became of its money, per charge; a credit settles only what its terms
allow; a business is never sent paper alone.

**Breaking**

- Engines no longer receive `de.konto.payment.booked`, `.released` or `.returned`; those go to
  the operator only. An engine reads `de.konto.payment.outcome` (`payment-outcome@1`).
- A credit settles the debits of its own contract only, unless `collection-terms@1` says
  `set_off: "any"`; `"none"` settles nothing. A payout pays what is left after that, not the
  account's net balance. A changed rule makes a reviewed payout run stale.
- `konto-ledger`: `Standing` has `credit` beside `owed`, which is no longer negative;
  `Standing::balance` gives the one figure. `ItemDraft` has `charges`, `Item` has
  `set_off`.
- `konto-bill`: `Buyer` has `peppol_id` and `business`. An end price's net is taken out per
  line, rounded once, so an engine computes the same net.
- `konto-core`: `RefusalKind::EinvoiceRouteMissing`; `ALL` has 90 kinds. `NARR` reads
  „Grund im Text angegeben“.
- `konto-events`: `Channel::Peppol`.
- `bill@1`: end prices are `gross` on the line and its VAT group; the
  `de.konto.end-prices` extension is gone.
- `GET /v1/accounts/{account}/settings`: `delivery` has `electronic_only` and may be
  `peppol`.
- An organization in Germany stated by post without `contact.email` or a PEPPOL participant
  is refused `422 einvoice_route_missing`, as is its switch to post or a failed delivery
  requeued to paper.
- The design tokens file is `konto.css`; the stack design is at `0701943357d9`.
- The database schema is new; recreate the database.

**Added**

- `payment-outcome@1` to each engine for its own contracts and charges: `booked`,
  `released` and `returned` with the contract, `set_off` and `paid_out` with the parts of
  its charges they settled.
- `konto-ledger`: `Share`; `Books::payment_shares`, `returned_shares`, `payout_shares` and
  `set_off_shares` name the charges a movement settled, from the journal alone;
  `SetOff` and `Books::set_off`.
- The PEPPOL channel: `account-holder@1` with `peppol` delivers XRechnung in UBL to the
  participant, whose EAS scheme is checked; `konto_render::peppol`.
- A delivery changed in the portal goes back to the engine whose statement leads the
  account, as its `account-holder@1` with `producer` `konto` (`de.konto.holder.changed`).
- The account screen shows a credit paid out beside what is open (`payout`).

## 0.19.0

A payment can be taken back: by the bank, or by a clerk who booked it to the wrong account.

**Breaking**

- `konto-service`: `Problem::Gone` is `{ detail, next }`; the `410` body has `next`.
- `konto-ledger`: `BookedPayment` has `returned`, `StatementLine` has `payment`.
- `konto-events`: `ALL` has 14 types.
- `GET /v1/worklist`: a bank line going out that matches a payment has the action
  `return_or_dismiss` and lists the payments under `returns`.
- `POST /v1/bank/lines/{id}/assign` takes `{account, contract?}` for money in or `{payment}`
  for money out; a line assigned again after its payment was taken back books
  `bank-<line>-2`.

**Added**

- `Books::return_payment`: what the payment settled is owed again, with its contract and due
  day; money kept for a contract is gone, a credit it paid out is owed again.
- A bank statement's debit with a return reason (FRAD, DUPL, CUST, …) under the end-to-end id
  of a payment of the same amount takes that payment back. Other such lines wait at the Desk,
  which offers the payments they may take back.
- `POST /v1/payments/{id}/return` with `{reason}`: a clerk takes back a payment booked by
  mistake, and its bank line is open again.
- `de.konto.payment.returned`, to the operator and the engine of the payment's contract;
  `GET /v1/payments/{id}` shows `returned`.
- The feed's `410` names `next`, the cursor to continue from.
- German labels for the SEPA credit transfer return reasons.
- Desk: „Als Rückgabe buchen“ on a bank line going out, „Zurücknehmen“ in an account's
  Verlauf.

**Fixed**

- `GET /v1/payments/{id}` answered `open` as `"0"` for a payment fully applied; it is `"0.00"`.

## 0.18.0

A consumer price is billed to the cent, and a prepaid top-up pays its own contract only.

**Breaking**

- `konto-bill`: `Charge` has `tax_included`; a fixed amount is `ChargeAmount::Fixed { amount }`
  (`net` before, in JSON too); `ComputedLine` and `VatGroupTotal` have `gross`;
  `PaymentReceived` has `contract`. A bill without end prices keeps its digest.
- `konto-ledger`: `Item` has `earmark`; `konto-events`: `payment::Booked` has `contract`.
- `POST /v1/accounts/{account}/bills/preview` answers `200` with `"bill": null` and a
  `message` when no charge ends in the period; review refuses with `422 nothing_to_bill`.
  Both used to answer `422 empty_section`.
- `rated-charge@1`: quantity times unit price is compared exactly. A product that a decimal can
  only round used to pass.
- The database schema is new; recreate the database.

**Added**

- `rated-charge@1` may state `gross_amount`, an end price including VAT, instead of
  `net_amount`. The customer pays exactly that; the VAT is taken out of the sum per rate and
  shown on screen, in the PDF and in the e-invoice.
- Payments for one contract: `PUT` and `DELETE /v1/payment-references/{reference}` register an
  RF reference (ISO 11649); a transfer that carries it settles that contract only, in bills,
  allocations, debit runs and payouts. The engine reads it at `GET /v1/payments/{id}`, and
  `POST /v1/payments/{id}/release` lets the rest settle the whole account.
- `contract` on `POST /v1/payments` and `POST /v1/bank/lines/{id}/assign`; the inbox names the
  account's `contracts` to choose from.
- `de.konto.payment.booked` also goes to the engine of the payment's contract, and
  `de.konto.payment.released` is new.
- Kundenportal and Desk: „Für einzelne Verträge bezahlt“, with „Freigeben“ for a clerk, and
  the end price beside its line.

**Fixed**

- A structured creditor reference in a bank statement was dropped; it is now matched and kept
  with the line.

## 0.17.0

A status report from the bank reopens only what it names, and what it leaves unclear waits for a
clerk.

**Breaking**

- `GET /v1/worklist`: a bank line that is no incoming payment has the action `dismiss`
  instead of `assign_or_dismiss`; assigning one was always refused.

**Fixed**

- A pain.002 that rejected one transaction without quoting its `OrgnlEndToEndId` reopened
  every debit of the run. It now books nothing and stays an open bank line for a clerk.
- A rejection that names no debit or payout of its run was dropped silently; it stays an open
  line too. A transaction listed without a status in a rejected block or file is rejected.
- A pain.002 that rejects the file and also lists its transactions with other reasons was
  refused halfway with `422`. Each debit is booked once, with its most specific reason.

## 0.16.0

One account also for the invoices konto did not write, no charge left behind, and a bill's
recipient from the contract system.

**Breaking**

- An id or number already taken by other content answers `422` instead of `409`:
  `duplicate_id`, `event_conflict`, `bank_file_changed`. Repeating the request cannot help,
  and an outbox that retries `409` no longer does. `409 correction_conflict` and
  `409 idempotency_key_in_flight` carry `Retry-After`: they pass by themselves.
- A bill takes every open charge whose service ends within its period, late regular charges
  included; they used to be refused or stay behind unseen.
- `konto-bill`: `assemble` takes the period and an optional `charges_end` as one pair;
  `Charge::billable_in` is `Charge::billable_until`; `BillRequest` has `charges_end`.
- `konto-ledger`: `Books::post_bill` answers `None` for a bill over 0,00 €, which books
  nothing; `EntryKind` has `Receivable`.
- A line's id is `<engine>:<client_reference>`, `mako:strom-2027-01-arbeit`: on the bill, in
  its labels, the inbox and `GET /v1/bills/{number}/evidence/{charge}`. Two engines may
  choose the same reference; both lines are kept. An engine still sends, and is answered
  with, its own reference.
- `konto-core`: a `ChargeId` has at most 193 characters (`MAX_CHARGE_ID_LEN`).
- The schema stores invoices from elsewhere and stated holders: a database of 0.15 is
  refused and must be recreated.

**Added**

- **Invoices from elsewhere:** `POST /v1/receivables` books an invoice another system
  numbered, sealed and sent, by number and digest, with net and tax per contract, section
  and rate, its due date and mandate; or its full cancellation. The Kontoauszug, payments,
  direct debits, dunning, the Übergabe, DATEV and the Desk's search treat it as an open item
  like any other. A number names one invoice, whoever sealed it. New refusal
  `cancellation_mismatch`.
- **The holder from the contract system:** `POST /v1/accounts/{account}/holder` takes an
  engine's `account-holder@1`: who its contracts are billed to, where, by which channel and
  from which day. A move is announced ahead and used from its day. An engine names only its
  own contracts, and cannot redirect an account another holder id leads.
  `GET …/holder` also answers `delivery`, `stated_by` and `next`.
- **„Rechnungsempfänger“** on an account at the Desk: recipient, delivery, who stated it and
  the change ahead.
- **No charge left behind:** preview and review name the charges that wait (`later`), and
  `charges_end` bills them in advance. Lines read „Nachberechnet“ and „Im Voraus“, in the
  bill and in the e-invoice's line note.
- **„Noch nicht abgerechnet“** on an account at the Desk: what was delivered and is on no
  bill yet, with period and net. `GET /v1/accounts/{account}/charges` answers the same as
  `lines` with `net` and `net_de`.
- `bill-section@1` with `basis`, the norm behind a fact or block.

**Fixed**

- A bill whose every amount is 0,00 €, such as a correction of a few watt hours, was refused
  by the ledger. It is sealed and sent.
- The keyboard focus ring has the contrast WCAG 2.2 asks for (design `72d34a593c0b`).

## 0.15.0

The clerk's Desk: staff sign in as people, find an account by what a customer says and
work through what waits for a person. And the operator-owned edges: the operator's
security.txt and legal texts, one header baseline on every answer, a known state after a
crash.

**Breaking**

- The schema stores a holder's folded search key and when a delivery last changed: a
  database of 0.13 is refused and recreated.
- `GET /v1/me` has `staff` and `working_at`; the policy allows `me.use` to every signed-in
  session (`signed`) instead of listing the customer role.
- `KONTO_SECURITY_CONTACT` and `KONTO_SECURITY_POLICY` are gone, and so are the
  maintainers' fallback contact and the `Expires` kontod set itself. kontod serves the
  operator's own signed file from `KONTO_SECURITY_TXT` or answers 404.
- A change of the holder, payment, delivery or payout account needs `If-Match` with the
  tag of `GET …/holder` or `GET …/settings`: `428 precondition_required` without it,
  `412 precondition_failed` when stale. The holder's first `PUT` needs none.
- A session's `POST`, `PUT` or `DELETE` is refused `403 foreign_origin` unless the browser
  vouches for it. `Sec-Fetch-Site`, where sent, must be `same-origin` or `none`, and
  `Origin`, where sent, must be the sign-in origin. At least one of the two must be sent.
- A confirmation with a review already used by the same actor answers what it confirmed
  (`200`, `Idempotent-Replayed: true`) instead of `409 review_already_used`.
- A payment sent again under its `id`, and the same outcome reported again on an Übergabe,
  answer with `Idempotent-Replayed: true`, as a key's replay does.
- `/readyz` answers `ok` plus one `Warnung:` line per operator task, and `503` with
  `Retry-After`.
- The schema's `used_reviews` keeps each confirmation's answer.
- `konto_core::is_target_day` and `konto_core::next_target_day` are gone; kontod uses
  sepa's TARGET calendar.

**Added**

- **Staff sign in as people.** `POST /v1/staff/invitations` invites a colleague by name
  (a code shown once, 14 days); redeemed with a passkey or the operator's login, the
  session acts as `clerk` at that creditor, recorded as `person:…`, so a payout account
  still needs a second person. `GET /v1/staff` lists staff, their sign-in methods, open
  invitations and the access ended last; `DELETE /v1/staff/{id}` ends access at once, never
  the creditor's last from a session (`409 staff_last`). Every clerk route takes a staff
  session; who works for several creditors redeems each invitation, chooses one at the
  Arbeitsplatz and names it with `?creditor=`.
- **Find an account:** `GET /v1/search?q=` by account number, holder name (case and accents
  ignored, `%` and `_` as text), bill number or mandate reference; at most 20, each with
  what is open and when it is due (`422 query_too_short` under 2 or over 100 characters).
- **The worklist:** `GET /v1/worklist` lists returned debits still open, bank lines no rule
  placed, payout accounts waiting for a second person and bills that could not be
  delivered, the oldest first, each with its age, a German sentence and the action that
  settles it. Nothing is stored for it.
- **The Arbeitsplatz** in the Kundenportal: search as one types (`/`, ↓, ↑, Enter), a count
  per kind that filters the worklist, every action in place (a payment assigned after a
  search that starts from its payer and a confirmation), an account as its customer sees
  it with „Kunden einladen“ to read out or print, and the colleagues with invite and end.
  Checked with axe in light and dark; the sandbox seeds a colleague's invitation and the
  worklist; `just screenshots` also shows the Desk.
- **security.txt as RFC 9116 means it.** `kontod security-txt` drafts the file with a
  `Canonical` per public host and `Expires` at most a year ahead; the operator signs it
  (`gpg --clearsign`). kontod serves it byte for byte at `/.well-known/security.txt`, reads
  it on every request, and redirects `/security.txt` there (308). It is served only with
  `Contact`, one `Expires` within a year and a `Canonical` for `KONTO_PUBLIC_URL`. `/readyz`
  says why one is refused, warns 30 days before `Expires`, and says when it has expired;
  none of this makes kontod unready.
- **One header baseline on every answer:** `nosniff`, `Referrer-Policy:
  strict-origin-when-cross-origin`, `Cross-Origin-Opener-Policy: same-origin`, a
  `Permissions-Policy` that allows only passkeys, `default-src 'none'` on JSON,
  `Cache-Control: no-store` on `/v1`, and HSTS for a year behind an `https://` public URL
  (`KONTO_HSTS` adds `includeSubDomains` and `preload`). The portal's page gets a fresh nonce
  on every load, with `'strict-dynamic'` and Trusted Types. Signing out sends
  `Clear-Site-Data`. `429` and `503` carry `Retry-After`.
- **Legal texts.** `KONTO_LEGAL` names a directory with the operator's imprint
  [DDG § 5 Abs. 1], privacy notice [DSGVO Art. 13] and accessibility statement
  [BFSG § 14 Abs. 1, Anlage 3 Nr. 1]. `GET /v1/legal` serves them, and the Kundenportal
  links them from every screen, adding the market surveillance authority. A missing text is
  left out, and `/readyz` warns while the portal is served.
- **Conditional changes:** strong `ETag` on `GET …/holder` (new) and `GET …/settings`, and
  the new tag on every change. The portal sends `If-Match` and, when someone changed the
  state since, shows the current state and asks to save again.
- **The API catalog** at `/.well-known/api-catalog` [RFC 9727]: `/v1` with its OpenAPI
  document, guide and event types.
- **What the bank says of a run:** `GET /v1/debit-runs/{run}` has `bank`, either `booked`
  (with the day), `pending` or `unconfirmed`.
- **Screenshots** of the account screen and the Desk, light and dark at 1600×1000:
  `just screenshots` writes `site/static/screenshots/konto-{account,desk}-{light,dark}.png`.

**Fixed**

- **A correction sent twice at once is stored once.** When an identical delivery committed
  a correction while the other was still reading its line, the other placed the same
  correction again at the next position and was refused `409 duplicate_id`, or
  `422 correction_unbalanced` for a Storno. It happened on both databases, for REST and
  for signed events. A correction found in its stored line is now a replay; another body
  under its reference is still `duplicate_id`.
- **A crash after the effect ends in a known state.** A bill, allocation, debit run or
  payout run confirmed again after kontod died past its commit answered
  `409 review_already_used`. The client then could not tell whether its run existed. The
  answer is now the confirmed outcome, kept with the effect.
- The portal's Verlauf no longer runs the date into the entry.

**Changed**

- sepa 0.12: statement lines read the bank's references and remittance through `refs` and
  `remittance`, and a return reason through `ReasonCode`; a debit run is checked through
  sepa's read-back of its blocks, sequence types, collection day and totals. The pain.008
  file is byte for byte unchanged. cloudevents-kit 0.3.

## 0.13.0

The bank side: konto collects by direct debit, reads the bank's statements, books what
comes back, and takes over another ledger.

- **Direct debit runs:** `POST /v1/debits/review` proposes a run for a collection date and
  `POST /v1/debits` confirms it, both on kontod's German today, so no run can be dated
  back; `GET /v1/debit-runs/{run}/pain.008` is its one file, FRST and RCUR in their own
  groups, the same bytes on every read. The sequence type follows the
  mandate's use; the bill is the pre-notification, sent at least
  `KONTO_PRENOTIFICATION_DAYS` (default 14) before the collection
  [EPC016-06 2025 v1.1, §4.3.4 PT-04.02]; the date is a TARGET2 business day no earlier than
  the next one [Guideline (EU) 2022/912 Annex I Appendix V para 2]. A review lists every
  mandate it leaves out, with the reason.
- **Bank statements:** `POST /v1/bank/files` takes a camt.053, camt.054 or pain.002 as it
  came from the bank. konto checks the account and the balances, then matches each line by
  end-to-end id, mandate, the reference in the remittance text and the IBAN. A line with
  one candidate is booked as a payment; any other waits in `GET /v1/bank/lines` for a
  person to assign or dismiss, with a German note why. A file read twice books nothing
  twice; a changed file under the same message id is refused.
- **Returns:** a return from camt or pain.002, or entered by hand
  (`POST /v1/debits/{id}/return`), reverses its collection, books the bank's fee as its own
  line as damages [BGB § 280 Abs. 1], and reaches dunning with the reason in German
  („Rücklastschrift: Deckung unzureichend (AM04)“). An account with a returned item is not
  collected again until that item is paid. A reason that says the mandate cannot serve
  again (AC01, AC04, AC06, AG01, MD01, MD07, SL01 [EPC173-14 v8.0]) ends it in the same
  booking, unless a newer mandate replaced it, and emits `de.konto.mandate.changed`
  `ended`; the account pays by transfer from then on.
- **The customer sees the debit:** the account's `open` carries the confirmed debit (day,
  amount, the masked IBAN for the holder only), the return while it is open (reason, fee,
  the transfer that settles it) and the `notice` the account leads with. The Kundenportal
  shows it on „Ihr Konto“ and „Ihre Konten“; „Bezahlen“ says why a return ended the
  mandate and opens the form for a new one.
- **Taking over another ledger:** `POST /v1/ledger/imports` opens accounts with their open
  items, balances and mandates against `Equity:Opening`, after proving every account's
  items against its balance and all balances against the total; one wrong sum refuses the
  whole import. The mandates keep their history, so the first collection is RCUR where
  the old ledger had already used them.
- **New events:** `de.konto.debit.confirmed` and `de.konto.debit.returned`.
- **New refusals:** `statement_foreign`, `statement_unbalanced`, `bank_file_changed`,
  `not_a_target_day`, `import_unbalanced`, `import_conflict`.
- **One look with the stack:** the Kundenportal is built on the Open Utility Stack's
  design (`stack.css`, `Icon.tsx`); mako's tokens are gone. A status is a word, an icon and
  a tint; every accessible name comes from one catalogue. `?gallery` shows every component
  in every state, and axe checks it in light, dark and more contrast; a design lint refuses
  raw colours, durations and off-scale sizes.
- **security.txt:** kontod serves `/.well-known/security.txt` (RFC 9116), expiring a year
  ahead. `KONTO_SECURITY_CONTACT` names the operator's own contacts (`https:`, `mailto:`,
  `tel:`, comma-separated) and `KONTO_SECURITY_POLICY` its policy; without them it names
  konto's maintainers.
- **Operations:** kontod logs through `RUST_LOG` (default `info`) as text or, with
  `LOG_FORMAT=json`, one JSON object per line. CI lists the HTTP API's breaking changes
  against the last release (oasdiff) and checks advisories every week. `just dev`,
  `just db-up` and `just db-down` are the stack's common commands.
- **Fixed:** an in-memory SQLite database (`sqlite::memory:`, as `just dev` uses) lost its
  tables when the pool replaced a connection, failing a sign-in after ten idle minutes and,
  now and then, the Kundenportal's browser check. The sandbox logs as kontod does.
- **Dependencies:** `billing` 0.21, `en16931` and `en16931-formats` 0.14.
- **Contributions** are licensed under the Platform Contributor License Agreement
  (`CLA.md`, `CONTRIBUTING.md`).
- **Breaking:** the schema has new tables (`debit_runs`, `debits`, `bank_files`,
  `bank_lines`, `imports`) and `mandates.used` and `end_reason`; recreate the database.
  `konto_service::migrate::open` returns a `Database` (its `pool`, and the connection that
  keeps an in-memory database alive).
  `konto_ledger::Item` has `returned` and `fee`, `Mapping` has `opening`,
  `konto_collect::Claim` has `returned` and `ContractAssessment` has `returns`;
  `konto_events::ALL` has twelve types.

## 0.12.2

- **A retry after a timeout is a replay:** an engine that sends a delivery again while its
  first attempt is still being stored gets 200 and the line is stored once; it was refused
  `409 correction_conflict` on PostgreSQL. A colliding delivery is decided once more
  against what the other stored: the same document is a replay, another body
  `duplicate_id`, a correction whose position was taken `correction_conflict`.
- **The community's month is a fixture:** `services/kontod/tests/fixtures/community.json`
  is what `just community` prints; a test fails when it changes.
- **A reference is the tenant's:** a test keeps one engine's line out from under another
  engine's `client_reference` (`409 duplicate_id`).
- **Every scenario on PostgreSQL:** CI and `just test-db` run all of kontod's tests against
  PostgreSQL; the correction, ledger and convergent scenarios had been left out of CI.

## 0.12.1

- **The inbox reads in a line's order:** `GET /v1/accounts/{account}/charges` lists each
  line, then its open corrections by position, whatever references the engine chose. With
  hashed references it listed them by reference, a Storno before the corrections it
  follows.
- **Signed revisions under hashed references:** the consumer test sends mako's sequence
  under SHA-256 references, checks every correction by its id, and expects one `applied`
  and one `replayed` per event.

## 0.12.0

A line keeps its history: readings revised again and again, a price corrected after a
difference, and two corrections at once all bill each quantity once.

- **A line and its corrections:** every correction names the original line and takes the
  next position in its history. konto keeps what the line stands at. The correction that
  brings it to zero is its Storno; the first one after a Storno on the same bill is its new
  rating; every other one is a difference. Readings of 10, 20, 10 and 0 kWh (corrections
  +10, −10, −10) read „Korrektur“, „Korrektur“, „Storno“ and net to zero.
- **Never past zero, one price at a time:** a correction that would turn a line into its
  opposite, or bill it at another unit or price, or without quantity, while it still
  stands, is refused (`correction_unbalanced`). A price change after a difference is the
  Storno of the line as it stands and its new rating. A line takes at most 100 corrections.
- **Races leave one:** two deliveries correcting one line at once cannot both land; the
  later gets the new `409 correction_conflict` and is sent again unchanged.
- **One rule for evidence:** a correction's trace is the line's whole trace after it, a
  Storno's every interval at zero. Its quantity is that sum minus the sum of the position
  before it, which the Herleitung takes from the sealed bill that carried it.
- **Consumer fixture:** `services/kontod/tests/fixtures/revisions.json` holds mako's
  sequence of revised readings with traces; konto's tests run it by REST and by signed
  events, each correction sent twice.
- **Fixed:** a difference equal to minus the original line was taken for its Storno, so a
  later difference that brought the line to zero was refused as a second Storno.
- **Fixed:** a price could not change after a difference: only minus the original line
  counted as its Storno.
- **Fixed:** a correction's evidence was explained against the original line's trace, so a
  second correction never added up.
- **Breaking:** a correction naming a correction is refused (`correction_unknown`). Charges
  and bills carry `position` on corrections, and the bill digest covers positions and
  Storno marks. `Evidence.corrected` is now `previous`, and `konto_bill::Corrected` is now
  `Previous`. `Charge::negates` and `Charge::reprices` are gone; `konto_bill::Line`
  decides. A Storno's evidence is every interval at zero, no longer the old trace. The
  schema baseline replaced `charges.reverses` with `corrects` and `position`: a 0.11
  database is recreated.

## 0.11.0

One bill carries electricity, gas and fibre from different engines, each line under its
own producer, and an engine asked to suspend a supply can check the claims behind the
order against its own lines.

- **Each engine under its own contracts:** a contract `<producer>:<kind>/<id>` belongs to
  its producer. An engine delivers sections, collection terms and charges only under its
  own contracts; anything else is refused with the new `403 foreign_contract`. So no
  engine replaces another's section text or terms, and no line lands in another engine's
  section. A token without an engine is not bound.

- **The engine's own lines per claim:** `GET /v1/orders/claims` names, for every claim the
  reviewer decided on, the charges of its bill under the contract by the engine's
  `client_reference` and evidence digest, and for a correction what it `corrects` and its
  `kind` (`difference`, `reversal`, `rerating`). Two supply points billed the same amount
  are two references; each claim carries its `bill`, its `posting` as a number, and a
  German `sentence`.
- **Said, not guessed:** each claim and the answer say `trace`: `traced`, `incomplete`
  (lines of another engine withheld, counted in `withheld`) or `untraced` (bill
  unreadable). The answer stays the one fixed at the decision.
- **A charge belongs to its engine:** konto records which engine delivered each charge,
  by token or signed event, and never names it to another engine.
- **Fixed:** the schema baseline kept the name it had in 0.8 while 0.9 and 0.10 changed it
  in place, so an older database passed the check and failed later on a missing column. The
  baseline's name now carries its statements' digest, kept by a test, and an older
  database is refused at start.
- **Fixed:** kontod described a claim's key as bill and contract and parsed it itself; the
  key is made and read in one place, `konto_ledger::bill_posting`.
- **Documentation in German:** the start page and every guide in English and German, with
  `hreflang`, a language switch, per-language search, and the German guides in `llms.txt`.
- **Fixed:** an engine could replace another engine's collection terms by naming its
  contract.
- **Breaking:** a section, terms or charge under another engine's contract is refused
  (`foreign_contract`). `sources` and `matched` are gone from the claims answer. The same
  reference delivered by another engine is refused (`duplicate_id`) instead of being a
  replay. An open item that is neither a bill's, a payment's nor a payout return's has the
  key `entry/{entry}#{index}`. The schema baseline gained `charges.engine`: a 0.10 database
  is recreated.

## 0.10.0

Every e-invoice line says what it bills, and a late price is corrected so that nothing is
billed twice.

- **Lines:** each EN 16931 line carries its service period (BG-26) when it lies within the
  bill's period, the contract (BT-128), the producer's product (BT-155), and a note
  (BT-127) with the section, the correction's kind, the bill it corrects and, outside the
  bill's period, the service period.
- **The e-invoice is named:** HTML, PDF and `GET /v1/bills/{number}` (`einvoice`) say
  which profile the bill carries, in which syntaxes, and whether it is in the PDF.
- **Reversal and new rating:** a late change of a dated price arrives as the corrected
  line's exact negation and the whole quantity at the new price, in one delivery. konto
  recognises the reversal itself, shows the pair as „Storno“ and „Neu berechnet“ with the
  price before and now, and explains both to the quarter hour. A correction at another
  price without its reversal, or a second reversal of a line, is refused
  (`correction_unbalanced`). `GET /v1/bills/{number}` answers each correction line's tag
  and note (`labels`).
- **Two companies in the demo:** the energy community's residual supply is billed by a
  second company, which reverses and re-rates October in November. `just community` names
  which company bills what, and the prices October was first billed at.
- **Fixed:** a suspension kept only the first 500 of the claims its decision assessed, so
  an engine could not tell a complete set from a cut one. `GET /v1/orders/claims` now
  answers every claim, up to a case's 10,000, and their `total`.
- **DATEV:** a Buchungstext keeps what the batch's character set can hold, umlauts
  included (datev 0.2).
- **Breaking:** a sealed bill's `preceding` names the corrected charges, and a charge
  carries `reversal`; both are in the bill's own digest. The view's line has `tag` and
  `note` instead of `correction`. The schema baseline gained `charges.reverses`: a 0.9
  database is recreated. The `bill@1` document and its digests are unchanged.

## 0.9.0

konto hands its books to the general ledger: SAP or any ERP as a numbered Übergabe, DATEV
as a booking batch per month.

- **Übergabe:** `POST /v1/ledger/handovers` cuts everything booked since the last one:
  postings summed per date, kind and account pair, the documents behind them, totals per
  account and a digest, after proving the journal extends the previous head. One is open at
  a time (201, 200 the open one, 204 nothing new). The adapter reports it posted, with its
  reference and optionally the ledger's turnover, which konto compares to the cent, or
  rejected, which the next cut supersedes. `GET /v1/ledger/months/{month}` says per day
  what is handed over, posted and reconciled, and whether the month can close.
- **Mapping:** `KONTO_LEDGER` maps each creditor's accounts: one collective receivables
  account, a transit account for the bank, revenue and expense per section, VAT per
  category and rate, and the adviser's confirmation that no target account computes tax.
  An unmapped account refuses the cut, named.
- **DATEV:** with `datev` in the mapping, `GET /v1/ledger/handovers/{number}/datev/{month}`
  answers an EXTF Buchungsstapel, summed or per document: the same bytes every time, no
  personal data, no field a spreadsheet would run as a formula. Every Übergabe names its
  months.
- **`konto check`** checks an Übergabe offline, and with `--datev` proves a batch posts
  exactly its lines.
- **Role `accounting`** (Cedar action `books.handover`); refusals `ledger_off`,
  `ledger_unmapped`, `handover_settled` and `datev_refused`.
- **Fixed:** a Gutschrift was booked as negative revenue and output VAT. It now books to
  `Expenses:{section}` and `Assets:VAT:Input:{category}-{rate}`.
- **Breaking:** every Gutschrift's journal changes with the fix above. The schema baseline
  gained the `handovers` table: a 0.8 database is recreated.

## 0.8.0

A billed quantity explains itself down to the quarter hour, and kontod comes as an image
with the Kundenportal and a demo community.

- **Evidence:** a producer delivers the document behind a charge's
  `rating_evidence_digest` (`PUT /v1/charges/{id}/evidence`); konto accepts only the document
  under that digest, without a gap and adding up exactly. `GET
  /v1/bills/{number}/evidence/{charge}` serves it as the bill is read. The Kundenportal's
  „Herleitung“ shows the rule, the days and their quarter hours, a correction before and now;
  the browser, `konto check --evidence` and `konto_bill::explain_line` check it against the
  sealed bill. Erasing an account deletes it.
- **Gutschrift:** shown from the generator's side everywhere, with its own wording in the
  comparison of two bills. It deducts no payment (`foreign_input`), and one whose corrections
  exceed the supply says „Zu zahlen“.
- **Instalments:** a payment may state the VAT in it (`tax`); the final invoice lists every
  instalment with its day and tax in HTML, PDF and the e-invoice, and each tax once.
- **kontod serves the Kundenportal** at `/portal/` when `KONTO_PORTAL` names its directory.
- **Image and demo:** a container image with both, published with SBOM and provenance;
  `kontod healthcheck`; `just demo` runs an energy community's two months on PostgreSQL;
  `just doctor` checks the tools.
- **Simulated clock:** `KONTO_ENVIRONMENT=development` and `KONTO_CLOCK=simulated:…`, moved
  over `/api/v1/dev/clock`. Webhook signatures, event delivery and provider tokens stay on
  real time.
- **Demo data:** addresses end in `.example`, market locations have a right check digit.
- **Breaking:** `order@1` items carry `lifts` and `bill@1` says `kind: "self-billed"`; the
  copies in `extensions["de.konto"]` are gone. `PaymentReceived` gains `tax`, `Variance`
  gains `self_billed`, and an invoice is not compared with a Gutschrift. In `konto-service`,
  `Outgoing` gains `written` and `outbox::append` loses its time. The schema baseline gained
  the `evidence` table: a 0.7 database is recreated.

## 0.7.0

konto's facts become events other systems build on, and the shell kontod runs on is
published for services of your own.

- **Events:** every payment, sealed and delivered bill, mandate change, suspension decision
  and lift, site binding, payout and erasure writes a CloudEvent in the transaction of its
  fact. Each is addressed to the operator, an engine or both; an engine also receives its
  orders (`de.konto.order.requested`) and erasures as events. Read them by cursor at `GET
  /v1/feed` (`subscriber` token, or a producer for its engine), or have kontod push them,
  signed with Standard Webhooks and in order, to `KONTO_SUBSCRIBERS`. `GET
  /v1/subscriptions` shows how far each got, `GET /v1/event-types` lists every type.
- **Operations:** `/livez`, `/readyz` and the new `/metrics` (OpenMetrics) answer on their
  own listener, `KONTO_OPS_BIND` (default `127.0.0.1:9090`); SIGTERM shuts down gracefully.
  Every variable can come from a file as `KONTO_<NAME>_FILE`.
- **`konto-events`:** the `de.konto.*` types with schema URIs and data classification
  (`no_std`, no dependencies), typed payloads, envelopes through cloudevents-kit, and the
  JSON Schemas published at each type's `dataschema`.
- **`konto-service`:** migrations, configuration, RFC 9457 problems, Standard Webhooks,
  inbox, transactional outbox, delivery and the operations listener, with a complete
  example service (`examples/dunning_letters.rs`).
- **Inbox:** every envelope of a batch is checked before the first is applied, and needs
  `time` and `partitionkey`.
- **Breaking:** `/livez` and `/readyz` left the API port. New role `subscriber`, Cedar
  entity `Feed` and actions `feed.read` and `subscription.read`. `KONTO_PUBLIC_URL` is
  required with subscribers. `kontod::problem` re-exports `konto_service::problem`; the
  store's writes take the events they write, `Sender.keys` is `konto_service::webhook::Keys`.
  The schema baseline gained the `outbox` and `subscriptions` tables: a 0.6 database is
  recreated.

## 0.6.0

konto pays out: a generator's feed-in is billed as a Gutschrift and paid by SEPA credit
transfer, and so is any customer's Guthaben.

- **Feed-in sites:** a binding names its `purpose`, `supply` or `feed-in`; an account holds
  one purpose (`site_purpose_mixed`). A `rated-charge@1` without an account books to the one
  account its feed-in site is bound to, else `account_unresolved` says why.
- **Gutschrift:** the holder record takes the generator's `self_billing` agreement; a feed-in
  account's bill is a Gutschrift (BT-3 `389`, the generator as seller, paid to its verified
  payout account) and needs the agreement and that account (`self_billing_missing`). Its
  `bill@1` carries `extensions["de.konto"].self_billed`.
- **Payouts:** a payout account per account, entered by the holder or a clerk and verified
  by another clerk (`four_eyes`). A reviewed run pays every account whose credit exceeds
  its debits, books one transfer each, and keeps a pain.001.001.09 file that reads back byte
  for byte; the bank's outcome is recorded per transfer, a return reopens the credit.
- **Orders:** `order@1` items name their site in the profile's `site`; a resume item names
  the suspension item it lifts (`extensions["de.konto"].lifts`), and each item is lifted
  once. `GET /v1/orders/claims` gives the engine the claims the reviewer decided on.
- **Corrections** between German parties are BT-3 `384`.
- billing 0.20, en16931 and en16931-formats 0.13 (Peppol BIS 3.1.0).
- **Breaking:** the unpublished `konto-stack` crate is folded into kontod's `profiles`
  module. `POST /v1/sites` takes `purpose` (default `supply`); the order's site moved from
  `extensions["de.konto"]` to `site`. New `Command` kinds `payout` and `payout_return`;
  `Write` gains `payout_run`, `payout_return` and `at`; `put_holder` and `store_charges`
  take the agreement and the sender's engine. New refusal kinds `account_unresolved`,
  `site_purpose_mixed`, `self_billing_missing`, `payout_account_unverified`, `four_eyes`;
  new Cedar action `payout.release`. The schema baseline changed (the bills column
  `stack` is `context`): a 0.5 database is recreated.

## 0.5.0

konto is the authority for which account a site belongs to, and lifts a suspension once
the customer has paid.

- **Sites:** an `adapter` token (or a clerk) binds a site of an engine's contract to an
  account (`POST /v1/sites`), revokes it (`DELETE /v1/sites/{id}`), and engines look their
  sites up (`GET /v1/sites`). A bound site is refused to another account until revoked.
- **Suspensions name bound sites**: the order's item carries the binding under
  `extensions["de.konto"]`. A payment or allocation that clears the contract's due claims
  lifts the suspension with a `resume` order per site, once; revoking a site lifts it.
- **Profiles at umbrella `4bf91e8`:** `bill@1` names its `kind` and the bills it corrects
  (`preceding`), with no rate on `O`; an `O` `rated-charge@1` needs no rate;
  `product-lifecycle@1.contract` is kept; every profile is read tolerantly.
- Senders may be named by a URN; `/livez` and `/readyz`; doubleentry 0.11.
- **Breaking:** `ProductId` is `SiteId`, `Decision::Approve` names `sites`;
  `product_not_eligible` and `products_required` are `site_not_eligible` and
  `sites_required`, new `site_bound`; `PrecedingInvoice.number` is an `InvoiceNumber`.
  Proposals answer `sites`, decisions take `sites`, the suspension view lists `orders`.
  The schema baseline changed: a 0.4 database is recreated. `just boundary` fails when a
  published crate names the stack.

## 0.4.0

konto is the stack's account system: it takes the engines' signed events and hands them
suspensions that name each site.

- **Charges not subject to VAT** (`O`, such as a dunning fee) are billed on their own
  „Aufstellung nicht steuerbarer Beträge“, never beside taxed charges; the seller is named
  by its register entry (`register` in `KONTO_CREDITORS`). Bill preview, review and confirm
  take `scope` and answer what is `waiting`.
- **A correction names the bill it corrects** (BG-3, and „Korrigiert Rechnung … vom …“),
  must name a delivered charge of the account with the same VAT, and goes on the next bill.
- **Events:** `POST /v1/events` takes signed CloudEvents of five profiles, each applied
  once; senders in `KONTO_SENDERS`.
- **Suspensions:** proposal on the stored terms, a decision naming the sites,
  `GET /v1/orders` for the engine, its `order@1` outcomes per site.
- **`Idempotency-Key`** on every authenticated write.
- **Cedar** decides every route (`services/kontod/policy/konto.cedar`).
- **Breaking:** `out_of_scope_on_invoice` is `out_of_scope_mixed`; `BillRequest.preceding`
  and `Seller.register` enter the digest; `assemble` takes the scope and the preceding
  invoices; `Decision::Approve` names `products`. `POST …/bills/preview` answers
  `{bill, waiting}`. The schema is one baseline: a database of 0.3 is recreated.
- `konto-stack` keeps a golden corpus of `bill@1` digests (`tests/golden/corpus.json`).

## 0.3.0

Customers sign in with the login their Stadtwerk already gives them.

- **Sign-in with the operator's OpenID Connect provider** (Keycloak, Microsoft Entra
  External ID, cidaas, …), next to passkeys: kontod is the provider's confidential client
  (authorization code with PKCE and a nonce, the sign-in bound to the browser, ID tokens
  checked on kontod's clock). The first sign-in links the login with an invitation code;
  konto keeps its issuer and subject only. `KONTO_SIGNIN_OIDC_ISSUER`, `_CLIENT_ID`,
  `_CLIENT_SECRET`, `_NAME`; `GET /v1/signin`, `POST /v1/signin/oidc`,
  `GET /v1/signin/oidc/callback`, `DELETE /v1/identities/{id}`.
- A change of payment or delivery confirmed with the provider needs a fresh login whose
  `auth_time` says so. The Kundenportal offers the login first, asks for the confirmation
  before a change form opens, and follows the provider's logout.
- **Breaking, kontod:** `POST /v1/signout` answers `200 {end_session}` instead of `204`.
  `GET /v1/me` names how the session signed in (`signin`). Migration 3 records each
  session's method and when the person authenticated: sessions of 0.2 ask for a
  confirmation before their next change.
- `konto-core`: refusal kinds `signin_cancelled` and `signin_unlinked`; the hints of
  `not_signed_in`, `signin_failed` and `reauth_required` name both ways of signing in.
- `just test-idp` runs the sign-in against Keycloak; the sandbox's demo login plays the
  provider.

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

Known limits are listed in the [security
guide](https://hupe1980.github.io/konto/docs/security/#known-limits).
