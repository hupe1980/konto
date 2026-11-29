// Sign in with a passkey, or set one up with an invitation code from a letter or a link.
import { type FormEvent, useEffect, useRef, useState } from "react";
import { messageOf } from "./api.ts";
import { passkeys, setUp, signIn } from "./passkey.ts";
import type { Me } from "./types.ts";
import { Button, Failure, Field, Status } from "./ui.tsx";

/** The code from `#invitation=…`, taken out of the address bar at once. */
function invitationFromLink(): string | null {
  const params = new URLSearchParams(location.hash.slice(1));
  const code = params.get("invitation");
  if (code) {
    // Out of the history and out of screenshots.
    params.delete("invitation");
    history.replaceState(
      null,
      "",
      `${location.pathname}${location.search}${params.size ? `#${params}` : ""}`,
    );
  }
  return code;
}

export function Signin({
  onSignedIn,
  message,
}: {
  onSignedIn: (me: Me) => void;
  message?: string;
}) {
  const [invited] = useState(invitationFromLink);
  const [code, setCode] = useState(invited ?? "");
  const [status, setStatus] = useState(message ?? "");
  const [busy, setBusy] = useState(false);
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => first.current?.focus({ preventScroll: true }), []);

  if (!passkeys())
    return (
      <Failure>
        Dieser Browser unterstützt keine Passkeys. Bitte aktualisieren Sie ihn oder nutzen Sie ein
        anderes Gerät.
      </Failure>
    );

  async function run(step: () => Promise<Me>) {
    setBusy(true);
    setStatus("Bitte bestätigen Sie mit Ihrem Passkey …");
    try {
      onSignedIn(await step());
    } catch (error) {
      setStatus(messageOf(error));
    } finally {
      setBusy(false);
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!code.trim()) return setStatus("Bitte den Einladungscode eingeben.");
    void run(() => setUp(code));
  }

  return (
    <section className="grid max-w-xl gap-5" aria-labelledby="signin-title" aria-busy={busy}>
      <h2 id="signin-title" className="text-title1 font-semibold">
        Anmelden
      </h2>
      <p>Ohne Passwort: mit Fingerabdruck, Gesicht oder der Geräte-PIN.</p>
      {!invited && (
        <Button
          ref={first}
          className="justify-self-start"
          disabled={busy}
          onClick={() => run(signIn)}
        >
          Mit Passkey anmelden
        </Button>
      )}
      <form className="grid gap-3" noValidate onSubmit={submit}>
        <h3 className="text-title2 font-semibold">Zugang einrichten</h3>
        <p className="text-text-2">
          Mit dem Einladungscode aus Ihrem Brief oder Ihrer E-Mail richten Sie einmalig einen
          Passkey ein.
        </p>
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
        <Button
          ref={invited ? first : undefined}
          type="submit"
          variant={invited ? "primary" : "secondary"}
          className="justify-self-start"
          disabled={busy}
        >
          Zugang einrichten
        </Button>
      </form>
      <Status>{status}</Status>
    </section>
  );
}
