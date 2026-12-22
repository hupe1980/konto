+++
title = "Mahnwesen"
description = "Mahnung, Sperrandrohung, Sperrvorschlag und Ratenplan nach den Regeln jeder Sparte. Über jede Sperrung entscheidet bei konto ein Mensch, nicht die Software."
weight = 60

[extra]
seo_title = "Mahnwesen, Sperrvorschlag und Ratenplan"
topic = "Money"
+++

Ein Vertragskonto kann Strom, Breitband und Wasser unter drei verschiedenen Gesetzen
führen. Jedes Gesetz regelt, wann ein Kunde gemahnt, mit einer Sperrung bedroht oder
gesperrt werden darf und welche Forderungen nie zählen. konto kennt diese Gesetze nicht.
Die Engine jedes Vertrags sendet ihre Regeln als `collection-terms@1`, und konto wertet sie
exakt aus.

## Mahnregeln {#collection-terms}

| Regel | Besagt |
|---|---|
| Art der Forderung | privatrechtlich oder öffentlich-rechtlich; eine öffentlich-rechtliche Gebühr erhält eine Mahnung, dann ist Schluss |
| Mindestrückstand | die Schwelle vor einer Androhung: ein fester Betrag, ein Vielfaches des Monatsabschlags oder ein Anteil des erwarteten Jahresbetrags |
| ausgenommene Zustände | Zustände einer Forderung, die nie als Rückstand zählen, etwa „bestritten“ |
| Androhungsfrist | von der Androhung bis zur frühesten Sperrung, in Kalender-, Werk- (Mo–Sa) oder Arbeitstagen (Mo–Fr) |
| Ankündigungsfrist | von der Entscheidung bis zur Sperrung, falls das Gesetz eine verlangt |
| Sperrung | ob die Engine überhaupt sperrt |
| Ratenplan | die Ratenspannen, die das Gesetz erlaubt |
| Textbausteine | die Texte, die jedes Schreiben enthalten muss |
| Rechtsgrundlage | die Normen, die die Regeln umsetzen, so wie das Gesetz sie zitiert |
| Aufrechnung | welche Forderungen ein Guthaben des Vertrags ausgleicht: `none`, `own_contract` (Vorgabe) oder `any`; gegen eine Einspeisevergütung etwa nur, was unbestritten oder rechtskräftig ist [EEG 2023 § 27 Abs. 1 Satz 1] |

Feiertage unterscheiden sich je Land und sind eine Eingabe; konto führt keinen
Rechtskalender.

## Bewerten {#assess}

```rust
use konto_collect::assess;

let a = assess(&case, today)?;
println!("{}", a.contracts[0].summary_de);
// Strom: Rückstand 172,41 € (39,99 € ausgenommen), Schwelle 160,00 €. Nächster Schritt:
// Vorschlag zur Sperrung (Entscheidung durch eine Person), frühestens am 29.03.2027.
```

Für jeden Vertrag sagt die Bewertung, wie viel als Rückstand zählt, welche Forderungen
ausgenommen sind und warum, die Schwelle, den nächsten Schritt (Mahnung, Androhung oder
Vorschlag) und dessen frühestes Datum. Ist ein Schritt noch nicht möglich, sagt sie
warum: mit einem Code und einem deutschen Satz, der den Betrag oder das Datum nennt.

## Ein Mensch entscheidet {#a-person-decides}

Ein Sperrvorschlag entsteht nur, wenn jede Regel erfüllt ist. Ein Mensch entscheidet dann
anhand einer frischen Bewertung, und nur eine Freigabe mit Begründung erzeugt eine
`SuspendOrder`. Der Typ hat keinen öffentlichen Konstruktor und keinen Deserialisierer,
daher kann kein anderer Codepfad einen erzeugen. Der Auftrag trägt den Prüfer und den
Digest der Nachweise, nie die Begründung, denn sie kann eine Härte beschreiben. Die
Engine führt die Sperrung dann nach ihrem eigenen Recht aus und darf sie ablehnen.

## Hilfe vor der Mahnung {#help-before-dunning}

`plan` teilt einen Rückstand in Monatsraten innerhalb der Spannen von Engine und
Gläubiger auf, centgenau; frühere Raten tragen einen überzähligen Cent:

```text
3 Raten zu je 70,80 €, monatlich ab 15.04.2027, zinsfrei. Zusammen 212,40 €.
```

## Im Dienst {#in-the-service}

`POST /v1/accounts/{account}/collections/assess` nimmt die Verträge mit ihren Regeln als
`collection-terms@1`-Dokumente entgegen oder nennt einen `contract`, dessen Regeln die
Engine als [Event](@/docs/events.de.md) gesendet hat, dazu das Datum und die Feiertage; es
liest die offenen Forderungen des Kontos aus dem Hauptbuch und antwortet mit der
Bewertung. konto zählt nur fällige Forderungen und nur Forderungen aus Rechnungen, daher
gelten die Ausnahmen `not_yet_due` und `advance_payment` des Profils immer; eine Ausnahme
oder eine Währung, die konto nicht auswertet, wird abgelehnt (`unknown_terms`).

## Lieferstellen {#sites}

Eine Sperrung trifft eine Lieferstelle, nicht einen Vertrag, und konto ist maßgeblich
dafür, zu welchem Konto eine Lieferstelle gehört. Die Integration des Betreibers (ein
Token mit der Rolle `adapter`) oder ein Sachbearbeiter bindet jede Lieferstelle eines
Engine-Vertrags an ihr Konto:

```sh
curl -s -H "Authorization: Bearer $ADAPTER" -H 'Content-Type: application/json' \
  -d '{"account":"VK-1000123","engine":"mako","contract":"mako:vertrag/V-77",
       "component":"V-77/1","product":"p-77","extensions":{"energy":{"marktlokation":"51238696781"}}}' \
  localhost:8080/v1/sites
# {"site":{"id":"9f…","account":"VK-1000123",…,"active":true},"replayed":false}
```

Eine Lieferstelle (Engine und `component`) hat zu jedem Zeitpunkt eine aktive Bindung.
Dieselbe Bindung erneut ist ein Replay; jeder andere Inhalt, solange sie gebunden ist, wird
mit `409 site_bound` abgelehnt. Eine Lieferstelle zieht also zuerst mit `DELETE
/v1/sites/{id}` um, dann folgt eine neue Bindung. Aufgehobene Bindungen bleiben erhalten,
mit der Angabe, wer sie wann aufgehoben hat; die Löschung eines Kontos hebt seine Bindungen
auf. Die Engine liest `GET /v1/sites?component=V-77/1` mit ihrem Erzeuger-Token, bevor sie
einen Auftrag ausführt, und sieht nur ihre eigenen Lieferstellen.

Der `purpose` einer Bindung ist `supply` (Standard: der Gläubiger beliefert den Inhaber)
oder `feed-in` (der Inhaber beliefert den Gläubiger, siehe
[Einspeisung und Auszahlungen](@/docs/payouts.de.md)). Ein Konto führt Lieferstellen eines
Zwecks; eine Bindung mit dem anderen wird mit
`409 site_purpose_mixed` abgelehnt.

## Eine Sperrung, vom Vorschlag bis zum Ergebnis der Engine {#a-suspension-from-proposal-to-the-engine-s-outcome}

Die Engine sendet ihre Regeln (`collection-terms@1`) und ihre Produkte
(`product-lifecycle@1`) als [Events](@/docs/events.de.md). Ein Sachbearbeiter fordert dann
einen Vorschlag auf Grundlage der gespeicherten Regeln an:

```sh
curl -s "${C[@]}" -d '{"contract":"mako:vertrag/V-77","on":"2027-04-01",
  "letters":{"reminder":"2027-02-20","threat":"2027-03-01"}}' \
  localhost:8080/v1/accounts/VK-1000123/suspensions/proposal
# {"proposal":{…},"engine":"mako","sites":[{"id":"9f…","component":"V-77/1",…},…],"summary_de":"…"}
```

Die Antwort listet die Lieferstellen, die eine Sperrung umfassen darf: die mit Engine und
Vertrag des Vertrags an das Konto gebundenen, deren Produkt aktiv ist, soweit konto
seinen Zustand kennt. Ein Vertrag ohne gebundene Lieferstelle kann nicht gesperrt werden.
Wer entscheidet, nennt die Lieferstellen: `POST …/suspensions/decision` mit dem Vorschlag,
`"decision": "approve"`, der Begründung und den `sites` bewertet den Fall neu und übergibt
der Engine, wenn sich nichts geändert hat, einen `order@1` mit einem `suspend`-Eintrag je
Lieferstelle: das Produkt, die Lieferstelle als `site {component, contract}` und ihre
`extensions` wie gebunden. Prüfer ist der Aufrufer; die Begründung bleibt in konto.

Die Engine holt ihre offenen Aufträge mit ihrem Erzeuger-Token ab, `GET /v1/orders`, und
antwortet mit `order@1`-Events. konto ordnet sie über `data.client_reference` zu, hält
einen Auftrag offen, solange er `acknowledged`, `inProgress`, `held` oder `pending` ist,
und schließt ihn erst bei `completed`, `partial`, `failed`, `rejected` oder `cancelled` ab.
Ein Eintrag ist erst erledigt, wenn die Engine `completed` meldet: bei Energie, wenn die
Unterbrechung durchgeführt wurde.

## Aufhebung {#lifting}

Lässt ein gebuchter Zahlungseingang oder eine bestätigte Zuordnung keine fällige
Forderung des gesperrten Vertrags offen, hebt konto die Sperrung auf: ein `order@1` mit
einem `resume`-Eintrag je Lieferstelle, einmal. Die Engine zieht eine noch nicht
durchgeführte Sperrung zurück und stellt die Versorgung wieder her, wo sie durchgeführt
wurde. Das Aufheben der Bindung einer Lieferstelle mit offener Sperrung hebt die Sperrung
dieser Lieferstelle auf dieselbe Weise auf. `GET …/suspensions` zeigt jede Entscheidung mit
ihren Aufträgen (`suspend`, `resume`) und deren Zustand je Lieferstelle, auf Deutsch, mit
dem deutschen Text des Begründungscodes des Profils; eigene Worte einer Engine werden
nicht angezeigt.

Jeder `resume`-Eintrag nennt den `suspend`-Eintrag, den er beendet, in
`lifts {client_reference, item}`, und jeder Eintrag wird einmal aufgehoben: Ein
Zahlungseingang nach einer Aufhebung der Bindung entsperrt nur die noch gesperrten
Lieferstellen.

## Die Forderungen hinter einem Auftrag {#the-claims-behind-an-order}

Die Engine führt die Sperrung nach ihrem eigenen Recht aus und darf sie ablehnen, daher
prüft sie die Forderungen gegen ihre eigenen Unterlagen.
`GET /v1/orders/claims?client_reference=…` mit ihrem Erzeuger-Token liefert jede
Forderung, über die der Prüfer entschieden hat, im Stand der Entscheidung, und ihre
Anzahl als `total`:

```json
{
  "client_reference": "konto:suspend/2027-04-01/cce4dc2c711866c2",
  "account": "VK-1000123",
  "contract": "mako:vertrag/V-77",
  "evidence": "sha256:…",
  "decided_on": "2027-04-01",
  "trace": "traced",
  "total": 1,
  "claims": [{
    "claim": "R-2027-000001#0",
    "bill": "R-2027-000001",
    "posting": 0,
    "due": "2027-02-17",
    "open": "18.58",
    "sentence": "Rechnung R-2027-000001, fällig am 17.02.2027: offen 18,58 €.",
    "trace": "traced",
    "withheld": 0,
    "charges": [
      { "charge": "strom-2026-12-korrektur", "evidence": "sha256:…",
        "corrects": "strom-2026-12-arbeit", "kind": "difference" },
      { "charge": "strom-2027-01-arbeit", "evidence": "sha256:…" },
      { "charge": "strom-2027-01-grund", "evidence": "sha256:…" }
    ]
  }]
}
```

- **Eine Forderung ist der Anteil eines Vertrags an einer Rechnung.** Eine Rechnung bucht
  je Vertrag eine Forderung; `claim` ist kontos Schlüssel dafür, `bill` und `posting` (der
  Index der Forderung in der Buchung der Rechnung) dasselbe als Felder, sodass niemand den
  Schlüssel zerlegen muss.
- **Die eigenen Positionen der Engine.** `charges` sind die Positionen dieser Rechnung
  unter dem Vertrag, mit der `client_reference` der Engine und dem
  `rating_evidence_digest`, den sie mit jeder gesendet hat, sortiert nach Referenz. Zwei
  Lieferstellen mit demselben Betrag sind zwei Referenzen. Eine Korrektur nennt, was sie
  korrigiert (`corrects`), und ihre Art (`kind`): `difference`, `reversal` oder
  `rerating`.
- **Nur die eigenen der Engine.** konto vermerkt, welche Engine jede Position geliefert
  hat, anhand ihres Tokens oder ihrer signierten Events. Eine Position, die eine andere
  Engine auf den Vertrag geliefert hat, wird nie genannt; `withheld` zählt sie.
- **Gesagt, nicht geraten.** `trace` ist `traced`, wenn jede Position der Forderung genannt
  ist, `incomplete`, wenn einige zurückgehalten wurden, `elsewhere` bei einer [Rechnung aus
  einem anderen System](@/docs/receivables.de.md), deren Positionen ihr Aussteller nachweist,
  und `untraced`, wenn konto die Rechnung der Forderung nicht lesen kann. Das `trace` der
  Antwort selbst ist das schwächste ihrer Forderungen.
- **Festgeschrieben bei der Entscheidung.** `open` ist, was damals offen blieb, nach den
  vorher zugeordneten Abschlägen und Zahlungen; ein späterer Zahlungseingang, eine spätere
  Rechnung oder Korrektur ändert hier nichts. konto ordnet einer Forderung zu, nicht einer
  Position, daher hat keine Position einen eigenen offenen Betrag.
- **Für den Sachbearbeiter der Engine.** `sentence` sagt es auf Deutsch, aus Rechnung,
  Fälligkeit und Betrag.

Prüfer, Begründung und Kontoinhaber bleiben in konto; ein Auftrag einer anderen Engine
oder eines anderen Gläubigers antwortet mit 404, genau wie einer, der nicht existiert.
