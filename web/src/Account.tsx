// The account screen: what is open, the last bill and what changed, then the Verlauf.
import { useId } from "react";
import { formatDate, negate, prose } from "./format.ts";
import type { Loaded } from "./load.ts";
import type { Entry, Open, Overview } from "./types.ts";
import { Button, Card, Failure, Figure, Label, Loading, Money, Note } from "./ui.tsx";

export function Account({
  overview,
  onOpen,
  heading,
}: {
  overview: Loaded<Overview>;
  onOpen: (number: string) => void;
  /** The heading, when it is not the customer's own „Ihr Konto …“. */
  heading?: string;
}) {
  // Ids from React, so two accounts on one page (the gallery) never share one.
  const title = useId();
  if (overview.state === "loading") return <Loading>Konto wird geladen …</Loading>;
  if (overview.state === "failed") return <Failure>{overview.error.message}</Failure>;
  const o = overview.data;
  const owed = Number(o.open.amount) > 0;
  const bill = o.last_bill;
  const credited = bill?.title_de === "Gutschrift";
  return (
    <section className="grid gap-5" aria-labelledby={title}>
      <h2 id={title} className="text-title1 font-semibold">
        {heading ?? `Ihr Konto ${o.account}`}
      </h2>
      <div className="grid gap-4 sm:grid-cols-2">
        <Card owed={owed}>
          <Label>{owed ? "Offen" : (o.open.text_de.split(" ")[0] ?? "")}</Label>
          {Number(o.open.amount) !== 0 && (
            <Figure>
              <Money value={o.open.amount} unsigned />
            </Figure>
          )}
          {o.open.notice ? (
            <Note tone={o.open.notice.status}>{o.open.notice.text_de}</Note>
          ) : (
            <p>{o.open.hint_de}</p>
          )}
        </Card>
        {o.open.returned && owed && <Transfer open={o.open} returned={o.open.returned} />}
        {bill && (
          <Card>
            <Label>
              {bill.title_de.startsWith("Aufstellung") ? bill.title_de : `Letzte ${bill.title_de}`}
            </Label>
            <Figure>
              <Money value={credited ? negate(bill.gross) : bill.gross} />
            </Figure>
            <p>
              {bill.number} vom {formatDate(bill.issue_date)}
            </p>
            <Button variant="link" onClick={() => onOpen(bill.number)}>
              {bill.title_de.split(" ")[0]} ansehen
            </Button>
          </Card>
        )}
        {bill?.change_de && (
          <Card className="sm:col-span-2">
            <Label>Was hat sich geändert?</Label>
            <p>{prose(bill.change_de)}</p>
          </Card>
        )}
      </div>
      <Timeline entries={o.timeline} onOpen={onOpen} />
    </section>
  );
}

/** The transfer that settles a returned debit, laid out as a banking app asks for it. */
function Transfer({ open, returned }: { open: Open; returned: NonNullable<Open["returned"]> }) {
  const rows: [string, string][] = [
    ["Empfänger", returned.transfer.name],
    ["IBAN", returned.transfer.iban],
    ["Verwendungszweck", returned.transfer.reference],
  ];
  return (
    <Card>
      <Label>Jetzt überweisen</Label>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
        {rows.map(([term, value]) => (
          <div key={term} className="contents">
            <dt className="text-text-2">{term}</dt>
            <dd className="select-all font-semibold">{value}</dd>
          </div>
        ))}
        <dt className="text-text-2">Betrag</dt>
        <dd className="font-semibold">
          <Money value={open.amount} unsigned />
        </dd>
      </dl>
    </Card>
  );
}

function Timeline({ entries, onOpen }: { entries: Entry[]; onOpen: (number: string) => void }) {
  const title = useId();
  return (
    <section className="grid gap-2" aria-labelledby={title}>
      <h3 id={title} className="text-title2 font-semibold">
        Verlauf
      </h3>
      {entries.length === 0 ? (
        <p className="text-text-2">Noch keine Buchungen.</p>
      ) : (
        <ol className="grid">
          {entries.map((entry) => (
            <li
              key={`${entry.date}-${entry.kind}-${entry.reference ?? entry.text_de}`}
              className="grid grid-cols-[auto_1fr_auto] gap-x-3 border-b border-separator py-3"
            >
              <time dateTime={entry.date} className="text-text-2 tabular-nums">
                {formatDate(entry.date)}
              </time>
              {entry.kind === "bill" && entry.reference ? (
                <Button
                  variant="link"
                  className="justify-self-start text-left"
                  onClick={() => onOpen(entry.reference ?? "")}
                >
                  {entry.text_de}
                </Button>
              ) : (
                <span>{entry.text_de}</span>
              )}
              <span className="text-right font-semibold">
                <Money value={entry.amount} signed />
              </span>
              <span className="col-start-2 text-sm text-text-2">
                Stand <Money value={entry.balance} />
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
