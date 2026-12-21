// One account with its bill beside it: for its holder with what they manage, for a clerk at
// the Desk as the customer sees it.
import { useRef, useState } from "react";
import { Access } from "./Access.tsx";
import { Account } from "./Account.tsx";
import { API, named, send } from "./api.ts";
import { BillView, documentUrl } from "./Bill.tsx";
import { useLoad } from "./load.ts";
import { Settings } from "./Settings.tsx";
import type { BillAnswer, Overview, Reserved, SigninState } from "./types.ts";
import { Failure, Loading } from "./ui.tsx";

/** The recompute module, next to the page. */
const WASM = `${import.meta.env.BASE_URL}konto_wasm.wasm`;

/** One account with its bill beside it, and for the holder what they manage. */
export function AccountView({
  creditor,
  account,
  holder,
  signin,
  clerk = false,
  heading,
}: {
  creditor: string | null;
  account: string;
  holder: boolean;
  signin?: SigninState;
  /** At the Desk: kept payments may be released, payments taken back. */
  clerk?: boolean;
  /** The account's heading, when it is not the customer's own „Ihr Konto …“. */
  heading?: string;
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

  async function release(kept: Reserved) {
    await send(
      named(`${API}/payments/${encodeURIComponent(kept.payment)}/release`, creditor),
      "POST",
      {},
    );
    overview.reload();
  }

  async function takeBack(payment: string, reason: string) {
    await send(named(`${API}/payments/${encodeURIComponent(payment)}/return`, creditor), "POST", {
      reason,
    });
    overview.reload();
  }

  function open(n: string) {
    setPicked(n);
    billRef.current?.focus({ preventScroll: true });
    billRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
  }

  return (
    <>
      <div className="grid items-start gap-10 lg:grid-cols-[5fr_6fr]">
        <Account
          overview={overview.loaded}
          onOpen={open}
          {...(heading ? { heading } : {})}
          {...(clerk ? { onRelease: release, onTakeBack: takeBack } : {})}
        />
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
