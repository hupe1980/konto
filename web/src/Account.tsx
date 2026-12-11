// The account screen: what is open, the last bill and what changed, then the Verlauf.
import { formatDate, negate, prose } from "./format.ts";
import type { Loaded } from "./load.ts";
import type { Entry, Overview } from "./types.ts";
import { Button, Card, Failure, Figure, Label, Loading, Money } from "./ui.tsx";

export function Account({
  overview,
  onOpen,
}: {
  overview: Loaded<Overview>;
  onOpen: (number: string) => void;
}) {
  if (overview.state === "loading") return <Loading>Konto wird geladen …</Loading>;
  if (overview.state === "failed") return <Failure>{overview.error.message}</Failure>;
  const o = overview.data;
  const owed = Number(o.open.amount) > 0;
  const bill = o.last_bill;
  const credited = bill?.title_de === "Gutschrift";
  return (
    <section className="grid gap-5" aria-labelledby="account-title">
      <h2 id="account-title" className="text-title1 font-semibold">
        Ihr Konto {o.account}
      </h2>
      <div className="grid gap-4 sm:grid-cols-2">
        <Card owed={owed}>
          <Label>{owed ? "Offen" : (o.open.text_de.split(" ")[0] ?? "")}</Label>
          {Number(o.open.amount) !== 0 && (
            <Figure>
              <Money value={o.open.amount} unsigned />
            </Figure>
          )}
          <p>{o.open.hint_de}</p>
        </Card>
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

function Timeline({ entries, onOpen }: { entries: Entry[]; onOpen: (number: string) => void }) {
  return (
    <section className="grid gap-2" aria-labelledby="timeline-title">
      <h3 id="timeline-title" className="text-title2 font-semibold">
        Verlauf
      </h3>
      {entries.length === 0 ? (
        <p className="text-text-2">Noch keine Buchungen.</p>
      ) : (
        <ol className="grid">
          {entries.map((entry) => (
            <li
              key={`${entry.date}-${entry.kind}-${entry.reference ?? entry.text_de}`}
              className="grid grid-cols-[6rem_1fr_auto] gap-x-3 border-b border-separator py-3"
            >
              <time dateTime={entry.date} className="text-text-2">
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
