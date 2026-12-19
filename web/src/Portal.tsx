// The Kundenportal: sign in, pick an account of any company, read it and its bill, and,
// as its holder, manage payment, delivery and who else may read it.
import { useEffect, useState } from "react";
import { Accounts, keyOf } from "./Accounts.tsx";
import { AccountView } from "./AccountView.tsx";
import { API, messageOf, Problem, send, tokenMode } from "./api.ts";
import { Desk } from "./Desk.tsx";
import { Legal } from "./Legal.tsx";
import { Signin } from "./Signin.tsx";
import type { Me, MyAccount } from "./types.ts";
import { Button, Failure, Loading } from "./ui.tsx";

export function Portal() {
  // A colleague signed in at the Desk reads „Arbeitsplatz“, a customer their account.
  const [desk, setDesk] = useState<string | null>(null);
  const title = desk ? `Arbeitsplatz · ${desk}` : "Ihr Kundenkonto";
  useEffect(() => {
    document.title = title;
  }, [title]);
  return (
    <div className="flex min-h-full flex-col">
      <header
        className={`material sticky top-0 z-10 border-b border-separator ${desk ? "print:hidden" : ""}`}
      >
        <div className="mx-auto flex max-w-6xl items-center px-4 py-3 sm:px-6">
          <h1 className="text-title2 font-semibold">{title}</h1>
        </div>
      </header>
      <main className="mx-auto grid w-full max-w-6xl flex-1 content-start gap-10 px-4 py-6 sm:px-6">
        {tokenMode ? <ReadOnly /> : <Customer onDesk={setDesk} />}
      </main>
      <div className={desk ? "print:hidden" : ""}>
        <Legal />
      </div>
    </div>
  );
}

/** An operator's backend reading with a portal token: one account, no changes. */
function ReadOnly() {
  const account = new URLSearchParams(location.hash.slice(1)).get("account");
  if (!account)
    return (
      <Failure>Mit einem Token gehört die Kontonummer in den Link (#token=…&account=…).</Failure>
    );
  return <AccountView creditor={null} account={account} holder={false} />;
}

function Customer({ onDesk }: { onDesk: (company: string | null) => void }) {
  const [me, setMe] = useState<Me | null | undefined>(undefined);
  const [message, setMessage] = useState<string | undefined>(undefined);
  const [failed, setFailed] = useState<string | null>(null);
  const [chosen, setChosen] = useState<MyAccount | null>(null);

  useEffect(() => {
    send<Me>(`${API}/me`).then(setMe, (error) =>
      error instanceof Problem && error.status === 401 ? setMe(null) : setFailed(messageOf(error)),
    );
  }, []);

  const staff = me ? me.staff.length > 0 : false;
  // The Desk names the company it works for; a customer's portal names none.
  useEffect(() => {
    if (!staff) onDesk(null);
  }, [staff, onDesk]);

  // The chosen account, kept across a refreshed list; the first one otherwise.
  const current =
    me?.accounts.find((a) => chosen && keyOf(a) === keyOf(chosen)) ?? me?.accounts[0] ?? null;

  async function signOut() {
    const out = await send<{ end_session: string | null }>(`${API}/signout`, "POST").catch(
      () => null,
    );
    // The provider's own session would sign the next person at this device in again.
    if (out?.end_session) return location.assign(out.end_session);
    setChosen(null);
    setMessage("Sie sind abgemeldet.");
    setMe(null);
  }

  if (failed) return <Failure>{failed}</Failure>;
  if (me === undefined) return <Loading>Wird geladen …</Loading>;
  if (me === null) return <Signin onSignedIn={setMe} {...(message ? { message } : {})} />;
  return (
    <>
      <p className="flex flex-wrap items-baseline gap-x-4 print:hidden" data-signed-in>
        <span>
          Angemeldet als <strong>{me.name}</strong>
        </span>
        <Button variant="link" onClick={signOut}>
          Abmelden
        </Button>
      </p>
      {staff ? (
        <Desk me={me} onMe={setMe} onCompany={onDesk} />
      ) : me.accounts.length === 0 ? (
        <p>Zu Ihrem Zugang gehört gerade kein Konto.</p>
      ) : (
        <Accounts me={me} chosen={current && keyOf(current)} onChoose={setChosen} onMe={setMe} />
      )}
      {!staff && current && (
        <AccountView
          key={keyOf(current)}
          creditor={current.creditor}
          account={current.account}
          holder={current.kind === "holder"}
          signin={me.signin}
        />
      )}
    </>
  );
}
