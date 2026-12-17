// The person's accounts at every company: what is open, when, and how it is paid. Picking
// one shows it; another company's invitation adds its account.
import { type FormEvent, useState } from "react";
import { API, messageOf, send } from "./api.ts";
import type { Me, MyAccount } from "./types.ts";
import { Button, Field, Money, More, Note, Status } from "./ui.tsx";

/** One account's key: the same number can exist at two companies. */
export const keyOf = (a: Pick<MyAccount, "creditor" | "account">): string =>
  `${a.creditor}/${a.account}`;

export function Accounts({
  me,
  chosen,
  onChoose,
  onMe,
}: {
  me: Me;
  chosen: string | null;
  onChoose: (account: MyAccount) => void;
  onMe: (me: Me) => void;
}) {
  const companies = Map.groupBy(me.accounts, (a) => a.company);
  const [code, setCode] = useState("");
  const [status, setStatus] = useState("");
  // A new `added` closes the form after an account was added.
  const [added, setAdded] = useState(0);

  async function add(event: FormEvent) {
    event.preventDefault();
    if (!code.trim()) return setStatus("Bitte den Einladungscode eingeben.");
    try {
      onMe(await send<Me>(`${API}/me/invitations`, "POST", { invitation: code }));
      setCode("");
      setStatus("");
      setAdded((n) => n + 1);
    } catch (error) {
      setStatus(messageOf(error));
    }
  }

  return (
    <section className="grid gap-4" aria-labelledby="accounts-title">
      <h2 id="accounts-title" className="text-title1 font-semibold">
        Ihre Konten
      </h2>
      <div className="grid gap-x-6 gap-y-4 md:grid-cols-2">
        {[...companies].map(([company, accounts]) => (
          <section key={company} className="grid content-start gap-2">
            <h3 className="text-title2 font-semibold">{company}</h3>
            <ul className="grid gap-3">
              {accounts.map((a) => {
                const owed = Number(a.open.amount) > 0;
                const pressed = chosen === keyOf(a);
                return (
                  <li key={keyOf(a)}>
                    <button
                      type="button"
                      aria-pressed={pressed}
                      data-key={keyOf(a)}
                      onClick={() => onChoose(a)}
                      className={`grid w-full cursor-pointer gap-1 rounded-panel bg-surface p-4 text-left transition-colors hover:bg-fill ${
                        owed ? "border-2 border-accent" : "border border-separator"
                      } ${pressed ? "outline-3 outline-offset-2 outline-accent" : ""}`}
                    >
                      <span className="text-sm font-semibold text-text-2">
                        {a.kind === "holder"
                          ? `Konto ${a.account}`
                          : `Konto ${a.account}, geteilt bis ${a.ends_de}`}
                      </span>
                      <span className="text-figure">
                        {owed ? <Money value={a.open.amount} /> : a.open.text_de}
                      </span>
                      {a.open.notice?.status === "critical" ? (
                        <Note tone="critical">{a.open.notice.text_de}</Note>
                      ) : (
                        <span>{a.open.hint_de}</span>
                      )}
                      <span className="text-sm text-text-2">{a.payment_de}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
      <More key={added} summary="Konto eines weiteren Unternehmens hinzufügen">
        <form className="grid max-w-md gap-3" noValidate onSubmit={add}>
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
            Konto hinzufügen
          </Button>
          <Status>{status}</Status>
        </form>
      </More>
    </section>
  );
}
