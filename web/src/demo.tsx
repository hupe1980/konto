// The landing page's bill, in a frame: the sealed example bill, „Rechnung nachrechnen“, and
// a forger's button that raises one line by 10 €. The page tells its parent how tall it is.
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { BillView } from "./Bill.tsx";
import { useLoad } from "./load.ts";
import type { BillAnswer } from "./types.ts";
import { Button, Failure, Loading } from "./ui.tsx";
import "./design/tokens.css";

/** The Arbeitspreis; a bill from kontod has its engine in front, `mako:strom-…`. */
const LINE = "strom-2027-01-arbeit";

/** A decimal string plus 10.00, in cents: never a float. */
export function plusTen(net: string): string {
  const [whole = "0", fraction = ""] = net.split(".");
  const cents = BigInt(whole + fraction.padEnd(2, "0").slice(0, 2)) + 1000n;
  const text = cents.toString().padStart(3, "0");
  return `${text.slice(0, -2)}.${text.slice(-2)}`;
}

/** The bill with one line raised, as a forger would. */
export function forged(answer: BillAnswer): BillAnswer {
  const copy = structuredClone(answer);
  for (const section of copy.bill.computed.sections)
    for (const line of section.lines) if (line.charge.endsWith(LINE)) line.net = plusTen(line.net);
  return copy;
}

function Demo() {
  const files = new URLSearchParams(location.search);
  const at = (name: string, fallback: string) => files.get(name) ?? fallback;
  const { loaded } = useLoad<BillAnswer>(at("bill", "bill.json"));
  const [forge, setForge] = useState(false);

  useEffect(() => {
    // Only the height, to the page that frames this one; it checks the sender.
    const report = () =>
      window.parent.postMessage(
        { konto: "height", height: document.documentElement.scrollHeight },
        "*",
      );
    const observer = new ResizeObserver(report);
    observer.observe(document.documentElement);
    return () => observer.disconnect();
  }, []);

  if (loaded.state === "loading") return <Loading>Rechnung wird geladen …</Loading>;
  if (loaded.state === "failed") return <Failure>{loaded.error.message}</Failure>;
  const answer = forge ? forged(loaded.data) : loaded.data;
  return (
    <main className="grid gap-4 p-4 sm:p-6">
      <div className="flex flex-wrap items-center gap-3">
        <Button variant="secondary" aria-pressed={forge} onClick={() => setForge(!forge)}>
          {forge ? "Restore the original" : "Change one amount"}
        </Button>
        <p role="status" className="text-text-2" lang="en">
          {forge
            ? "The Arbeitspreis line now shows 10,00 € more. Press „Rechnung nachrechnen“."
            : ""}
        </p>
      </div>
      <BillView
        key={String(forge)}
        answer={answer}
        sources={{
          pdf: at("pdf", "rechnung.pdf"),
          xml: at("xml", "rechnung.xml"),
          wasm: at("wasm", "konto_wasm.wasm"),
          evidence: (charge) => `evidence/${encodeURIComponent(charge)}.json`,
        }}
      />
    </main>
  );
}

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Demo />
    </StrictMode>,
  );
}
