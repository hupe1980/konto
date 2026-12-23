# ebicsd

konto's bank channel. It takes the files of confirmed direct debit (pain.008) and payout
(pain.001) runs from kontod to the bank over EBICS 3.0, and brings camt.053, camt.054 and
pain.002 back. A run is claimed before its first byte goes out, so none is ever sent twice; a
bank file is acknowledged only once kontod answered it. It holds the bank keys, which kontod
never sees. Built on [ebics-kit](https://crates.io/crates/ebics-kit).

```sh
export EBICS_KEYRING=/keys/bank.ebics EBICS_PASSPHRASE_FILE=/run/secrets/ebics
export EBICSD_KONTO_URL=http://127.0.0.1:8080 EBICSD_TOKEN_FILE=/run/secrets/ebicsd
ebicsd check    # the keyring, the bank's permissions, kontod
ebicsd          # a pass every 5 minutes until SIGTERM; `ebicsd once` runs one
```

Setup, the outbox and every variable: [The bank channel](https://hupe1980.github.io/konto/docs/ebicsd/).
