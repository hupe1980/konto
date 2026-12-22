// The account screen: what is open, the last bill and what changed, then the Verlauf.
import { useId, useState } from "react";
import { messageOf } from "./api.ts";
import { formatDate, negate, prose } from "./format.ts";
import type { Loaded } from "./load.ts";
import type { Entry, Open, Overview, Reserved } from "./types.ts";
import { Button, Card, Failure, Field, Figure, Label, Loading, Money, Note } from "./ui.tsx";
import { words } from "./words.ts";

export function Account({
  overview,
  onOpen,
  onRelease,
  onTakeBack,
  heading,
}: {
  overview: Loaded<Overview>;
  onOpen: (number: string) => void;
  /** For a clerk: let a kept payment settle the whole account. */
  onRelease?: (kept: Reserved) => Promise<void>;
  /** For a clerk: take back a payment booked by mistake, for a reason. */
  onTakeBack?: (payment: string, reason: string) => Promise<void>;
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
        {o.open.payout && (
          <Card>
            <Label>Guthaben</Label>
            <Figure>
              <Money value={o.open.payout.amount} />
            </Figure>
            <p>{o.open.payout.text_de}</p>
          </Card>
        )}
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
        {o.open.reserved.length > 0 && (
          <Kept reserved={o.open.reserved} {...(onRelease ? { onRelease } : {})} />
        )}
        {bill?.change_de && (
          <Card className="sm:col-span-2">
            <Label>Was hat sich geändert?</Label>
            <p>{prose(bill.change_de)}</p>
          </Card>
        )}
      </div>
      <Timeline entries={o.timeline} onOpen={onOpen} {...(onTakeBack ? { onTakeBack } : {})} />
    </section>
  );
}

/** Payments that pay one contract only: a prepaid balance, a deposit. */
function Kept({
  reserved,
  onRelease,
}: {
  reserved: Reserved[];
  onRelease?: (kept: Reserved) => Promise<void>;
}) {
  const [asked, setAsked] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  async function release(kept: Reserved) {
    try {
      await onRelease?.(kept);
    } catch (error) {
      setFailed(messageOf(error));
    }
  }

  return (
    <Card className="grid content-start gap-2 sm:col-span-2">
      <Label>Für einzelne Verträge bezahlt</Label>
      <ul className="grid gap-3">
        {reserved.map((kept) => {
          const what = kept.title ?? kept.contract;
          return (
            <li key={kept.payment} className="grid gap-1">
              <p className="flex flex-wrap items-baseline justify-between gap-x-4">
                <span>{what}</span>
                <strong>
                  <Money value={kept.amount} />
                </strong>
              </p>
              <p className="text-sm text-text-2">aus der Zahlung vom {kept.on_de}</p>
              {onRelease &&
                (asked === kept.payment ? (
                  <div className="grid gap-2">
                    <p>Der Betrag gilt dann für das ganze Konto und kann ausgezahlt werden.</p>
                    <p className="flex flex-wrap gap-x-4 gap-y-2">
                      <Button variant="secondary" onClick={() => release(kept)}>
                        Ja, freigeben
                      </Button>
                      <Button variant="link" onClick={() => setAsked(null)}>
                        Abbrechen
                      </Button>
                    </p>
                  </div>
                ) : (
                  <Button
                    variant="link"
                    className="justify-self-start text-sm"
                    aria-label={words.release(kept.amount_de, what)}
                    onClick={() => setAsked(kept.payment)}
                  >
                    Freigeben
                  </Button>
                ))}
            </li>
          );
        })}
      </ul>
      <p className="text-sm text-text-2">
        Wird nur mit dem jeweiligen Vertrag verrechnet, nicht mit anderen Rechnungen.
      </p>
      {failed && <Failure>{failed}</Failure>}
    </Card>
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

function Timeline({
  entries,
  onOpen,
  onTakeBack,
}: {
  entries: Entry[];
  onOpen: (number: string) => void;
  onTakeBack?: (payment: string, reason: string) => Promise<void>;
}) {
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
              {onTakeBack && entry.payment && (
                <TakeBack payment={entry.payment} onTakeBack={onTakeBack} />
              )}
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

const TAKE_BACK_REASONS = ["Falschem Konto zugeordnet", "Doppelt gebucht"];

/** A clerk takes back a payment: what it settled is open again, its bank line waits anew. */
function TakeBack({
  payment,
  onTakeBack,
}: {
  payment: string;
  onTakeBack: (payment: string, reason: string) => Promise<void>;
}) {
  const [asked, setAsked] = useState(false);
  const [reason, setReason] = useState("");
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const reasons = useId();

  if (!asked) {
    return (
      <Button
        variant="link"
        className="col-start-2 justify-self-start text-sm"
        aria-label={words.takeBack(payment)}
        onClick={() => setAsked(true)}
      >
        Zurücknehmen
      </Button>
    );
  }
  return (
    <form
      className="col-span-2 col-start-2 grid max-w-md gap-2 pt-2"
      noValidate
      onSubmit={async (event) => {
        event.preventDefault();
        if (!reason.trim()) return setFailed("Bitte einen Grund angeben.");
        setBusy(true);
        try {
          await onTakeBack(payment, reason.trim());
        } catch (error) {
          setFailed(messageOf(error));
          setBusy(false);
        }
      }}
    >
      <p>
        Was die Zahlung beglichen hat, ist danach wieder offen; ihr Bankumsatz wartet neu auf
        Zuordnung.
      </p>
      <Field
        label="Grund"
        name="reason"
        autoComplete="off"
        list={reasons}
        required
        maxLength={120}
        value={reason}
        onChange={(e) => setReason(e.target.value)}
      />
      <datalist id={reasons}>
        {TAKE_BACK_REASONS.map((r) => (
          <option key={r} value={r} />
        ))}
      </datalist>
      <p className="flex flex-wrap gap-x-4 gap-y-2">
        <Button type="submit" variant="secondary" disabled={busy}>
          Zahlung zurücknehmen
        </Button>
        <Button variant="link" onClick={() => setAsked(false)}>
          Abbrechen
        </Button>
      </p>
      {failed && (
        <p role="alert" className="text-critical">
          {failed}
        </p>
      )}
    </form>
  );
}
