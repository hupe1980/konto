// The Kundenportal: sign in, pick an account of any company, read it and its bill, and,
// as its holder, manage payment, delivery and who else may read it.
import { useEffect, useRef, useState } from "react";
import { Access } from "./Access.tsx";
import { Account } from "./Account.tsx";
import { Accounts, keyOf } from "./Accounts.tsx";
import { API, messageOf, named, Problem, send, tokenMode } from "./api.ts";
import { BillView, documentUrl } from "./Bill.tsx";
import { useLoad } from "./load.ts";
import { Settings } from "./Settings.tsx";
import { Signin } from "./Signin.tsx";
import type { BillAnswer, Me, MyAccount, Overview, SigninState } from "./types.ts";
import { Button, Failure, Loading } from "./ui.tsx";

/** The recompute module, next to the page. */
const WASM = `${import.meta.env.BASE_URL}konto_wasm.wasm`;

export function Portal() {
  return (
    <div className="min-h-full">
      <header className="material sticky top-0 z-10 border-b border-separator">
        <div className="mx-auto flex max-w-6xl items-center px-4 py-3 sm:px-6">
          <h1 className="text-title2 font-semibold">Ihr Kundenkonto</h1>
        </div>
      </header>
      <main className="mx-auto grid max-w-6xl gap-10 px-4 py-6 sm:px-6">
        {tokenMode ? <ReadOnly /> : <Customer />}
      </main>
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

function Customer() {
  const [me, setMe] = useState<Me | null | undefined>(undefined);
  const [message, setMessage] = useState<string | undefined>(undefined);
  const [failed, setFailed] = useState<string | null>(null);
  const [chosen, setChosen] = useState<MyAccount | null>(null);

  useEffect(() => {
    send<Me>(`${API}/me`).then(setMe, (error) =>
      error instanceof Problem && error.status === 401 ? setMe(null) : setFailed(messageOf(error)),
    );
  }, []);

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
      <p className="flex flex-wrap items-baseline gap-x-4" data-signed-in>
        <span>
          Angemeldet als <strong>{me.name}</strong>
        </span>
        <Button variant="link" onClick={signOut}>
          Abmelden
        </Button>
      </p>
      {me.accounts.length === 0 ? (
        <p>Zu Ihrem Zugang gehört gerade kein Konto.</p>
      ) : (
        <Accounts me={me} chosen={current && keyOf(current)} onChoose={setChosen} onMe={setMe} />
      )}
      {current && (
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

/** One account with its bill beside it, and for the holder what they manage. */
function AccountView({
  creditor,
  account,
  holder,
  signin,
}: {
  creditor: string | null;
  account: string;
  holder: boolean;
  signin?: SigninState;
}) {
  const overview = useLoad<Overview>(
    named(`${API}/accounts/${encodeURIComponent(account)}/overview`, creditor),
  );
  const [picked, setPicked] = useState<string | null>(null);
  const billRef = useRef<HTMLDivElement>(null);
  const number =
    picked ??
    (overview.loaded.state === "done" ? (overview.loaded.data.last_bill?.number ?? null) : null);
  const src = number ? named(`${API}/bills/${encodeURIComponent(number)}`, creditor) : null;
  const bill = useLoad<BillAnswer>(src);

  function open(n: string) {
    setPicked(n);
    billRef.current?.focus({ preventScroll: true });
    billRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
  }

  return (
    <>
      <div className="grid items-start gap-10 lg:grid-cols-[5fr_6fr]">
        <Account overview={overview.loaded} onOpen={open} />
        <div ref={billRef} tabIndex={-1} className="outline-none">
          {src && bill.loaded.state === "loading" && <Loading>Rechnung wird geladen …</Loading>}
          {bill.loaded.state === "failed" && <Failure>{bill.loaded.error.message}</Failure>}
          {src && bill.loaded.state === "done" && (
            <BillView
              answer={bill.loaded.data}
              sources={{
                pdf: documentUrl(src, "pdf"),
                xml: documentUrl(src, "xrechnung"),
                wasm: WASM,
                evidence: (charge) => documentUrl(src, `evidence/${encodeURIComponent(charge)}`),
              }}
            />
          )}
        </div>
      </div>
      {holder && creditor && (
        <>
          <Settings creditor={creditor} account={account} {...(signin ? { signin } : {})} />
          <Access creditor={creditor} account={account} />
        </>
      )}
    </>
  );
}
