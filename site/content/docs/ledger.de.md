+++
title = "Das Nebenbuch"
description = "Offene Posten je Rechnung und Vertrag, Zahlungen verrechnet in der gesetzlichen Reihenfolge des § 366 BGB, Prüfen, Bestätigen und Kontoauszug mit Saldo."
weight = 50

[extra]
seo_title = "Nebenbuch: offene Posten, Verrechnung § 366 BGB"
topic = "Money"
+++

`konto-ledger` führt die Bücher eines Gläubigers auf dem nur anfügbaren, per Hash verketteten
Journal des Crates `doubleentry`. Es bindet jede Forderung an die versiegelte Rechnung, aus der
sie stammt, und übergibt offene Forderungen an das Mahnwesen.

## Offene Posten {#open-items}

Eine versiegelte Rechnung wird einmal gebucht. Sie wird zu einem offenen Posten je Vertrag auf
der Rechnung: die Endpreise des Vertrags, seine Nettobeträge und deren Anteil an jeder
Umsatzsteuergruppe, nach dem größten Rest aufgeteilt, sodass die Posten genau den
Bruttobetrag der Rechnung ergeben. Jeder Posten kennt die Anteile seiner Positionen, sodass
was eine Zahlung, eine Verrechnung oder eine Auszahlung ausgleicht, je Position benannt ist.
Die vorausbezahlten Abschläge der Rechnung werden in derselben Buchung mit ihr verrechnet.

Jede Buchungszeile trägt die Dimensionen `bill`, `contract` und `due`; der Journaleintrag trägt
die Rechnungsnummer und ihren Digest. Jede Forderung führt daher auf eine Rechnung zurück, die
[sich selbst belegt](@/docs/bill.de.md), oder mit Nummer und Digest auf eine
[Rechnung aus einem anderen System](@/docs/receivables.de.md).

## Konten {#accounts}

Jedes Vertragskonto hat seine Forderungen, `Assets:Receivables:{account}`. Eine Rechnung schreibt
`Income:{section}` und `Liabilities:VAT:{category}-{rate}` im Haben; eine Gutschrift, der Einkauf
des Gläubigers bei einem Erzeuger, belastet `Expenses:{section}` und die Vorsteuer
`Assets:VAT:Input:{category}-{rate}` [UStG § 15 Abs. 1 Satz 1 Nr. 1]. Eingegangenes und
ausgezahltes Geld läuft über `Assets:Bank`. Wie diese Konten im Hauptbuch des Betreibers landen,
beschreibt [An das Hauptbuch](@/docs/general-ledger.de.md).

## Zahlungen und Verrechnung {#payments-and-allocation}

Ein Zahlungseingang wird von der Bank auf die Forderungen des Kontos gebucht, mit seiner
Zahlungs-ID als Schlüssel, sodass eine wiederholte Zahlung nichts doppelt bucht. Die Verrechnung
mit offenen Posten folgt der gesetzlichen Reihenfolge [BGB § 366 Abs. 1, 2]:

1. was der Kunde bestimmt hat (eine Rechnung oder einen Vertrag);
2. sonst fällige Posten vor noch nicht fälligen;
3. unter diesen die ältesten zuerst;
4. am selben Tag fällige Posten anteilig.

Die anteilige Regel erfüllt auch die Telekommunikationsregel, dass eine Teilzahlung auf die
Leistungen einer Rechnung aufgeteilt wird [TKG § 62 Abs. 3]. Was übrig bleibt, ist ein offenes
Guthaben.

Die Verrechnung wird geprüft, dann bestätigt. Die Prüfung ist an die offenen Beträge gebunden,
die sie gelesen hat; hat eine Buchung sie zwischenzeitlich geändert, ist die Bestätigung veraltet.

Eine [zurückgebuchte Zahlung](@/docs/bank.de.md#payments-taken-back) (`Books::return_payment`)
macht in einer Buchung rückgängig, was sie beglichen hat: Jeder Posten ist wieder offen, mit
seinem Vertrag und Fälligkeitstag, und der Kontoauszug nennt den Grund.

```rust
use konto_ledger::{Books, Purpose};

let mut books = Books::new(&creditor, 2026..=2028)?;
books.receive(&abschlag)?;
books.post_bill(&sealed)?;
let (review, plan) = books.review_allocation(&key, id, "clerk:anna", &account, &payment, &Purpose::None, today)?;
println!("{}", plan.summary_de());
// 27,71 € auf 3 offene Posten verteilt, 2,29 € bleiben als Guthaben.
books.confirm_allocation(&key, &review, "clerk:anna", &account, &payment, &Purpose::None, today, false)?;
```

## Der Kontoauszug {#the-kontoauszug}

`statement` liefert eine Zeile je Journaleintrag mit Datum, Art (`bill`, `payment`, `payout`,
`booking`), Referenz (die Rechnungsnummer oder Zahlungs-ID), deutschem Text, vorzeichenbehaftetem
Betrag und laufendem Saldo, und schließt mit „Offen …“, „Guthaben …“ oder „Ausgeglichen“:

```text
02.01.2027  Zahlung: Abschlag Januar Strom  −80,00 €  −80,00 €
15.01.2027  Zahlung: Abschlag Januar Glasfaser und Wasser  −80,00 €  −160,00 €
03.02.2027  Rechnung R-2027-000042  +187,71 €  27,71 €
Offen 27,71 €
```

Der Verlauf der Kontoansicht ist dieser Kontoauszug, das Neueste zuerst, jede Rechnung verlinkt.

## Auszahlungen {#payouts}

`review_payouts` und `confirm_payouts` zahlen das offene Guthaben eines Kontos, abzüglich seiner
offenen Belastungen, in einem geprüften Lauf aus: Die Belastungen werden mit den Guthaben
verrechnet, die ältesten zuerst, und ein Eintrag `payout/<id>` (Forderung an Bank) gleicht den
Rest aus, sodass kein Guthaben doppelt ausgezahlt wird. `return_payout` bucht eine
zurückgekommene Überweisung als offenes Guthaben zurück. Siehe
[Einspeisung und Auszahlungen](@/docs/payouts.de.md).

## Lastschriften und Übernahmen {#direct-debits-and-imports}

`review_collections` und `confirm_collections` ziehen je Konto die angekündigten Posten ein,
die bis zum Einzugstag fällig sind, abzüglich der offenen Guthaben, in einem geprüften Lauf:
Die Guthaben werden zuerst verrechnet, und eine Buchung `debit/<id>` zum Einzugstag (Bank an
Forderung) gleicht den Rest aus. `return_debit` öffnet jeden Posten wieder, den eine
Lastschrift ausgeglichen hat, jeweils mit dem Grund der Bank, und bucht die Gebühr der Bank
als eigenen Posten; `claims` tragen den Grund ins Mahnwesen. `prove` prüft die Konten eines
anderen Nebenbuchs auf den Cent, und `open_account` bucht eines als Eröffnungsbuchungen gegen
`Equity:Opening`. Siehe [Die Bank](@/docs/bank.de.md).

## An das Mahnwesen {#to-collections}

`claims` macht aus den offenen Belastungsposten die Forderungen, die `konto-collect` bewertet,
mit den Beanstandungen, die der Aufrufer übergibt. Siehe
[Mahnwesen](@/docs/collections.de.md).

## Im Dienst {#in-the-service}

kontod speichert jede Buchung mit ihrem Journal-Head und spielt die Kommandos bei der ersten
Nutzung erneut ab (Replay); siehe [kontod betreiben](@/docs/kontod.de.md#persistence).
