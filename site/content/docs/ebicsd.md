+++
title = "The bank channel (ebicsd)"
description = "ebicsd sends konto's confirmed SEPA direct debit and payout runs to the bank over EBICS 3.0 and brings camt.053, camt.054 and pain.002 back. Never twice."
weight = 63

[extra]
seo_title = "EBICS 3.0 for SEPA: upload pain.008 and pain.001, download camt.053"
topic = "Money"
+++

ebicsd is konto's bank channel. Every few minutes it takes the files of confirmed
[direct debit](@/docs/bank.md#direct-debit-runs) and [payout](@/docs/payouts.md) runs from
kontod to the bank over EBICS 3.0 (H005). It also brings the bank's statements (camt.053),
notifications (camt.054) and status reports (pain.002) back to kontod. ebicsd holds the bank
keys, so kontod never sees them. It is built on [ebics-kit](https://github.com/hupe1980/ebics-kit)
and is experimental: try it with your bank's test host first.

## Set it up

1. **Onboard once** with ebics-kit's `ebics` command. It writes the keyring and the
   initialisation letter you sign and send to the bank:

   ```sh
   export EBICS_KEYRING=/keys/bank.ebics
   ebics setup --url https://ebics.bank.example/ebicsweb --host BANKHOST --partner P1 --user U1
   ebics accept        # once the bank has activated you: checks and accepts the bank's keys
   ```

2. **Give ebicsd a token of role `bank`** in kontod's `KONTO_TOKENS`. The token can take runs
   to the bank and deliver the bank's files, and nothing else:

   ```json
   { "sha256": "…", "creditor": "stadtwerke-musterstadt", "actor": "bank:ebicsd", "role": "bank" }
   ```

3. **Check, then start it:**

   ```console
   $ ebicsd check
   ✓ keyring /keys/bank.ebics: BANKHOST at https://ebics.bank.example/ebicsweb, partner P1, user U1
   ✓ bank: upload SDD/-/COR/pain.008
   ✓ bank: upload SCT/-/-/pain.001
   ✓ bank: download camt.053 (EOP/DE/-/ZIP/camt.053)
   ✓ bank: download camt.054 (STM/DE/-/ZIP/camt.054)
   ✓ bank: download pain.002-sdd (REP/DE/SDD/ZIP/pain.002)
   ✓ bank: download pain.002-sct (REP/DE/SCT/ZIP/pain.002)
   ✓ kontod: the outbox answers (0 open)
   $ ebicsd                     # a pass every 5 minutes until SIGTERM
   ```

| Variable | Meaning |
|---|---|
| `EBICS_KEYRING` | the keyring `ebics setup` wrote |
| `EBICS_PASSPHRASE`, `EBICS_PASSPHRASE_FILE` | its passphrase, or a file holding it |
| `EBICSD_KONTO_URL` | kontod, such as `http://127.0.0.1:8080` |
| `EBICSD_TOKEN`, `EBICSD_TOKEN_FILE` | the `bank` token, or a file holding it |
| `EBICSD_DOWNLOADS` | order types to fetch, by ebics-kit's names; default `camt.053,camt.054,pain.002-sdd,pain.002-sct` |
| `EBICSD_INTERVAL` | pause between passes: `300`, `30s`, `5m`, `1h`; default `5m` |
| `EBICSD_QUARANTINE` | where files kontod refused are kept; default `./quarantine` |
| `RUST_LOG`, `LOG_FORMAT` | as for kontod: a log filter, `text` or `json` |

The image is a target of konto's Dockerfile: `docker build --target ebicsd -t ebicsd .`.
`ebicsd once` runs one pass and exits 1 if anything went wrong, for cron or a test.

## Payment files go out

A run confirmed while a `bank` token exists for its creditor waits in the **outbox**
(`GET /v1/bank/outbox`). ebicsd takes each run in four steps:

1. It fetches the file and checks it against the outbox's SHA-256.
2. It claims the run, which moves it from `open` to `sending`.
3. It uploads the file: pain.008 as a SEPA core direct debit (`SDD`/`COR`), pain.001 as a SEPA
   credit transfer (`SCT`).
4. It reports what the bank said.

| State | Means | Next |
|---|---|---|
| `open` | waiting for the next pass | ebicsd claims it |
| `sending` | claimed, the bank's answer not yet reported | the report; if ebicsd stopped, its next start makes it `uncertain` |
| `sent` | the bank holds it, under `order_id` | nothing: final |
| `uncertain` | the bank may hold it: the answer was lost | the bank's customer protocol settles it; if it does not list the run, a clerk |
| `refused` | the bank refused it, with `reason` | a clerk puts it back once the cause is fixed |

**Nothing is sent twice.** A run is claimed before its first byte goes out, and claimed
only once. A connection that fails before the bank received anything puts the run back
`open`. Any other doubt makes it `uncertain`. Each pass then reads the bank's customer
protocol (HAC) for the last 14 days and finds the run by its file's SHA-256: an order the
bank holds makes it `sent`, one the bank rejected or cancelled `refused`. ebicsd never sends
an `uncertain` run again. If the protocol does not list it, the [Desk](@/docs/desk.md) shows
it: check with `ebics orders <file>` or online banking, then choose „Die Bank hat den
Auftrag“ or „Nicht bei der Bank: erneut senden“.

`GET /v1/debit-runs/{run}` and `GET /v1/payout-runs/{run}` show the run's `transmission`,
such as „am 02.03.2027 an die Bank übermittelt, Auftrag N0A1“.

**Runs from before the bank channel stay with you.** A run confirmed while no `bank` token
existed never enters the outbox by itself, because it may already have gone out by hand.
`POST /v1/bank/outbox/{run}/requeue` puts it in the outbox, and
`POST /v1/bank/outbox/{run}/sent` with a `reason` records that it went by hand.

## Bank files come in

Each pass fetches what the bank has not delivered yet, for every order type in
`EBICSD_DOWNLOADS`. Every file, each one inside a ZIP included, goes to `POST /v1/bank/files`
and books as the [bank guide](@/docs/bank.md#bank-files) describes. ebicsd confirms receipt
to the bank only after kontod answered every file:

- **kontod unreachable:** not acknowledged. The bank delivers the files again next time, and
  kontod books nothing twice.
- **A file kontod refuses** (another account's statement, an unbalanced one) is kept in the
  quarantine as `<time>-<order type>-<n>.xml`, with kontod's answer beside it as `.json`.
  The directory is mode 0700 and the files 0600. The download is then acknowledged, so one
  bad file does not hold back the rest.
- **A ZIP** that is damaged, holds more than 1,000 files or unpacks to more than 256 MiB is
  kept whole in the quarantine. Every entry is checked before the first goes to kontod.

## Run it safely

- **One ebicsd per bank subscriber,** under its own user, apart from kontod. Its keyring
  signs payment orders.
- **SIGTERM** stops it after the step in flight. If it is killed during an upload, the run is
  `uncertain` at the next start, never sent again by itself.
- **Change keys** yearly with `ebics change-keys` while ebicsd is stopped.
- **The logs** name each run, order id and refused file, and never print the passphrase or
  the token.
