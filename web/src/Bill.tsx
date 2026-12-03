// The bill: amount and due date first, „Rechnung nachrechnen“ in the browser, PDF and
// e-invoice, then the sections and totals.
import { useState } from "react";
import { messageOf, request } from "./api.ts";
import { abs, formatDate, lastDay, negate, prose } from "./format.ts";
import { recompute, type Verdict } from "./recompute.ts";
import { type BillAnswer, billNumber, formatNumber, outOfScope } from "./types.ts";
import { Button, Card, Figure, Label, Money } from "./ui.tsx";

/** Where the bill's documents and the recompute module come from. */
export type Sources = { pdf: string; xml: string; wasm: string };

/** `/v1/bills/R-1?creditor=x` → `/v1/bills/R-1/pdf?creditor=x`. */
export function documentUrl(src: string, kind: "pdf" | "xrechnung"): string {
  const [path, query] = src.split("?");
  return `${path}/${kind}${query ? `?${query}` : ""}`;
}

type Check = { state: "idle" } | { state: "busy" } | { state: "done"; verdict: Verdict | null };

export function BillView({ answer, sources }: { answer: BillAnswer; sources: Sources }) {
  const { bill } = answer;
  const r = bill.request;
  const c = bill.computed;
  const number = billNumber(bill);
  const statement = outOfScope(bill);
  const title = statement ? "Aufstellung nicht steuerbarer Beträge" : "Rechnung";
  const owed = Number(c.payable) > 0;
  const [check, setCheck] = useState<Check>({ state: "idle" });
  const [failed, setFailed] = useState<string | null>(null);

  async function nachrechnen() {
    setCheck({ state: "busy" });
    setCheck({ state: "done", verdict: await recompute(sources.wasm, bill) });
  }

  async function download(kind: "pdf" | "xml") {
    setFailed(null);
    try {
      const response = await request(sources[kind]);
      if (!response.ok) throw new Error(String(response.status));
      const given = /filename="([^"]+)"/.exec(
        response.headers.get("Content-Disposition") ?? "",
      )?.[1];
      const file = URL.createObjectURL(await response.blob());
      const link = document.createElement("a");
      link.href = file;
      link.download = given ?? `${number}.${kind}`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(file), 10_000);
    } catch (error) {
      setFailed(`Download nicht möglich (${messageOf(error)}).`);
    }
  }

  const totals: [string, string][] = statement
    ? [
        ["Gesamtbetrag", c.gross_total],
        ["Bereits gezahlt", negate(c.prepaid)],
      ]
    : [
        ["Nettobetrag", c.net_total],
        ["Umsatzsteuer", c.vat_total],
        ["Rechnungsbetrag", c.gross_total],
        ["Bereits gezahlt (Abschläge)", negate(c.prepaid)],
      ];

  return (
    <article className="grid gap-5" aria-labelledby="bill-title">
      <header>
        <h2 id="bill-title" className="text-title1 font-semibold">
          {title} {number}
        </h2>
        <p className="text-text-2">
          {statement ? "Datum" : "Rechnungsdatum"} {formatDate(r.issue_date)} · Zeitraum{" "}
          {formatDate(r.period.start)} bis {lastDay(r.period.end)} · {r.seller.name}
        </p>
        {statement && (
          <p className="text-text-2">
            Nicht umsatzsteuerbar: Es wird keine Umsatzsteuer berechnet.
          </p>
        )}
        {r.preceding?.map((p) => (
          <p key={formatNumber(p.number)} className="text-text-2">
            Korrigiert Rechnung {formatNumber(p.number)} vom {formatDate(p.issue_date)}.
          </p>
        ))}
      </header>
      <Card owed={owed}>
        <Label>
          {owed ? "Zu zahlen" : Number(c.payable) < 0 ? "Ihr Guthaben" : "Ausgeglichen"}
        </Label>
        {Number(c.payable) !== 0 && (
          <Figure>
            <Money value={c.payable} unsigned />
          </Figure>
        )}
        <p>{owed ? `fällig am ${formatDate(r.due_date)}` : "Sie müssen nichts zahlen."}</p>
      </Card>
      <div className="flex flex-wrap items-center gap-4">
        <Button onClick={nachrechnen} disabled={check.state === "busy"}>
          Rechnung nachrechnen
        </Button>
        <Button variant="link" onClick={() => download("pdf")}>
          PDF
        </Button>
        <Button variant="link" onClick={() => download("xml")}>
          E-Rechnung (XML)
        </Button>
      </div>
      <p role="status" aria-live="polite" className="min-h-6">
        {check.state === "busy" && "Wird nachgerechnet …"}
        {check.state === "done" && check.verdict === null && (
          <>
            Nachrechnen im Browser ist hier nicht verfügbar. konto hat nachgerechnet:{" "}
            {answer.message}
          </>
        )}
        {check.state === "done" && check.verdict && (
          <span className={check.verdict.matches ? "text-done" : "text-critical"}>
            <strong>{check.verdict.matches ? "✓ " : "✗ "}</strong>
            {prose(check.verdict.message)}
            <span className="text-text-2"> Nachgerechnet in Ihrem Browser.</span>
          </span>
        )}
      </p>
      {failed && (
        <p role="alert" className="text-critical">
          {failed}
        </p>
      )}
      {c.sections.map((total) => {
        const section = r.sections.find((s) => s.key === total.key);
        const title = section?.title ?? total.key;
        return (
          <section key={total.key} className="grid gap-2">
            <h3 className="text-title2 font-semibold">{title}</h3>
            {section?.blocks.map((b) => (
              <p key={b.id} className="text-sm text-text-2">
                {b.text}
              </p>
            ))}
            <table className="w-full border-collapse text-left">
              <caption className="sr-only">Positionen {title}</caption>
              <thead className="text-sm text-text-2">
                <tr className="border-b border-separator">
                  <th scope="col" className="py-2 pr-3 font-semibold">
                    Position
                  </th>
                  <th scope="col" className="py-2 pr-3 font-semibold">
                    Zeitraum
                  </th>
                  <th scope="col" className="py-2 text-right font-semibold">
                    Netto
                  </th>
                </tr>
              </thead>
              <tbody>
                {total.lines.map((line) => {
                  const charge = r.charges.find((ch) => ch.id === line.charge);
                  return (
                    <tr key={line.charge} className="border-b border-separator align-top">
                      <th scope="row" className="py-2 pr-3 font-normal">
                        {charge?.description ?? line.charge}
                        {line.correction && (
                          <span className="ml-2 rounded-full bg-info-fill px-2 text-sm text-info">
                            Korrektur
                          </span>
                        )}
                      </th>
                      <td className="py-2 pr-3 whitespace-nowrap">
                        {charge &&
                          `${formatDate(charge.period.start)} – ${lastDay(charge.period.end)}`}
                      </td>
                      <td className="py-2 text-right">
                        <Money value={line.net} />
                      </td>
                    </tr>
                  );
                })}
              </tbody>
              <tfoot>
                <tr>
                  <th scope="row" colSpan={2} className="py-2 pr-3 text-left font-semibold">
                    Summe {title} (netto)
                  </th>
                  <td className="py-2 text-right font-semibold">
                    <Money value={total.net} />
                  </td>
                </tr>
              </tfoot>
            </table>
          </section>
        );
      })}
      <section className="grid gap-2">
        <h3 className="text-title2 font-semibold">Summen</h3>
        <table className="w-full border-collapse text-left">
          <caption className="sr-only">Summen</caption>
          <tbody>
            {totals.map(([label, value]) => (
              <tr key={label} className="border-b border-separator">
                <th scope="row" className="py-2 pr-3 font-normal">
                  {label}
                </th>
                <td className="py-2 text-right">
                  <Money value={value} />
                </td>
              </tr>
            ))}
          </tbody>
          <tfoot>
            <tr className="border-t-2 border-text text-figure">
              <th scope="row" className="py-2 pr-3 text-left">
                {owed ? "Zu zahlen" : "Ihr Guthaben"}
              </th>
              <td className="py-2 text-right">
                <Money value={abs(c.payable)} />
              </td>
            </tr>
          </tfoot>
        </table>
      </section>
      {answer.digest && (
        <p className="text-sm break-all text-text-2">
          Prüfsumme <code className="font-mono">{answer.digest}</code>
        </p>
      )}
    </article>
  );
}
