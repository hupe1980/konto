+++
title = "Demo and image"
description = "Run an energy community's two months on PostgreSQL with one command, move kontod's clock, and run the kontod container image yourself."
weight = 15

[extra]
seo_title = "Utility billing demo with Docker and PostgreSQL"
topic = "Start here"
+++

The demo is an energy community: a solar plant, a family, a bakery and a tenant who share
its power by the quarter hour. A second company, the residual supplier, bills what the
community did not cover. October is billed; then a meter turns out to have read three
quarter hours too high, and the supplier's October price is raised afterwards. November's
bills correct both: the community by the difference, the supplier by reversing its October
line and rating it anew. Every line can be followed to its
[quarter hours](@/docs/evidence.md).

## Run it

You need Docker and [`just`](https://just.systems); `just doctor` says what is missing.

```sh
just demo        # builds the image, starts PostgreSQL and kontod, seals both months
just demo-down   # removes it with its data
```

It prints the links:

```text
Energiegemeinschaft Lindenhof, Oktober und November 2026:
  Mitglied:             http://localhost:8080/portal/#token=token-of-portal&account=VK-4000101
  Anlage (Gutschrift):  http://localhost:8080/portal/#token=token-of-portal&account=VK-4000100
  Reststrom (Musterwerke Nord, Oktober neu berechnet):
                        http://localhost:8080/portal/#token=token-of-portal-nord&account=VN-7000101
```

Open the member's bill, press **Rechnung nachrechnen**, then **Herleitung** under
„Korrektur Oktober“. On the supplier's November bill October stands twice: „Storno“ and
„Neu berechnet“, with the price before and now. `KONTO_DEMO_PORT=8090 just demo` takes
another port.

The demo listens on this machine only. Its tokens are in `deploy/demo/compose.yaml`:
`token-of-anna` and `token-of-dora` are clerks, `token-of-mako` delivers charges,
`token-of-portal` reads; the supplier's are `token-of-nora`, `token-of-mako-nord` and
`token-of-portal-nord`.

## The clock

The demo runs in development mode on a simulated clock, so a month takes a second:

```sh
curl localhost:8080/api/v1/dev/clock
# {"now":"2026-12-04T08:00:07Z","simulated":true}
curl -X POST -H 'Content-Type: application/json' -d '{"days":14}' localhost:8080/api/v1/dev/clock/advance
curl -X PUT -H 'Content-Type: application/json' -d '{"now":"2027-01-05T08:00:00Z"}' localhost:8080/api/v1/dev/clock
```

| Variable | Meaning |
|---|---|
| `KONTO_ENVIRONMENT` | `production` (default) or `development`, which adds the three routes above |
| `KONTO_CLOCK` | `system` (default) or, in development only, `simulated:2026-11-05T08:00:00Z`: the instant it starts at; it runs on from there and starts there again with the process |

Only the business day moves: invitations, sessions, consents, mandates and the time in an
event. What other machines judge stays on real time: webhook signatures, the delivery of
events and its retries, how long events are kept, and a login provider's tokens. So a
kontod in December still accepts an engine's message signed now.

The routes ask for no credential. Anyone who reaches a development kontod can move its
clock, so never expose one; a page of another site in your browser is refused. In
production they do not exist, and `KONTO_CLOCK` stops the start.

## The image

`docker build -t kontod .` builds one image with kontod and the
[Kundenportal](@/docs/portal.md) it serves at `/portal/`. Each release publishes it for
amd64 and arm64:

```sh
docker run --read-only --cap-drop ALL -p 8080:8080 \
  -e KONTO_DATABASE_URL_FILE=/run/secrets/database-url \
  -e KONTO_REVIEW_KEY_FILE=/run/secrets/review-key \
  -e KONTO_TOKENS_FILE=/run/secrets/tokens \
  -e KONTO_CREDITORS_FILE=/run/secrets/creditors \
  -v "$PWD/secrets:/run/secrets:ro" ghcr.io/hupe1980/konto-kontod:v0.18.0
```

- It runs as `nonroot`, writes nothing to its file system and holds no shell.
- Its health check is `kontod healthcheck`, which asks `/readyz` on the operations listener
  inside the container. Set `KONTO_OPS_BIND=0.0.0.0:9090` to let your probes and metrics
  reach that listener, on a private network.
- Base images are pinned by digest. A release carries its SBOM and provenance:
  `gh attestation verify oci://ghcr.io/hupe1980/konto-kontod:v0.18.0 --owner hupe1980`.

[Run kontod](@/docs/kontod.md) lists every variable.
