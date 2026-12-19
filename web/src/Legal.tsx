// The operator's legal texts at the foot of every screen: imprint [DDG § 5], privacy notice
// [DSGVO Art. 13] and accessibility statement [BFSG § 14, Anlage 3], as the operator wrote
// them. A text the operator has not given is left out rather than invented. The text stays
// text: only `https://` addresses and e-mail addresses become links.
import { useRef, useState } from "react";
import { API } from "./api.ts";
import { useLoad } from "./load.ts";
import type { LegalTexts } from "./types.ts";
import { Button } from "./ui.tsx";

type Which = "imprint" | "privacy" | "accessibility";

const TITLES: Record<Which, string> = {
  imprint: "Impressum",
  privacy: "Datenschutz",
  accessibility: "Barrierefreiheit",
};

export function Legal() {
  const { loaded } = useLoad<LegalTexts>(`${API}/legal`);
  const dialog = useRef<HTMLDialogElement>(null);
  const [shown, setShown] = useState<Which | null>(null);
  if (loaded.state !== "done") return null;
  const texts = loaded.data;
  const present = (Object.keys(TITLES) as Which[]).filter((w) => texts[w]);
  if (present.length === 0) return null;

  function open(which: Which) {
    setShown(which);
    const d = dialog.current;
    if (d && !d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else d.setAttribute("open", "");
    }
  }

  return (
    <footer className="border-t border-separator">
      <nav
        aria-labelledby="legal-title"
        className="mx-auto flex max-w-6xl flex-wrap gap-x-6 gap-y-2 px-4 py-6 text-sm sm:px-6"
      >
        <h2 id="legal-title" className="sr-only">
          Rechtliches
        </h2>
        {present.map((which) => (
          <Button key={which} variant="link" onClick={() => open(which)}>
            {TITLES[which]}
          </Button>
        ))}
      </nav>
      <dialog
        ref={dialog}
        aria-labelledby="legal-dialog-title"
        onClose={() => setShown(null)}
        className="m-auto max-h-[85vh] w-[min(40rem,calc(100vw-2rem))] rounded-panel border border-separator bg-surface-raised p-6 text-text backdrop:bg-material"
      >
        {shown && (
          <div className="grid gap-4">
            <h2 id="legal-dialog-title" className="text-title2 font-semibold">
              {TITLES[shown]}
            </h2>
            <p className="whitespace-pre-line">{linked(texts[shown] ?? "")}</p>
            {shown === "accessibility" && (
              <p>
                Zuständige Marktüberwachungsbehörde:{" "}
                <a className="text-accent underline underline-offset-4" href={texts.authority.url}>
                  {texts.authority.name}
                </a>
              </p>
            )}
            <Button
              variant="secondary"
              className="justify-self-start"
              onClick={() => dialog.current?.close()}
            >
              Schließen
            </Button>
          </div>
        )}
      </dialog>
    </footer>
  );
}

/** An https address, a mailto address, or a bare e-mail address. */
const LINK = /(https:\/\/[^\s<>"]+[^\s<>".,;:!?)]|mailto:[^\s<>"]+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+)/g;

/** `text` with its addresses as links, everything else as text. */
export function linked(text: string) {
  let at = 0;
  return text.split(LINK).map((part, n) => {
    const start = at;
    at += part.length;
    // The split keeps each match at an odd position.
    if (n % 2 === 0) return part;
    const href =
      part.startsWith("https://") || part.startsWith("mailto:") ? part : `mailto:${part}`;
    return (
      <a key={start} className="text-accent underline underline-offset-4" href={href}>
        {part.replace(/^mailto:/, "")}
      </a>
    );
  });
}
