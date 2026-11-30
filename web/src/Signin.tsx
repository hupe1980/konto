// Sign in with the operator's login or a passkey; connect either with an invitation code
// from a letter or a link.
import { type FormEvent, useEffect, useRef, useState } from "react";
import { API, messageOf } from "./api.ts";
import { useLoad } from "./load.ts";
import { type Methods, returned, viaProvider } from "./oidc.ts";
import { passkeys, setUp, signIn } from "./passkey.ts";
import type { Me } from "./types.ts";
import { Button, Failure, Field, Loading, Status } from "./ui.tsx";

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
  const methods = useLoad<Methods>(`${API}/signin`);
  if (methods.loaded.state === "loading") return <Loading>Wird geladen …</Loading>;
  if (methods.loaded.state === "failed") return <Failure>{methods.loaded.error.message}</Failure>;
  return (
    <Ways
      provider={methods.loaded.data.oidc?.name ?? null}
      onSignedIn={onSignedIn}
      {...(message ? { message } : {})}
    />
  );
}

function Ways({
  provider,
  onSignedIn,
  message,
}: {
  provider: string | null;
  onSignedIn: (me: Me) => void;
  message?: string;
}) {
  const [back] = useState(returned);
  const [invited] = useState(invitationFromLink);
  const [code, setCode] = useState(invited ?? "");
  const [status, setStatus] = useState(back?.message ?? message ?? "");
  const [busy, setBusy] = useState(false);
  const first = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const withCode = invited !== null || back?.code === "signin_unlinked";
  useEffect(() => {
    if (back?.code === "signin_unlinked") field.current?.focus({ preventScroll: true });
    else first.current?.focus({ preventScroll: true });
  }, [back]);

  const keys = passkeys();
  if (!keys && !provider)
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

  async function leave(options: { invitation?: string }) {
    setBusy(true);
    setStatus(`Weiter zu ${provider} …`);
    try {
      await viaProvider(options);
    } catch (error) {
      setStatus(messageOf(error));
      setBusy(false);
    }
  }

  function submit(event: FormEvent, how: "provider" | "passkey") {
    event.preventDefault();
    if (!code.trim()) return setStatus("Bitte den Einladungscode eingeben.");
    if (how === "provider") void leave({ invitation: code });
    else void run(() => setUp(code));
  }

  return (
    <section className="grid max-w-xl gap-5" aria-labelledby="signin-title" aria-busy={busy}>
      <h2 id="signin-title" className="text-title1 font-semibold">
        Anmelden
      </h2>
      {provider ? (
        <p>Mit Ihrem {provider}, oder ohne Passwort mit einem Passkey.</p>
      ) : (
        <p>Ohne Passwort: mit Fingerabdruck, Gesicht oder der Geräte-PIN.</p>
      )}
      {!withCode && (
        <div className="flex flex-wrap gap-3">
          {provider && (
            <Button ref={first} disabled={busy} onClick={() => leave({})}>
              Weiter mit {provider}
            </Button>
          )}
          {keys && (
            <Button
              ref={provider ? undefined : first}
              variant={provider ? "secondary" : "primary"}
              disabled={busy}
              onClick={() => run(signIn)}
            >
              Mit Passkey anmelden
            </Button>
          )}
        </div>
      )}
      <form
        className="grid gap-3"
        noValidate
        onSubmit={(e) => submit(e, provider ? "provider" : "passkey")}
      >
        <h3 className="text-title2 font-semibold">Zugang einrichten</h3>
        <p className="text-text-2">
          {provider
            ? `Mit dem Einladungscode aus Ihrem Brief oder Ihrer E-Mail verbinden Sie Ihr Kundenkonto einmalig mit Ihrem ${provider} oder richten einen Passkey ein.`
            : "Mit dem Einladungscode aus Ihrem Brief oder Ihrer E-Mail richten Sie einmalig einen Passkey ein."}
        </p>
        <Field
          ref={field}
          label="Einladungscode"
          name="invitation"
          autoComplete="off"
          spellCheck={false}
          autoCapitalize="characters"
          required
          value={code}
          onChange={(e) => setCode(e.target.value)}
        />
        <div className="flex flex-wrap gap-3">
          <Button
            ref={withCode ? first : undefined}
            type="submit"
            variant={withCode ? "primary" : "secondary"}
            disabled={busy}
          >
            {provider ? `Mit ${provider} verbinden` : "Zugang einrichten"}
          </Button>
          {provider && keys && (
            <Button variant="secondary" disabled={busy} onClick={(e) => submit(e, "passkey")}>
              Passkey einrichten
            </Button>
          )}
        </div>
      </form>
      <Status>{status}</Status>
    </section>
  );
}
