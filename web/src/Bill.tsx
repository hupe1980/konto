// The bill: amount and due date first, „Rechnung nachrechnen“ in the browser, PDF and
// e-invoice, then the sections, each measured line down to its intervals, and the totals.
import { Fragment, useCallback, useId, useRef, useState } from "react";
import { messageOf, request, send } from "./api.ts";
import { Evidence, type Explained } from "./Evidence.tsx";
import { abs, formatDate, formatMoney, lastDay, negate, prose } from "./format.ts";
import { explain, recompute, type Verdict } from "./recompute.ts";
import {
  type Bill,
  type BillAnswer,
  billNumber,
  formatNumber,
  type LineLabel,
  outOfScope,
} from "./types.ts";
import { Badge, Button, Card, Failure, Figure, Label, Money, Note } from "./ui.tsx";
import { words } from "./words.ts";

/** Where the bill's documents and the recompute module come from. */
export type Sources = {
  pdf: string;
  xml: string;
  wasm: string;
  evidence: (charge: string) => string;
};

/** `/v1/bills/R-1?creditor=x` → `/v1/bills/R-1/pdf?creditor=x`. */
export function documentUrl(src: string, kind: string): string {
  const [path, query] = src.split("?");
  return `${path}/${kind}${query ? `?${query}` : ""}`;
}

type Check =
  | { state: "idle" }
  | { state: "busy" }
  | { state: "done"; verdict: Verdict | null }
  | { state: "failed"; why: string };

/** What was deducted: „Abschlag Januar, gezahlt am 15.01.2027, darin 12,77 € Umsatzsteuer“. */
function instalment(p: NonNullable<Bill["request"]["payments"]>[number]): string {
  const tax = p.tax ? `, darin ${formatMoney(p.tax)} Umsatzsteuer` : "";
  return `${p.description}, gezahlt am ${formatDate(p.date)}${tax}`;
}

export function BillView({ answer, sources }: { answer: BillAnswer; sources: Sources }) {
  const { bill } = answer;
  const r = bill.request;
  const c = bill.computed;
  const number = billNumber(bill);
  const statement = outOfScope(bill);
  const credited = r.self_billing !== undefined;
  // A Gutschrift is booked as what the company owes; its reader sees what they receive.
  const read = (amount: string) => (credited ? negate(amount) : amount);
  // Positive is what the reader pays, also on a Gutschrift whose corrections exceed the supply.
  const owed = Number(c.payable) > 0;
  const received = credited && Number(c.payable) < 0;
  const [check, setCheck] = useState<Check>({ state: "idle" });
  const [failed, setFailed] = useState<string | null>(null);

  // A line's values are fetched and checked once, for the check and the Herleitung alike.
  const lines = useRef(new Map<string, Promise<Explained>>());
  const line = useCallback(
    (charge: string): Promise<Explained> => {
      let known = lines.current.get(charge);
      if (!known) {
        known = send(sources.evidence(charge)).then((e) => explain(sources.wasm, bill, charge, e));
        known.catch(() => lines.current.delete(charge));
        lines.current.set(charge, known);
      }
      return known;
    },
    [sources, bill],
  );

  /** The bill, then every line that has values behind it; the first difference ends it. */
  async function verdict(): Promise<Verdict | null> {
    const whole = await recompute(sources.wasm, bill);
    if (!whole?.matches) return whole;
    for (const charge of answer.evidence) {
      const what = r.charges.find((ch) => ch.id === charge)?.description ?? charge;
      const found = await line(charge).catch((error) => {
        throw new Error(
          `Die Einzelwerte zu „${what}“ konnten nicht geladen werden: ${messageOf(error)}`,
        );
      });
      if (!found) return null;
      if (!found.matches)
        return { matches: false, message: `Position „${what}“: ${found.message}` };
    }
    const count = answer.evidence.length;
    if (count === 0) return whole;
    const added =
      count === 1
        ? "Die Einzelwerte hinter 1 Position ergeben die berechnete Menge."
        : `Die Einzelwerte hinter ${count} Positionen ergeben die berechneten Mengen.`;
    return { matches: true, message: `${whole.message} ${added}` };
  }

  async function nachrechnen() {
    setCheck({ state: "busy" });
    try {
      setCheck({ state: "done", verdict: await verdict() });
    } catch (error) {
      setCheck({ state: "failed", why: messageOf(error) });
    }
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

  const totals: [string, string, string][] = [
    ...(statement
      ? [["gross", "Gesamtbetrag", c.gross_total] as [string, string, string]]
      : ([
          ["net", "Nettobetrag", read(c.net_total)],
          ["vat", "Umsatzsteuer", read(c.vat_total)],
          ["gross", credited ? "Gutschriftsbetrag" : "Rechnungsbetrag", read(c.gross_total)],
        ] as [string, string, string][])),
    ...(r.payments ?? []).map((p): [string, string, string] => [
      p.id,
      instalment(p),
      negate(p.amount),
    ]),
  ];
  const result = received
    ? "Wir zahlen Ihnen"
    : owed
      ? "Zu zahlen"
      : Number(c.payable) < 0
        ? "Ihr Guthaben"
        : "Ausgeglichen";

  return (
    <article className="grid gap-5" aria-labelledby="bill-title">
      <header>
        <h2 id="bill-title" className="text-title1 font-semibold">
          {answer.title} {number}
        </h2>
        <p className="text-text-2">
          {credited ? "Gutschriftsdatum" : statement ? "Datum" : "Rechnungsdatum"}{" "}
          {formatDate(r.issue_date)} · Zeitraum {formatDate(r.period.start)} bis{" "}
          {lastDay(r.period.end)} · {r.seller.name}
        </p>
        {statement && (
          <p className="text-text-2">
            Nicht umsatzsteuerbar: Es wird keine Umsatzsteuer berechnet.
          </p>
        )}
        {r.preceding?.map((p) => (
          <p key={formatNumber(p.number)} className="text-text-2">
            Korrigiert {credited ? "Gutschrift" : "Rechnung"} {formatNumber(p.number)} vom{" "}
            {formatDate(p.issue_date)}.
          </p>
        ))}
      </header>
      <Card owed={owed}>
        <Label>{result}</Label>
        {Number(c.payable) !== 0 && (
          <Figure>
            <Money value={c.payable} unsigned />
          </Figure>
        )}
        <p>
          {received
            ? `Wir überweisen den Betrag auf Ihr Konto mit der IBAN-Endung ${r.self_billing?.payee_iban.slice(-4)}.`
            : owed
              ? `fällig am ${formatDate(r.due_date)}`
              : "Sie müssen nichts zahlen."}
        </p>
      </Card>
      <div className="flex flex-wrap items-center gap-4">
        <Button onClick={nachrechnen} disabled={check.state === "busy"}>
          {credited ? "Gutschrift" : "Rechnung"} nachrechnen
        </Button>
        <Button variant="link" onClick={() => download("pdf")}>
          PDF
        </Button>
        <Button variant="link" onClick={() => download("xml")}>
          E-Rechnung (XML)
        </Button>
      </div>
      {answer.einvoice && <p className="-mt-3 text-sm text-text-2">{answer.einvoice.text}</p>}
      <p role="status" aria-live="polite" className="min-h-6">
        {check.state === "busy" && "Wird nachgerechnet …"}
        {check.state === "done" && check.verdict === null && (
          <>
            Nachrechnen im Browser ist hier nicht verfügbar. konto hat nachgerechnet:{" "}
            {answer.message}
          </>
        )}
        {check.state === "failed" && `Nicht vollständig nachgerechnet. ${check.why}`}
        {check.state === "done" && check.verdict && (
          <Note tone={check.verdict.matches ? "done" : "critical"}>
            {prose(check.verdict.message)}
            <span className="text-text-2"> Nachgerechnet in Ihrem Browser.</span>
          </Note>
        )}
      </p>
      {failed && <Failure>{failed}</Failure>}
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
                  <th scope="col" className="py-2 text-right font-semibold">
                    Netto
                  </th>
                </tr>
              </thead>
              <tbody>
                {total.lines.map((l) => (
                  <Line
                    key={l.charge}
                    line={l}
                    net={read(l.net)}
                    {...(l.gross ? { gross: read(l.gross) } : {})}
                    charge={r.charges.find((ch) => ch.id === l.charge)}
                    label={answer.labels?.[l.charge]}
                    load={answer.evidence.includes(l.charge) ? line : null}
                  />
                ))}
              </tbody>
              <tfoot>
                <tr>
                  <th scope="row" className="py-2 pr-3 text-left font-semibold">
                    Summe {title} (netto)
                  </th>
                  <td className="py-2 text-right font-semibold">
                    <Money value={read(total.net)} />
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
            {totals.map(([key, label, value]) => (
              <tr key={key} className="border-b border-separator">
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
                {result}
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

/** A line of the bill; one with values behind it opens its Herleitung. */
function Line({
  line,
  net,
  gross,
  charge,
  label,
  load,
}: {
  line: Bill["computed"]["sections"][number]["lines"][number];
  label: LineLabel | undefined;
  net: string;
  gross?: string;
  charge: Bill["request"]["charges"][number] | undefined;
  load: ((charge: string) => Promise<Explained>) | null;
}) {
  const [open, setOpen] = useState(false);
  const panel = useId();
  const what = charge?.description ?? line.charge;
  const tag = label?.tag ?? (line.correction ? "Korrektur" : undefined);
  const evidence = useCallback(
    () => load?.(line.charge) ?? Promise.resolve(null),
    [load, line.charge],
  );
  return (
    <Fragment>
      <tr className={`align-top ${open ? "" : "border-b border-separator"}`}>
        <th scope="row" className="py-2 pr-3 font-normal">
          {what}
          {tag && (
            <span className="ml-2">
              <Badge tone="info">{tag}</Badge>
            </span>
          )}
          {label?.note && <span className="block text-sm text-text-2">{label.note}</span>}
          {charge && (
            <span className="block text-sm whitespace-nowrap text-text-2">
              {formatDate(charge.period.start)} – {lastDay(charge.period.end)}
            </span>
          )}
          {load && (
            <Button
              variant="link"
              className="block text-sm"
              aria-expanded={open}
              aria-controls={panel}
              aria-label={words.derivation(what)}
              onClick={() => setOpen(!open)}
            >
              Herleitung
            </Button>
          )}
        </th>
        <td className="py-2 text-right">
          <Money value={net} />
          {gross && (
            <span className="block text-sm whitespace-nowrap text-text-2">
              <Money value={gross} /> inkl. USt
            </span>
          )}
        </td>
      </tr>
      {load && (
        <tr id={panel} hidden={!open} className="border-b border-separator">
          <td colSpan={2} className="pb-4">
            {open && <Evidence load={evidence} />}
          </td>
        </tr>
      )}
    </Fragment>
  );
}
