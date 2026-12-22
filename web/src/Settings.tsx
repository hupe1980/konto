// For the account's holder: „Bezahlen“ (a SEPA mandate under its text, or transfer) and
// „Rechnungen erhalten“ (e-mail with consent, or post). When konto wants a fresh
// confirmation, the browser asks for the passkey once and the change is saved after it; a
// customer signed in with the operator's login confirms there before a form opens.
import { type FormEvent, useState } from "react";
import { API, messageOf, named, Problem, send } from "./api.ts";
import { useLoad } from "./load.ts";
import { confirmed, viaProvider } from "./oidc.ts";
import { signIn } from "./passkey.ts";
import type { Settings as Data, SigninState } from "./types.ts";
import { Button, Check, Failure, Field, Loading, More, Note, Status } from "./ui.tsx";

export function Settings({
  creditor,
  account,
  signin = { method: "passkey", confirmed_until: null },
}: {
  creditor: string;
  account: string;
  signin?: SigninState;
}) {
  const path = (what: string) =>
    named(`${API}/accounts/${encodeURIComponent(account)}/${what}`, creditor);
  const { loaded, set, reload } = useLoad<Data>(path("settings"));
  const [status, setStatus] = useState("");
  const [busy, setBusy] = useState(false);
  const [stale, setStale] = useState(() => !confirmed(signin));

  async function confirm() {
    setBusy(true);
    setStatus("Weiter zur Anmeldung …");
    try {
      await viaProvider({ fresh: true });
    } catch (error) {
      setStatus(messageOf(error));
      setBusy(false);
    }
  }

  async function save(what: "payment" | "delivery", body: unknown, done: string) {
    setBusy(true);
    setStatus("Wird gespeichert …");
    const put = () => send<Data>(path(what), "PUT", body, path("settings"));
    try {
      let settings: Data;
      try {
        settings = await put();
      } catch (error) {
        if (!(error instanceof Problem) || error.code !== "reauth_required") throw error;
        if (signin.method === "oidc") return setStale(true);
        setStatus("Bitte bestätigen Sie die Änderung mit Ihrem Passkey …");
        await signIn();
        settings = await put();
      }
      set(settings);
      setStatus(done);
    } catch (error) {
      if (error instanceof Problem && error.code === "precondition_failed") {
        // Changed elsewhere since it was read: show the current state, keep nothing stale.
        reload();
        setStatus(
          "Inzwischen wurde hier etwas geändert. Bitte prüfen Sie den aktuellen Stand und speichern Sie erneut.",
        );
        return;
      }
      setStatus(messageOf(error));
    } finally {
      setBusy(false);
    }
  }

  if (loaded.state === "loading") return <Loading>Einstellungen werden geladen …</Loading>;
  // A delegate reads the account but not its settings.
  if (loaded.state === "failed")
    return loaded.error instanceof Problem && loaded.error.status === 403 ? null : (
      <Failure>{loaded.error.message}</Failure>
    );
  const s = loaded.data;
  return (
    <div className="grid gap-8 md:grid-cols-2" aria-busy={busy}>
      {/* A saved change starts its form afresh, closed. */}
      <Payment
        key={s.payment.method === "direct_debit" ? s.payment.mandate : "transfer"}
        settings={s}
        save={save}
        locked={stale}
      />
      <Delivery
        key={`${s.delivery.channel}:${s.delivery.address}`}
        settings={s}
        save={save}
        locked={stale}
      />
      {stale && (
        <div className="grid justify-items-start gap-3 md:col-span-2" data-confirm>
          <p>Um Zahlung oder Rechnungsversand zu ändern, bestätigen Sie bitte Ihre Anmeldung.</p>
          <Button variant="secondary" disabled={busy} onClick={confirm}>
            Anmeldung bestätigen
          </Button>
        </div>
      )}
      <div className="md:col-span-2">
        <Status>{status}</Status>
      </div>
    </div>
  );
}

type Save = (what: "payment" | "delivery", body: unknown, done: string) => Promise<void>;

type Part = { settings: Data; save: Save; locked: boolean };

function Payment({ settings: s, save, locked }: Part) {
  const p = s.payment;
  const [owner, setOwner] = useState(p.method === "direct_debit" ? p.account_holder : s.holder);
  const [iban, setIban] = useState("");
  const [agree, setAgree] = useState(false);
  const [hint, setHint] = useState("");

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!iban.trim() || !owner.trim()) return setHint("Bitte Kontoinhaber und IBAN angeben.");
    if (!agree) return setHint("Bitte dem Mandat zustimmen.");
    setHint("");
    void save(
      "payment",
      { method: "direct_debit", iban, account_holder: owner, agree: true },
      "Die Lastschrift ist eingerichtet; sie gilt ab der nächsten Rechnung.",
    );
  }

  return (
    <section className="grid content-start gap-3" aria-labelledby="payment-title">
      <h2 id="payment-title" className="text-title1 font-semibold">
        Bezahlen
      </h2>
      {p.method === "direct_debit" ? (
        <p>
          Per SEPA-Lastschrift von <strong>{p.iban}</strong> ({p.account_holder}), Mandat{" "}
          {p.mandate} vom {p.signed_de}.
        </p>
      ) : p.ended ? (
        <Note tone="critical">{p.ended.text_de}</Note>
      ) : (
        <p>Per Überweisung: Sie überweisen jede Rechnung selbst.</p>
      )}
      {s.direct_debit_offered && !locked && (
        <More
          summary={p.method === "direct_debit" ? "Andere IBAN verwenden" : "Lastschrift einrichten"}
          open={p.method === "transfer" && p.ended !== null}
        >
          <form className="grid gap-3" noValidate onSubmit={submit}>
            <Field
              label="Kontoinhaber"
              name="account_holder"
              autoComplete="name"
              required
              maxLength={100}
              value={owner}
              onChange={(e) => setOwner(e.target.value)}
            />
            <Field
              label="IBAN"
              name="iban"
              autoComplete="off"
              spellCheck={false}
              autoCapitalize="characters"
              required
              placeholder="DE89 3704 0044 0532 0130 00"
              value={iban}
              onChange={(e) => setIban(e.target.value)}
            />
            <div className="rounded-control bg-fill p-3 text-sm whitespace-pre-line" data-mandate>
              {s.mandate_text}
            </div>
            <Check
              label="Ich erteile dieses SEPA-Lastschriftmandat."
              name="agree"
              checked={agree}
              onChange={(e) => setAgree(e.target.checked)}
            />
            <Button type="submit" className="justify-self-start">
              {p.method === "direct_debit" ? "Neue IBAN verwenden" : "Lastschrift erteilen"}
            </Button>
            {hint && <Failure>{hint}</Failure>}
          </form>
        </More>
      )}
      {p.method === "direct_debit" && !locked && (
        <Button
          variant="link"
          className="justify-self-start"
          onClick={() =>
            save(
              "payment",
              { method: "transfer" },
              "Ab der nächsten Rechnung überweisen Sie selbst.",
            )
          }
        >
          Auf Überweisung umstellen
        </Button>
      )}
    </section>
  );
}

function Delivery({ settings: s, save, locked }: Part) {
  const d = s.delivery;
  const [mail, setMail] = useState(d.channel === "email" ? d.address : "");
  const [consent, setConsent] = useState(false);
  const [hint, setHint] = useState("");

  // A business receives e-invoices by law and needs no consent to them.
  const business = d.electronic_only;

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!mail.trim()) return setHint("Bitte eine E-Mail-Adresse angeben.");
    if (!consent && !business) return setHint("Bitte zustimmen.");
    setHint("");
    void save(
      "delivery",
      { channel: "email", address: mail, consent: true },
      "Ab der nächsten Rechnung kommt sie per E-Mail.",
    );
  }

  return (
    <section className="grid content-start gap-3" aria-labelledby="delivery-title">
      <h2 id="delivery-title" className="text-title1 font-semibold">
        Rechnungen erhalten
      </h2>
      {d.channel === "email" ? (
        <p>
          Per E-Mail an <strong>{d.address}</strong>
          {business ? ", als E-Rechnung." : `, zugestimmt am ${d.consent_de}.`}
        </p>
      ) : d.channel === "peppol" ? (
        <p>
          Als E-Rechnung über PEPPOL an <strong>{d.address}</strong>.
        </p>
      ) : (
        <div>
          <p>Per Post an:</p>
          <p className="whitespace-pre-line">{d.address}</p>
        </div>
      )}
      {!locked && (
        <More summary={d.channel === "email" ? "Andere Adresse" : "Per E-Mail erhalten"}>
          <form className="grid gap-3" noValidate onSubmit={submit}>
            <Field
              label="E-Mail-Adresse"
              name="address"
              type="email"
              autoComplete="email"
              required
              value={mail}
              onChange={(e) => setMail(e.target.value)}
            />
            {!business && (
              <Check
                label="Ich möchte meine Rechnungen per E-Mail erhalten."
                name="consent"
                checked={consent}
                onChange={(e) => setConsent(e.target.checked)}
              />
            )}
            <Button type="submit" className="justify-self-start">
              {d.channel === "email" ? "Adresse ändern" : "Per E-Mail erhalten"}
            </Button>
            {hint && <Failure>{hint}</Failure>}
          </form>
        </More>
      )}
      {d.channel === "email" && !business && !locked && (
        <Button
          variant="link"
          className="justify-self-start"
          onClick={() =>
            save("delivery", { channel: "post" }, "Ab der nächsten Rechnung kommt sie per Post.")
          }
        >
          Wieder per Post
        </Button>
      )}
    </section>
  );
}
