// For the account's holder: share it read-only with a person until a date, see who has
// access, revoke it.
import { type FormEvent, useState } from "react";
import { API, messageOf, named, send } from "./api.ts";
import { formatDate, isoDay } from "./format.ts";
import { useLoad } from "./load.ts";
import type { Delegation, Issued } from "./types.ts";
import { Badge, Button, Card, Failure, Field, Label, Loading, Status } from "./ui.tsx";
import { words } from "./words.ts";

export function Access({ creditor, account }: { creditor: string; account: string }) {
  const { loaded, reload } = useLoad<{ delegations: Delegation[] }>(`${API}/me/delegations`);
  const [name, setName] = useState("");
  const [ends, setEnds] = useState(isoDay(365));
  const [issued, setIssued] = useState<Issued | null>(null);
  const [status, setStatus] = useState("");

  async function share(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || !ends) return setStatus("Bitte Name und Datum angeben.");
    try {
      setIssued(
        await send<Issued>(named(`${API}/me/delegations`, creditor), "POST", {
          account,
          name,
          ends,
        }),
      );
      setName("");
      setStatus("");
      reload();
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  async function revoke(id: string) {
    try {
      await send(`${API}/me/delegations/${encodeURIComponent(id)}`, "DELETE");
      reload();
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  const mine =
    loaded.state === "done"
      ? loaded.data.delegations.filter((d) => d.account === account && d.creditor === creditor)
      : [];
  return (
    <section className="grid gap-4" aria-labelledby="access-title">
      <h2 id="access-title" className="text-title1 font-semibold">
        Zugang teilen
      </h2>
      <p className="text-text-2">
        Eine Person Ihres Vertrauens kann {account} lesen, aber nichts ändern und nicht weiter
        teilen.
      </p>
      {issued && (
        <Card>
          <div role="status">
            <Label>Einladungscode für {issued.name}</Label>
            <p className="text-figure">
              <code className="font-mono" data-code>
                {issued.code}
              </code>
            </p>
            <p>
              Gültig bis {formatDate(issued.expires)}. Er wird nur jetzt angezeigt; geben Sie ihn
              nur dieser Person.
            </p>
          </div>
        </Card>
      )}
      {loaded.state === "loading" && <Loading>Wird geladen …</Loading>}
      {loaded.state === "failed" && <Failure>{loaded.error.message}</Failure>}
      {loaded.state === "done" &&
        (mine.length === 0 ? (
          <p>Niemand sonst hat Zugang.</p>
        ) : (
          <ul className="grid">
            {mine.map((d) => (
              <li
                key={d.id}
                className="flex flex-wrap items-center justify-between gap-2 border-b border-separator py-2"
              >
                <span>
                  <strong>{d.name}</strong> · bis {d.ends ? formatDate(d.ends) : "—"} ·{" "}
                  {d.status === "active" ? (
                    <Badge tone="done">aktiv</Badge>
                  ) : (
                    <Badge tone="info">
                      eingeladen, Code gültig bis {d.expires ? formatDate(d.expires) : "—"}
                    </Badge>
                  )}
                </span>
                <Button
                  variant="link"
                  aria-label={words.revokeAccess(d.name)}
                  onClick={() => revoke(d.id)}
                >
                  Entziehen
                </Button>
              </li>
            ))}
          </ul>
        ))}
      <form className="grid max-w-md gap-3" noValidate onSubmit={share}>
        <Field
          label="Name der Person"
          name="name"
          autoComplete="off"
          required
          maxLength={100}
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <Field
          label="Zugang bis einschließlich"
          name="ends"
          type="date"
          required
          min={isoDay(1)}
          max={isoDay(366)}
          value={ends}
          onChange={(e) => setEnds(e.target.value)}
        />
        <Button type="submit" className="justify-self-start">
          Zugang teilen
        </Button>
        <Status>{status}</Status>
      </form>
    </section>
  );
}
