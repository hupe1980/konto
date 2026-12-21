+++
title = "Demo und Image"
description = "Spielen Sie zwei Monate einer Energiegemeinschaft mit einem Befehl auf PostgreSQL durch, verstellen Sie kontods Uhr und betreiben Sie das kontod-Image selbst."
weight = 15

[extra]
seo_title = "Abrechnungs-Demo mit Docker und PostgreSQL"
topic = "Start here"
+++

Die Demo ist eine Energiegemeinschaft: eine Solaranlage, eine Familie, eine Bäckerei und ein
Mieter, die ihren Strom viertelstundengenau teilen. Ein zweites Unternehmen, der
Reststromlieferant, rechnet ab, was die Gemeinschaft nicht gedeckt hat. Der Oktober wird
abgerechnet; dann zeigt sich, dass ein Zähler drei Viertelstunden zu hoch gelesen hat, und der
Oktoberpreis des Lieferanten wird nachträglich erhöht. Die Novemberrechnungen korrigieren beides:
die Gemeinschaft um die Differenz, der Lieferant, indem er seine Oktoberposition storniert und neu
bewertet. Jede Position lässt sich bis zu ihren [Viertelstunden](@/docs/evidence.de.md)
zurückverfolgen.

## Starten {#run-it}

Sie brauchen Docker und [`just`](https://just.systems); `just doctor` sagt, was fehlt.

```sh
just demo        # builds the image, starts PostgreSQL and kontod, seals both months
just demo-down   # removes it with its data
```

Die Demo gibt die Links aus:

```text
Energiegemeinschaft Lindenhof, Oktober und November 2026:
  Mitglied:             http://localhost:8080/portal/#token=token-of-portal&account=VK-4000101
  Anlage (Gutschrift):  http://localhost:8080/portal/#token=token-of-portal&account=VK-4000100
  Reststrom (Musterwerke Nord, Oktober neu berechnet):
                        http://localhost:8080/portal/#token=token-of-portal-nord&account=VN-7000101
```

Öffnen Sie die Rechnung des Mitglieds, drücken Sie **Rechnung nachrechnen**, dann **Herleitung**
unter „Korrektur Oktober“. Auf der Novemberrechnung des Lieferanten steht der Oktober zweimal:
„Storno“ und „Neu berechnet“, mit dem Preis vorher und jetzt. `KONTO_DEMO_PORT=8090 just demo`
nimmt einen anderen Port.

Die Demo lauscht nur auf diesem Rechner. Ihre Tokens stehen in `deploy/demo/compose.yaml`:
`token-of-anna` und `token-of-dora` sind Sachbearbeiter, `token-of-mako` liefert Positionen,
`token-of-portal` liest; die des Lieferanten sind `token-of-nora`, `token-of-mako-nord` und
`token-of-portal-nord`.

## Die Uhr {#the-clock}

Die Demo läuft im Entwicklungsmodus auf einer simulierten Uhr, so dauert ein Monat eine Sekunde:

```sh
curl localhost:8080/api/v1/dev/clock
# {"now":"2026-12-04T08:00:07Z","simulated":true}
curl -X POST -H 'Content-Type: application/json' -d '{"days":14}' localhost:8080/api/v1/dev/clock/advance
curl -X PUT -H 'Content-Type: application/json' -d '{"now":"2027-01-05T08:00:00Z"}' localhost:8080/api/v1/dev/clock
```

| Variable | Bedeutung |
|---|---|
| `KONTO_ENVIRONMENT` | `production` (Standard) oder `development`, das die drei Routen oben hinzufügt |
| `KONTO_CLOCK` | `system` (Standard) oder, nur in der Entwicklung, `simulated:2026-11-05T08:00:00Z`: der Zeitpunkt, an dem sie startet; sie läuft von dort weiter und startet mit dem Prozess wieder dort |

Nur der Geschäftstag bewegt sich: Einladungen, Sessions, Einwilligungen, Mandate und die Zeit in
einem Event. Was andere Systeme beurteilen, bleibt auf echter Zeit: Webhook-Signaturen, die
Zustellung von Events und ihre Wiederholungen, wie lange Events aufbewahrt werden, und die Tokens
eines Login-Providers. Ein kontod im Dezember akzeptiert also weiterhin die jetzt signierte
Nachricht einer Engine.

Die Routen verlangen keine Zugangsdaten. Wer ein kontod im Entwicklungsmodus erreicht, kann seine
Uhr verstellen; machen Sie es daher nie erreichbar. Eine Seite einer anderen Website in Ihrem
Browser wird abgelehnt. In Produktion gibt es die Routen nicht, und `KONTO_CLOCK` verhindert den
Start.

## Das Image {#the-image}

`docker build -t kontod .` baut ein Image mit kontod und dem
[Kundenportal](@/docs/portal.de.md), das es unter `/portal/` ausliefert. Jedes Release
veröffentlicht es für amd64 und arm64:

```sh
docker run --read-only --cap-drop ALL -p 8080:8080 \
  -e KONTO_DATABASE_URL_FILE=/run/secrets/database-url \
  -e KONTO_REVIEW_KEY_FILE=/run/secrets/review-key \
  -e KONTO_TOKENS_FILE=/run/secrets/tokens \
  -e KONTO_CREDITORS_FILE=/run/secrets/creditors \
  -v "$PWD/secrets:/run/secrets:ro" ghcr.io/hupe1980/konto-kontod:v0.17.0
```

- Es läuft als `nonroot`, schreibt nichts in sein Dateisystem und enthält keine Shell.
- Sein Health Check ist `kontod healthcheck`, der `/readyz` auf dem Betriebs-Listener im
  Container abfragt. Setzen Sie `KONTO_OPS_BIND=0.0.0.0:9090`, damit Ihre Probes und Metriken
  diesen Listener in einem privaten Netz erreichen.
- Basis-Images sind per Digest gepinnt. Ein Release trägt seine SBOM und Provenance:
  `gh attestation verify oci://ghcr.io/hupe1980/konto-kontod:v0.17.0 --owner hupe1980`.

[kontod betreiben](@/docs/kontod.de.md) nennt jede Variable.
