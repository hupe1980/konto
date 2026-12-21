+++
title = "Im Browser nachrechnen"
description = "Rechnen Sie konto-Rechnungen im Browser nach: WebAssembly mit genau dem Code, der die Rechnung versiegelt hat, vier Funktionen, JSON, aus JavaScript oder Node."
weight = 95

[extra]
seo_title = "Rechnung im Browser nachrechnen mit WebAssembly"
topic = "Embed and integrate"
+++

„Rechnung nachrechnen“ bedeutet nur etwas, wenn das eigene Gerät des Kunden rechnet.
`web/konto-wasm` kompiliert die Nachrechnung von `konto-bill` zu WebAssembly, sodass der
Browser genau den Code ausführt, der die Rechnung versiegelt hat; JavaScript rechnet nie
mit Geld.

## Bauen {#build}

```sh
just wasm
# target/wasm32-unknown-unknown/wasm/konto_wasm.wasm (about 610 KB, 190 KB gzipped)
```

`just wasm` führt das Modul außerdem in Node gegen die Haushaltsrechnung und den Nachweis
einer Zeile aus, sodass CI den Browser-Build belegt, nicht nur den nativen.

## Die Schnittstelle {#the-interface}

| Export | Bedeutung |
|---|---|
| `memory` | der lineare Speicher des Moduls |
| `input(len) → ptr` | ein Puffer von `len` Bytes; schreiben Sie das JSON der Rechnung hinein |
| `recompute() → len` | rechnet die Rechnung im Puffer nach; die Länge der Antwort |
| `explain() → len` | verfolgt eine Zeile bis zu ihrem [Nachweis](@/docs/evidence.de.md): Der Puffer enthält `{"bill": …, "charge": "…", "evidence": …}`; die Länge der Antwort |
| `output() → ptr` | die Antwort: `{"matches": bool, "message": "…"}` mit dem `verdict` oder die `explanation` mit ihren Tagen und Intervallen |

Es gibt keinen generierten Glue-Code und kein JavaScript-Tooling. Das einzige `unsafe` im
Shim ist die Benennung der Exporte.

```js
const { instance } = await WebAssembly.instantiateStreaming(fetch('konto_wasm.wasm'));
const { memory, input, recompute, output } = instance.exports;

function check(bill) {
  const bytes = new TextEncoder().encode(JSON.stringify(bill));
  const at = input(bytes.length);            // may grow the memory: take views after it
  new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
  const length = recompute();
  return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, output(), length)));
}

check(sealedBill);  // { matches: true, message: "Stimmt auf den Cent.", verdict: { verdict: "matches" } }
```

Übergeben Sie die versiegelte Rechnung selbst (das Feld `bill` von
`GET /v1/bills/{number}`). Eine veränderte Rechnung nennt die erste Abweichung; eine
Eingabe, die keine Rechnung ist, ergibt
„Die Rechnung ließ sich nicht lesen; bitte die Rechnung neu laden.“ und stimmt nie.

Für `explain()` ist `evidence` die Antwort von kontod auf
`GET /v1/bills/{number}/evidence/{charge}`. Die Position und der Digest, den ihr Dokument
haben muss, werden der versiegelten Rechnung entnommen, sodass ein veränderter Wert nie
stimmt.

Nehmen Sie jede Sicht auf `memory.buffer` erst nach dem Aufruf von `input()`: Wächst der
Speicher, werden frühere Sichten abgekoppelt.

## Was eine Übereinstimmung bedeutet {#what-a-match-means}

Eine Übereinstimmung sagt, dass Zeilen, Umsatzsteuergruppen, Summen und Digest der
Rechnung zu ihren Eingaben passen. Sie sagt nicht, wer die Rechnung ausgestellt hat; das
folgt daraus, woher die Rechnung kam. Siehe
[Eine Rechnung, die sich selbst beweist](@/docs/bill.de.md#the-digest).
