// The Arbeitsplatz: a clerk signed in as a person finds an account by what the customer says,
// works through what waits for a person, opens an account as its customer sees it, invites
// the customer, and invites or ends colleagues.
import { type FormEvent, type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { AccountView } from "./AccountView.tsx";
import { API, messageOf, named, Problem, send } from "./api.ts";
import { Icon, type IconName } from "./design/Icon.tsx";
import { formatDate, lastDay } from "./format.ts";
import { useLoad } from "./load.ts";
import type { Company, Found, Holder, Inbox, Issued, Me, StaffList, Work } from "./types.ts";
import {
  Badge,
  Button,
  Card,
  Failure,
  Field,
  Loading,
  Money,
  More,
  Note,
  Select,
  Status,
} from "./ui.tsx";
import { words } from "./words.ts";

/** How long typing rests before the search asks. */
const SETTLE = 200;

/** The opened account, kept in the address so Back returns to the worklist. */
const opened = (): string | null => new URLSearchParams(location.hash.slice(1)).get("konto");

export function Desk({
  me,
  onMe,
  onCompany,
}: {
  me: Me;
  onMe: (me: Me) => void;
  onCompany: (company: string) => void;
}) {
  const [company, setCompany] = useState<Company | null>(
    me.working_at ?? (me.staff.length === 1 ? (me.staff[0] ?? null) : null),
  );
  const [open, setOpen] = useState<string | null>(opened);
  useEffect(() => {
    onCompany(company?.company ?? "");
  }, [company, onCompany]);

  useEffect(() => {
    const back = () => setOpen(opened());
    addEventListener("popstate", back);
    return () => removeEventListener("popstate", back);
  }, []);

  function show(account: string | null) {
    history.pushState(
      null,
      "",
      account ? `#konto=${encodeURIComponent(account)}` : location.pathname,
    );
    setOpen(account);
    scrollTo({ top: 0 });
  }

  if (!company)
    return (
      <section className="grid max-w-2xl gap-4" aria-labelledby="companies-title">
        <h2 id="companies-title" className="text-title1 font-semibold">
          Für welches Unternehmen arbeiten Sie?
        </h2>
        <ul className="grid gap-3 sm:grid-cols-2">
          {me.staff.map((c) => (
            <li key={c.creditor}>
              <Button variant="secondary" className="w-full" onClick={() => setCompany(c)}>
                {c.company}
              </Button>
            </li>
          ))}
        </ul>
      </section>
    );

  const creditor = company.creditor;
  return (
    <div className="grid gap-8" data-desk>
      {me.staff.length > 1 && (
        <p className="flex flex-wrap items-baseline gap-x-4 print:hidden">
          <span>
            Sie arbeiten für <strong>{company.company}</strong>
          </span>
          <Button
            variant="link"
            onClick={() => {
              if (open) show(null);
              setCompany(null);
            }}
          >
            Unternehmen wechseln
          </Button>
        </p>
      )}
      <section className="grid gap-2 print:hidden" aria-labelledby="find-title">
        <h2 id="find-title" className="sr-only">
          Konto finden
        </h2>
        <Search
          creditor={creditor}
          label="Konto finden: Name, Konto-, Rechnungsnummer oder Mandatsreferenz"
          shortcut
          onPick={show}
        />
      </section>
      {open ? (
        <OpenAccount key={open} creditor={creditor} account={open} onClose={() => history.back()} />
      ) : (
        <div className="grid items-start gap-10 lg:grid-cols-[minmax(0,1fr)_20rem]">
          <Worklist creditor={creditor} onOpen={show} />
          <aside className="grid gap-6 print:hidden">
            <Colleagues creditor={creditor} />
            <JoinCompany me={me} onMe={onMe} />
          </aside>
        </div>
      )}
    </div>
  );
}

const MATCHED: Record<Found["matched"], string> = {
  account: "Kontonummer",
  name: "Name",
  bill: "Rechnungsnummer",
  mandate: "Mandatsreferenz",
};

/** `text` with the first place `q` occurs, case aside, marked. */
function Marked({ text, q }: { text: string; q: string }) {
  const needle = q.trim().toLocaleLowerCase("de");
  const at = needle ? text.toLocaleLowerCase("de").indexOf(needle) : -1;
  if (at < 0) return <>{text}</>;
  const end = at + needle.length;
  return (
    <>
      {text.slice(0, at)}
      <mark className="rounded-sm bg-info-fill text-text">{text.slice(at, end)}</mark>
      {text.slice(end)}
    </>
  );
}

/**
 * A search that answers as one types. Enter opens the first account found, ↓ and ↑ walk
 * them, Escape clears; `/` anywhere on the page comes back to it when `shortcut` is set.
 */
function Search({
  creditor,
  label,
  onPick,
  initial = "",
  pick = "öffnen",
  shortcut = false,
}: {
  creditor: string;
  label: string;
  onPick: (account: string, found: Found) => void;
  initial?: string;
  /** What choosing a result does, as a screen reader hears it after the account. */
  pick?: string;
  shortcut?: boolean;
}) {
  const [q, setQ] = useState(initial);
  const [found, setFound] = useState<{ results: Found[]; more: boolean } | null>(null);
  const [status, setStatus] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const id = useId();

  useEffect(() => {
    if (!shortcut) return;
    const jump = (event: globalThis.KeyboardEvent) => {
      const target = event.target as HTMLElement;
      if (event.key !== "/" || target.closest("input, textarea, select, [contenteditable]")) return;
      event.preventDefault();
      input.current?.focus();
      input.current?.select();
    };
    addEventListener("keydown", jump);
    return () => removeEventListener("keydown", jump);
  }, [shortcut]);

  useEffect(() => {
    const text = q.trim();
    if (text.length < 2) {
      setFound(null);
      setStatus(text.length === 1 ? "Noch ein Zeichen, dann wird gesucht." : "");
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      send<{ results: Found[]; more: boolean }>(
        named(`${API}/search?q=${encodeURIComponent(text)}`, creditor),
      ).then(
        (answer) => {
          if (!current) return;
          setFound(answer);
          setStatus(words.found(answer.results.length, answer.more));
        },
        (error) => current && setStatus(messageOf(error)),
      );
    }, SETTLE);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [q, creditor]);

  function walk(event: KeyboardEvent) {
    if (event.key === "Escape" && q) {
      setQ("");
      input.current?.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const all = [...(list.current?.querySelectorAll("button") ?? [])];
    if (all.length === 0) return;
    event.preventDefault();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowUp" && at <= 0) return input.current?.focus();
    all[Math.min(all.length - 1, event.key === "ArrowDown" ? at + 1 : at - 1)]?.focus();
  }

  function first(event: FormEvent) {
    event.preventDefault();
    const hit = found?.results[0];
    if (hit) onPick(hit.account, hit);
  }

  return (
    <search className="grid gap-2" onKeyDown={walk}>
      <form className="grid gap-1" noValidate onSubmit={first}>
        <label htmlFor={`${id}q`} className="font-semibold">
          {label}
        </label>
        <div className="relative">
          <Icon
            name="search"
            size={20}
            className="pointer-events-none absolute top-1/2 left-4 -translate-y-1/2 text-text-2"
          />
          <input
            ref={input}
            id={`${id}q`}
            name="q"
            type="search"
            autoComplete="off"
            spellCheck={false}
            maxLength={100}
            aria-controls={`${id}list`}
            aria-keyshortcuts={shortcut ? "/" : undefined}
            className="w-full rounded-panel border border-separator bg-surface py-3 pr-12 pl-12 text-text"
            value={q}
            onChange={(e) => setQ(e.target.value)}
          />
          {shortcut && !q && (
            <kbd className="pointer-events-none absolute top-1/2 right-4 -translate-y-1/2 rounded-sm border border-separator px-2 text-sm text-text-2">
              /
            </kbd>
          )}
        </div>
      </form>
      <Status>{status}</Status>
      <ul ref={list} id={`${id}list`} className="grid gap-1">
        {found?.results.map((r) => {
          const owed = Number(r.open) > 0;
          return (
            <li key={r.account}>
              <button
                type="button"
                onClick={() => onPick(r.account, r)}
                data-found={r.account}
                className="grid w-full cursor-pointer grid-cols-[1fr_auto] items-baseline gap-x-4 rounded-panel border border-separator bg-surface px-4 py-3 text-left transition-colors hover:bg-fill focus-visible:bg-fill"
              >
                <span>
                  <strong>
                    {r.matched === "name" ? (
                      <Marked text={r.name ?? ""} q={q} />
                    ) : (
                      (r.name ?? "ohne Namen")
                    )}
                  </strong>{" "}
                  <span className="text-text-2">
                    · {r.matched === "account" ? <Marked text={r.account} q={q} /> : r.account}
                  </span>
                </span>
                <span className={`tabular-nums ${owed ? "font-semibold" : "text-text-2"}`}>
                  {r.open_de}
                </span>
                <span className="text-sm text-text-2">
                  {r.matched === "bill" || r.matched === "mandate"
                    ? `über ${MATCHED[r.matched]}`
                    : ""}
                  <span className="sr-only">, {pick}</span>
                </span>
                <span className="text-sm text-text-2">{r.due_de ? `fällig ${r.due_de}` : ""}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </search>
  );
}

type Kind = Work["kind"];

const KINDS: { kind: Kind; title: string; one: string; icon: IconName }[] = [
  { kind: "return", title: "Rücklastschriften", one: "Rücklastschrift", icon: "undo" },
  {
    kind: "bank_line",
    title: "Zahlungen ohne Zuordnung",
    one: "Zahlung ohne Zuordnung",
    icon: "tray",
  },
  {
    kind: "payout_account",
    title: "Auszahlungskonten",
    one: "Auszahlungskonto prüfen",
    icon: "lock",
  },
  { kind: "delivery", title: "Nicht zugestellt", one: "Rechnung nicht zugestellt", icon: "doc" },
  {
    kind: "transmission",
    title: "Übermittlung an die Bank",
    one: "Lauf nicht übermittelt",
    icon: "warn",
  },
];

/** How long an item has waited, and how urgent that makes it. */
function Age({ days }: { days: number }) {
  const text = days === 0 ? "seit heute" : days === 1 ? "seit 1 Tag" : `seit ${days} Tagen`;
  if (days >= 14) return <Badge tone="critical">{text}</Badge>;
  if (days >= 7) return <Badge tone="soon">{text}</Badge>;
  return <span>{text}</span>;
}

/** What waits for a person: a count per kind that filters, then the items, the oldest first. */
function Worklist({ creditor, onOpen }: { creditor: string; onOpen: (account: string) => void }) {
  const { loaded, reload, set } = useLoad<{ items: Work[] }>(named(`${API}/worklist`, creditor));
  const [only, setOnly] = useState<Kind | null>(null);
  const [done, setDone] = useState("");

  function settled(item: Work, what: string) {
    setDone(what);
    // Gone at once; the reload confirms it.
    if (loaded.state === "done")
      set({
        items: loaded.data.items.filter((i) => !(i.kind === item.kind && i.id === item.id)),
      });
    reload();
  }

  const items = loaded.state === "done" ? loaded.data.items : [];
  const shown = KINDS.filter((k) => !only || k.kind === only);
  return (
    <section className="grid content-start gap-5 print:hidden" aria-labelledby="work-title">
      <h2 id="work-title" className="text-title1 font-semibold">
        Arbeitsliste
      </h2>
      {loaded.state === "loading" && <Loading>Wird geladen …</Loading>}
      {loaded.state === "failed" && <Failure>{loaded.error.message}</Failure>}
      {loaded.state === "done" && (
        <ul className="grid grid-cols-2 gap-3 sm:grid-cols-4">
          {KINDS.map(({ kind, title, icon }) => {
            const count = items.filter((i) => i.kind === kind).length;
            const pressed = only === kind;
            return (
              <li key={kind}>
                <button
                  type="button"
                  aria-pressed={pressed}
                  disabled={count === 0 && !pressed}
                  onClick={() => setOnly(pressed ? null : kind)}
                  className={`grid h-full w-full cursor-pointer content-start gap-1 rounded-panel border bg-surface p-3 text-left transition-colors hover:bg-fill disabled:cursor-default disabled:hover:bg-surface ${
                    pressed ? "border-accent outline-2 outline-accent" : "border-separator"
                  }`}
                >
                  <span
                    className={`flex items-center gap-2 ${count ? "text-text" : "text-text-2"}`}
                  >
                    <Icon name={icon} size={18} />
                    <span className="text-figure">{count}</span>
                  </span>
                  <span className="text-sm text-text-2">{title}</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {loaded.state === "done" && items.length === 0 && (
        <Card className="grid justify-items-center gap-2 py-10 text-center">
          <span className="grid size-12 place-items-center rounded-full bg-done-fill text-done">
            <Icon name="check" size={24} />
          </span>
          <p className="text-title2 font-semibold">Alles erledigt</p>
          <p className="text-text-2">Nichts wartet auf einen Menschen.</p>
        </Card>
      )}
      <ul className="grid gap-3">
        {shown.flatMap(({ kind, one, icon }) =>
          items
            .filter((i) => i.kind === kind)
            .map((item) => (
              <li key={`${item.kind}/${item.id}`}>
                <WorkItem
                  item={item}
                  title={one}
                  icon={icon}
                  creditor={creditor}
                  onOpen={onOpen}
                  onSettled={settled}
                />
              </li>
            )),
        )}
      </ul>
      <Status>{done}</Status>
    </section>
  );
}

/** Where the search for a payment's account starts: a bill number it names, else the payer. */
function lead(item: Work): string {
  const bill = item.remittance?.match(/\b[A-Z]{1,4}-\d{4}-\d{6}\b/);
  return bill?.[0] ?? item.name ?? "";
}

const REASONS = [
  "Fehlüberweisung, an den Absender zurücküberwiesen",
  "Kein Kunde dieses Unternehmens",
  "Spende",
];

function WorkItem({
  item,
  title,
  icon,
  creditor,
  onOpen,
  onSettled,
}: {
  item: Work;
  title: string;
  icon: IconName;
  creditor: string;
  onOpen: (account: string) => void;
  onSettled: (item: Work, what: string) => void;
}) {
  const [mode, setMode] = useState<"assign" | "return" | "dismiss" | null>(null);
  const [target, setTarget] = useState<Found | null>(null);
  const [contract, setContract] = useState("");
  const [reason, setReason] = useState("");
  const [status, setStatus] = useState("");
  const [busy, setBusy] = useState(false);
  const reasons = useId();

  async function act(path: string, body: unknown, what: string) {
    setBusy(true);
    try {
      await send(named(`${API}${path}`, creditor), "POST", body);
      onSettled(item, what);
    } catch (error) {
      setStatus(messageOf(error));
      setBusy(false);
    }
  }

  const line = `/bank/lines/${encodeURIComponent(item.id)}`;
  const tint = item.kind === "return" ? "bg-critical-fill text-critical" : "bg-fill text-text-2";
  return (
    <Card className="grid grid-cols-[auto_minmax(0,1fr)_auto] gap-x-4 gap-y-3">
      <span className={`row-span-2 grid size-10 place-items-center rounded-full ${tint}`}>
        <Icon name={icon} size={20} />
      </span>
      <div className="grid gap-1">
        <h3 className="font-semibold">{title}</h3>
        <p className="flex flex-wrap items-center gap-x-2 text-sm text-text-2">
          {item.account && <span>Konto {item.account}</span>}
          {item.account && <span aria-hidden="true">·</span>}
          <span>{item.since_de}</span>
          <span aria-hidden="true">·</span>
          <Age days={item.days ?? 0} />
        </p>
      </div>
      <span className="text-figure">{item.amount && <Money value={item.amount} />}</span>
      <p className="col-span-2 max-w-prose">{item.sentence}</p>
      <div className="col-span-3 flex flex-wrap items-center gap-x-4 gap-y-2 sm:col-span-2 sm:col-start-2">
        {item.action === "assign_or_dismiss" && (
          <Button
            variant={mode === "assign" ? "primary" : "secondary"}
            aria-label={words.assignLine(item.sentence)}
            aria-expanded={mode === "assign"}
            onClick={() => {
              setTarget(null);
              setMode(mode === "assign" ? null : "assign");
            }}
          >
            Zuordnen
          </Button>
        )}
        {item.action === "return_or_dismiss" && (
          <Button
            variant={mode === "return" ? "primary" : "secondary"}
            aria-label={words.returnLine(item.sentence)}
            aria-expanded={mode === "return"}
            onClick={() => setMode(mode === "return" ? null : "return")}
          >
            Als Rückgabe buchen
          </Button>
        )}
        {["assign_or_dismiss", "return_or_dismiss", "dismiss"].includes(item.action) && (
          <Button
            variant="link"
            aria-label={words.dismissLine(item.sentence)}
            aria-expanded={mode === "dismiss"}
            onClick={() => setMode(mode === "dismiss" ? null : "dismiss")}
          >
            Verwerfen
          </Button>
        )}
        {item.action === "verify" && item.account && (
          <Button
            disabled={busy}
            aria-label={words.verifyPayout(item.account)}
            onClick={() =>
              act(
                `/accounts/${encodeURIComponent(item.account ?? "")}/payout-account/verification`,
                { revision: item.revision },
                `Auszahlungskonto von ${item.account} freigegeben.`,
              )
            }
          >
            Freigeben
          </Button>
        )}
        {item.action === "wait" && (
          <Badge tone="info">Von Ihnen erfasst: eine zweite Person gibt frei</Badge>
        )}
        {item.action === "requeue" && (
          <>
            <Button
              disabled={busy}
              aria-label={words.resend(item.id)}
              onClick={() =>
                act(
                  `/deliveries/${encodeURIComponent(item.id)}/requeue`,
                  {},
                  `Rechnung ${item.id} wird erneut gesendet.`,
                )
              }
            >
              Erneut senden
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              aria-label={words.byPost(item.id)}
              onClick={() =>
                act(
                  `/deliveries/${encodeURIComponent(item.id)}/requeue`,
                  { channel: "post" },
                  `Rechnung ${item.id} geht per Post.`,
                )
              }
            >
              Per Post senden
            </Button>
          </>
        )}
        {item.action === "resolve" && (
          <>
            <Button
              disabled={busy}
              aria-label={words.bankHolds(item.id)}
              onClick={() =>
                act(
                  `/bank/outbox/${encodeURIComponent(item.id)}/sent`,
                  { order_id: item.order_id ?? undefined, reason: "Bei der Bank geprüft" },
                  `Lauf ${item.id} ist bei der Bank.`,
                )
              }
            >
              Die Bank hat den Auftrag
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              aria-label={words.resendRun(item.id)}
              onClick={() =>
                act(
                  `/bank/outbox/${encodeURIComponent(item.id)}/requeue`,
                  { reason: "Bei der Bank geprüft: nicht erhalten" },
                  `Lauf ${item.id} wird erneut gesendet.`,
                )
              }
            >
              Nicht bei der Bank: erneut senden
            </Button>
          </>
        )}
        {item.action === "resend" && (
          <Button
            disabled={busy}
            aria-label={words.resendRun(item.id)}
            onClick={() =>
              act(
                `/bank/outbox/${encodeURIComponent(item.id)}/requeue`,
                {},
                `Lauf ${item.id} wird erneut gesendet.`,
              )
            }
          >
            Erneut senden
          </Button>
        )}
        {item.account && (
          <Button
            variant="link"
            aria-label={words.openAccount(item.account)}
            onClick={() => onOpen(item.account ?? "")}
          >
            Konto öffnen
          </Button>
        )}
        <p role="status" className="text-text-2">
          {status}
        </p>
      </div>
      {mode === "assign" && (
        <div className="col-span-3 grid gap-3 rounded-control bg-fill p-4 sm:col-span-2 sm:col-start-2">
          {target ? (
            <div className="grid gap-3">
              <p>
                <Money value={item.amount ?? "0"} /> dem Konto <strong>{target.account}</strong>
                {target.name ? ` (${target.name})` : ""} zuordnen?
              </p>
              <ForContract
                creditor={creditor}
                account={target.account}
                value={contract}
                onChange={setContract}
              />
              <div className="flex flex-wrap gap-4">
                <Button
                  disabled={busy}
                  onClick={() =>
                    act(
                      `${line}/assign`,
                      { account: target.account, ...(contract ? { contract } : {}) },
                      `Zahlung dem Konto ${target.account} zugeordnet.`,
                    )
                  }
                >
                  Zuordnen bestätigen
                </Button>
                <Button variant="link" onClick={() => setTarget(null)}>
                  Anderes Konto wählen
                </Button>
              </div>
            </div>
          ) : (
            <Search
              creditor={creditor}
              label="Konto für diese Zahlung"
              pick="für diese Zahlung wählen"
              initial={lead(item)}
              onPick={(_, found) => {
                setContract("");
                setTarget(found);
              }}
            />
          )}
        </div>
      )}
      {mode === "return" && (
        <div className="col-span-3 grid gap-3 rounded-control bg-fill p-4 sm:col-span-2 sm:col-start-2">
          <p>
            Welche Zahlung nimmt die Bank zurück? Was sie beglichen hat, ist danach wieder offen.
          </p>
          <ul className="grid gap-2">
            {(item.returns ?? []).map((paid) => (
              <li key={paid.payment} className="flex flex-wrap items-center gap-x-4 gap-y-1">
                <span>
                  Zahlung <strong>{paid.payment}</strong> vom {paid.date_de} auf Konto{" "}
                  {paid.account}
                </span>
                <Button
                  variant="secondary"
                  disabled={busy}
                  aria-label={words.returnPayment(paid.payment, paid.account)}
                  onClick={() =>
                    act(
                      `${line}/assign`,
                      { payment: paid.payment },
                      `Zahlung ${paid.payment} zurückgebucht.`,
                    )
                  }
                >
                  Zurückbuchen
                </Button>
              </li>
            ))}
          </ul>
        </div>
      )}
      {mode === "dismiss" && (
        <form
          className="col-span-3 grid max-w-md gap-3 rounded-control bg-fill p-4 sm:col-span-2 sm:col-start-2"
          noValidate
          onSubmit={(event) => {
            event.preventDefault();
            if (!reason.trim()) return setStatus("Bitte einen Grund angeben.");
            void act(`${line}/dismiss`, { reason }, "Zahlung verworfen.");
          }}
        >
          <Field
            label="Grund, für die Prüfung festgehalten"
            name="reason"
            autoComplete="off"
            list={reasons}
            required
            maxLength={500}
            value={reason}
            onChange={(e) => setReason(e.target.value)}
          />
          <datalist id={reasons}>
            {REASONS.map((r) => (
              <option key={r} value={r} />
            ))}
          </datalist>
          <Button type="submit" variant="secondary" disabled={busy} className="justify-self-start">
            Verwerfen
          </Button>
        </form>
      )}
    </Card>
  );
}

/** Whether a payment is for the whole account or one contract; nothing to choose without one. */
function ForContract({
  creditor,
  account,
  value,
  onChange,
}: {
  creditor: string;
  account: string;
  value: string;
  onChange: (contract: string) => void;
}) {
  const { loaded } = useLoad<Inbox>(
    named(`${API}/accounts/${encodeURIComponent(account)}/charges`, creditor),
  );
  const contracts = loaded.state === "done" ? (loaded.data.contracts ?? []) : [];
  if (contracts.length === 0) return null;
  return (
    <Select label="Zahlung gilt für" value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="">das ganze Konto</option>
      {contracts.map((c) => (
        <option key={c.contract} value={c.contract}>
          {c.title ? `nur ${c.title} (${c.contract})` : `nur ${c.contract}`}
        </option>
      ))}
    </Select>
  );
}

/** An account as its customer sees it, and its invitation to the portal. */
function OpenAccount({
  creditor,
  account,
  onClose,
}: {
  creditor: string;
  account: string;
  onClose: () => void;
}) {
  return (
    <div className="grid gap-8">
      <nav aria-labelledby="crumbs" className="print:hidden">
        <h2 id="crumbs" className="sr-only">
          Sie sind hier
        </h2>
        <ol className="flex flex-wrap items-center gap-2 text-text-2">
          <li>
            <Button variant="link" className="inline-flex items-center gap-1" onClick={onClose}>
              <Icon name="back" /> Arbeitsliste
            </Button>
          </li>
          <li aria-hidden="true">/</li>
          <li aria-current="page" className="text-text">
            Konto {account}
          </li>
        </ol>
      </nav>
      <InviteCustomer creditor={creditor} account={account} />
      <div className="grid gap-8 print:hidden">
        <Recipient creditor={creditor} account={account} />
        <Unbilled creditor={creditor} account={account} />
        <AccountView
          creditor={creditor}
          account={account}
          holder={false}
          clerk
          heading={`Konto ${account}`}
        />
      </div>
    </div>
  );
}

/** Who the bills go to, who said so, and the change ahead: a caller's „Ich bin umgezogen“. */
function Recipient({ creditor, account }: { creditor: string; account: string }) {
  const { loaded } = useLoad<Holder>(
    named(`${API}/accounts/${encodeURIComponent(account)}/holder`, creditor),
  );
  const title = useId();
  if (loaded.state === "loading") return <Loading>Rechnungsempfänger wird geladen …</Loading>;
  const missing =
    loaded.state === "failed" && loaded.error instanceof Problem && loaded.error.status === 404;
  if (loaded.state === "failed" && !missing) return <Failure>{loaded.error.message}</Failure>;
  const holder = loaded.state === "failed" ? null : loaded.data;
  return (
    <section aria-labelledby={title}>
      <Card className="grid gap-3">
        <h2 id={title} className="text-title2 font-semibold">
          Rechnungsempfänger
        </h2>
        {holder === null ? (
          <p>Noch keiner hinterlegt. Ohne Empfänger wird keine Rechnung erstellt.</p>
        ) : (
          <>
            <Postal buyer={holder.buyer} />
            <p>
              {holder.delivery === "email" ? (
                <>
                  Rechnungen per E-Mail an{" "}
                  <span className="break-all">{holder.buyer.electronic_address}</span>
                </>
              ) : holder.delivery === "peppol" ? (
                <>
                  E-Rechnungen über PEPPOL an{" "}
                  <span className="break-all">{holder.buyer.peppol_id}</span>
                </>
              ) : (
                "Rechnungen per Post"
              )}
            </p>
            <p className="text-sm text-text-2">
              {holder.stated_by ? (
                <>
                  Gemeldet vom Vertragssystem, gültig ab {holder.stated_by.valid_from_de} ·{" "}
                  <span className="break-all">{holder.stated_by.holder}</span>
                </>
              ) : (
                "Von Hand erfasst"
              )}
            </p>
            {holder.next && (
              <div className="grid gap-1 border-t border-separator pt-3">
                <h3 className="font-semibold">Ab {holder.next.valid_from_de}</h3>
                <Postal buyer={holder.next.buyer} />
              </div>
            )}
          </>
        )}
      </Card>
    </section>
  );
}

function Postal({ buyer }: { buyer: Holder["buyer"] }) {
  const { lines, post_code, city, country } = buyer.address;
  return (
    <address className="not-italic">
      {[buyer.name, ...lines, `${post_code} ${city}`, ...(country === "DE" ? [] : [country])].map(
        (line) => (
          <span key={line} className="block">
            {line}
          </span>
        ),
      )}
    </address>
  );
}

/** What the engines delivered and no bill has taken yet: the answer to „Warum steht das nicht
 * auf meiner Rechnung?“ */
function Unbilled({ creditor, account }: { creditor: string; account: string }) {
  const { loaded } = useLoad<Inbox>(
    named(`${API}/accounts/${encodeURIComponent(account)}/charges`, creditor),
  );
  const title = useId();
  if (loaded.state === "loading") return <Loading>Offene Positionen werden geladen …</Loading>;
  if (loaded.state === "failed") return <Failure>{loaded.error.message}</Failure>;
  const { lines, net } = loaded.data;
  return (
    <section aria-labelledby={title} data-unbilled={lines.length}>
      <Card className="grid gap-3">
        <div className="flex flex-wrap items-baseline justify-between gap-x-6">
          <h2 id={title} className="text-title2 font-semibold">
            Noch nicht abgerechnet
          </h2>
          {lines.length > 0 && (
            <p className="text-title2 font-semibold">
              <Money value={net} /> <span className="text-base font-normal text-text-2">netto</span>
            </p>
          )}
        </div>
        {lines.length === 0 ? (
          <p className="text-text-2">Alles, was geliefert wurde, steht auf einer Rechnung.</p>
        ) : (
          <>
            <p className="text-text-2">
              Jede Position kommt auf die erste Rechnung nach dem Ende ihres Zeitraums.
            </p>
            <ul className="grid">
              {lines.map((l) => {
                const [first, last] = [formatDate(l.start), lastDay(l.end)];
                return (
                  <li
                    key={l.charge}
                    className="grid grid-cols-[1fr_auto] gap-x-4 border-t border-separator py-3"
                  >
                    <span>{l.description}</span>
                    <span className="text-right">
                      <Money value={l.net} />
                      {l.gross_de && (
                        <span className="block text-sm text-text-2">{l.gross_de} inkl. USt</span>
                      )}
                    </span>
                    <span className="col-span-2 text-sm text-text-2">
                      <span aria-hidden="true">
                        {first}–{last}
                      </span>
                      <span className="sr-only">{words.period(first, last)}</span> ·{" "}
                      <span className="break-all">{l.contract}</span>
                    </span>
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </Card>
    </section>
  );
}

/** A code with which the customer sets up the portal: read out on the phone, or printed. */
function InviteCustomer({ creditor, account }: { creditor: string; account: string }) {
  const [issued, setIssued] = useState<Issued | null>(null);
  const [status, setStatus] = useState("");

  async function invite() {
    try {
      setIssued(
        await send<Issued>(
          named(`${API}/accounts/${encodeURIComponent(account)}/invitations`, creditor),
          "POST",
          {},
        ),
      );
      setStatus("");
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  return (
    <Card className="grid gap-3 print:border-0">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="grid gap-1 print:hidden">
          <h2 className="text-title2 font-semibold">Kunden einladen</h2>
          <p className="text-text-2">
            Ein Code, mit dem die Kundin oder der Kunde das Kundenportal einrichtet: 14 Tage gültig,
            einmal nutzbar; ein neuer ersetzt einen offenen.
          </p>
        </div>
        {!issued && (
          <Button variant="secondary" onClick={invite}>
            Einladungscode erzeugen
          </Button>
        )}
      </div>
      {issued && (
        <div className="grid gap-3">
          <div role="status" className="grid gap-1">
            <p className="text-sm font-semibold text-text-2">
              Einladungscode für {issued.name} · Konto {account}
            </p>
            <p className="text-figure">
              <code className="font-mono tracking-wider break-all" data-code>
                {issued.code}
              </code>
            </p>
            <p className="text-text-2">
              Gültig bis {formatDate(issued.expires)}. Er wird nur jetzt angezeigt.
            </p>
          </div>
          <Button
            variant="secondary"
            className="justify-self-start print:hidden"
            onClick={() => print()}
          >
            Drucken
          </Button>
        </div>
      )}
      <Status>{status}</Status>
    </Card>
  );
}

/** Who works at the Desk: invite a colleague, end a colleague's access at once. */
function Colleagues({ creditor }: { creditor: string }) {
  const { loaded, reload } = useLoad<StaffList>(named(`${API}/staff`, creditor));
  const [name, setName] = useState("");
  const [issued, setIssued] = useState<Issued | null>(null);
  const [ending, setEnding] = useState<string | null>(null);
  const [status, setStatus] = useState("");

  async function invite(event: FormEvent) {
    event.preventDefault();
    if (!name.trim()) return setStatus("Bitte den Namen angeben.");
    try {
      setIssued(await send<Issued>(named(`${API}/staff/invitations`, creditor), "POST", { name }));
      setName("");
      setStatus("");
      reload();
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  async function end(id: string, what: string) {
    try {
      await send(named(`${API}/staff/${encodeURIComponent(id)}`, creditor), "DELETE");
      setEnding(null);
      setStatus(what);
      reload();
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  const list = loaded.state === "done" ? loaded.data : null;
  const current = list?.staff.filter((s) => s.current) ?? [];
  return (
    <section className="grid gap-4" aria-labelledby="colleagues-title">
      <h2 id="colleagues-title" className="text-title2 font-semibold">
        Kolleginnen und Kollegen
      </h2>
      {loaded.state === "loading" && <Loading>Wird geladen …</Loading>}
      {loaded.state === "failed" && <Failure>{loaded.error.message}</Failure>}
      {list && (
        <ul className="grid gap-3">
          {current.map((s) => {
            const self = s.person === list.me;
            const ways = [
              s.passkeys.length > 0 ? "Passkey" : null,
              ...s.identities.map((i) => `Login über ${new URL(i.issuer).host}`),
            ].filter(Boolean);
            return (
              <li key={s.grant} className="grid grid-cols-[auto_1fr] items-start gap-x-3">
                <span className="grid size-8 place-items-center rounded-full bg-fill text-text-2">
                  <Icon name="person" />
                </span>
                <div className="grid gap-1">
                  <p>
                    <strong>{s.name}</strong>
                    {self && <span className="text-text-2"> (Sie)</span>}
                  </p>
                  <p className="text-sm text-text-2">
                    {ways.join(", ") || "noch nicht angemeldet"} · seit {formatDate(s.granted)}
                  </p>
                  {!self &&
                    (ending === s.grant ? (
                      <span className="flex flex-wrap gap-x-4 gap-y-2">
                        <Button
                          variant="secondary"
                          onClick={() => end(s.grant, `Der Zugang von ${s.name} ist beendet.`)}
                        >
                          Ja, sofort beenden
                        </Button>
                        <Button variant="link" onClick={() => setEnding(null)}>
                          Abbrechen
                        </Button>
                      </span>
                    ) : (
                      <Button
                        variant="link"
                        className="justify-self-start text-sm"
                        aria-label={words.endStaff(s.name)}
                        onClick={() => setEnding(s.grant)}
                      >
                        Zugang beenden
                      </Button>
                    ))}
                </div>
              </li>
            );
          })}
          {list.invitations.map((i) => (
            <li key={i.id} className="grid grid-cols-[auto_1fr] items-start gap-x-3">
              <span className="grid size-8 place-items-center rounded-full bg-info-fill text-info">
                <Icon name="clock" />
              </span>
              <div className="grid gap-1">
                <p>
                  <strong>{i.name}</strong>
                </p>
                <p className="text-sm text-text-2">
                  eingeladen, Code gültig bis {formatDate(i.expires)}
                </p>
                <Button
                  variant="link"
                  className="justify-self-start text-sm"
                  aria-label={words.withdrawInvitation(i.name)}
                  onClick={() => end(i.id, `Die Einladung für ${i.name} ist zurückgezogen.`)}
                >
                  Zurückziehen
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {issued && (
        <Note tone="info">
          <span role="status" className="grid gap-1">
            <span className="font-semibold">Einladungscode für {issued.name}</span>
            <code className="font-mono break-all" data-code>
              {issued.code}
            </code>
            <span>Gültig bis {formatDate(issued.expires)}. Er wird nur jetzt angezeigt.</span>
          </span>
        </Note>
      )}
      <More summary="Kollegin oder Kollegen einladen">
        <form className="grid gap-3" noValidate onSubmit={invite}>
          <Field
            label="Name"
            name="colleague"
            autoComplete="off"
            required
            maxLength={100}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <Button type="submit" variant="secondary" className="justify-self-start">
            Einladen
          </Button>
        </form>
      </More>
      <Status>{status}</Status>
      {list && list.ended.length > 0 && (
        <More summary={`Beendete Zugänge (${list.ended.length})`}>
          <ul className="grid gap-1 text-sm text-text-2">
            {list.ended.map((e) => (
              <li key={e.grant}>
                {e.name}: am {formatDate(e.ended)} von {e.ended_by} beendet
              </li>
            ))}
          </ul>
        </More>
      )}
    </section>
  );
}

/** Redeem another company's staff invitation, signed in. */
function JoinCompany({ me, onMe }: { me: Me; onMe: (me: Me) => void }) {
  const [code, setCode] = useState("");
  const [status, setStatus] = useState("");

  async function join(event: FormEvent) {
    event.preventDefault();
    if (!code.trim()) return setStatus("Bitte den Einladungscode eingeben.");
    try {
      const now = await send<Me>(`${API}/me/invitations`, "POST", { invitation: code });
      const added = now.staff.find((c) => !me.staff.some((s) => s.creditor === c.creditor));
      setCode("");
      setStatus(added ? `Sie arbeiten jetzt auch für ${added.company}.` : "Eingelöst.");
      onMe(now);
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  return (
    <More summary="Einladung eines weiteren Unternehmens einlösen">
      <form className="grid gap-3" noValidate onSubmit={join}>
        <Field
          label="Einladungscode"
          name="invitation"
          autoComplete="off"
          spellCheck={false}
          autoCapitalize="characters"
          required
          value={code}
          onChange={(e) => setCode(e.target.value)}
        />
        <Button type="submit" variant="secondary" className="justify-self-start">
          Einlösen
        </Button>
        <Status>{status}</Status>
      </form>
    </More>
  );
}
