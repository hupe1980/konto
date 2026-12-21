// Every part of the portal in every state, on invented data, at `?gallery`. A change to the
// design is reviewed here first, in light, dark and more contrast; the browser check runs axe
// over it in all three. `&theme=light|dark` fixes the colour scheme, as the switch does.
import { type ReactNode, useEffect, useState } from "react";
import { Account } from "./Account.tsx";
import { Accounts, keyOf } from "./Accounts.tsx";
import { Problem } from "./api.ts";
import type { Me, Overview } from "./types.ts";
import {
  Badge,
  Button,
  Card,
  Check,
  Failure,
  Field,
  Figure,
  Label,
  Loading,
  Money,
  More,
  Note,
  Status,
  type Tone,
} from "./ui.tsx";
import { words } from "./words.ts";

type Theme = "system" | "light" | "dark";
const THEMES: [Theme, string][] = [
  ["system", "Wie das System"],
  ["light", "Hell"],
  ["dark", "Dunkel"],
];

const TONES: [Tone, string, string][] = [
  ["critical", "Abgelehnt", "Die Lastschrift wurde abgelehnt: Die IBAN ist nicht gültig."],
  ["soon", "Fällig in 2 Tagen", "Der Abschlag ist am 18.12.2026 fällig."],
  ["done", "Bezahlt", "Stimmt auf den Cent. Nachgerechnet in Ihrem Browser."],
  ["info", "Eingeladen", "Die Einladung wartet darauf, dass Anna Beispiel sie annimmt."],
];

const OVERVIEW: Overview = {
  account: "VK-0000001",
  open: {
    amount: "84.20",
    text_de: "Offen 84,20 €",
    due: "2026-12-18",
    hint_de: "Wird am 18.12.2026 von DE02 … 2051 abgebucht: 84,20 €.",
    reserved: [
      {
        payment: "P-0001",
        contract: "telco:vertrag/M-1",
        title: "Mobilfunk",
        amount: "15.01",
        amount_de: "15,01 €",
        on: "2026-12-10",
        on_de: "10.12.2026",
      },
    ],
    debit: {
      collection: "2026-12-18",
      collection_de: "18.12.2026",
      amount: "84.20",
      amount_de: "84,20 €",
      iban: "DE02 … 2051",
    },
    returned: null,
    notice: { status: "info", text_de: "Wird am 18.12.2026 von DE02 … 2051 abgebucht: 84,20 €." },
  },
  last_bill: {
    number: "R-2026-000042",
    title_de: "Rechnung",
    issue_date: "2026-12-01",
    due_date: "2026-12-18",
    gross: "84.20",
    payable: "84.20",
    change_de: "Der Arbeitspreis ist von 0,312 € auf 0,318 € je kWh gestiegen.",
  },
  timeline: [
    {
      date: "2026-12-01",
      kind: "bill",
      text_de: "Rechnung R-2026-000042",
      amount: "84.20",
      balance: "84.20",
      reference: "R-2026-000042",
    },
    {
      date: "2026-11-15",
      kind: "payment",
      text_de: "Zahlung per Lastschrift",
      amount: "-79.00",
      balance: "0.00",
    },
  ],
};

const RETURNED: Overview = {
  ...OVERVIEW,
  open: {
    amount: "87.20",
    text_de: "Offen 87,20 €",
    due: "2026-12-18",
    hint_de: "fällig am 18.12.2026",
    reserved: [],
    debit: null,
    returned: {
      debit: "DD-0001",
      on: "2026-12-18",
      on_de: "18.12.2026",
      reason: "AM04",
      reason_de: "Deckung unzureichend (AM04)",
      fee: "3.00",
      fee_de: "3,00 €",
      transfer: {
        iban: "DE89 3704 0044 0532 0130 00",
        name: "Stadtwerke Beispielstadt",
        reference: "VK-0000001",
      },
    },
    notice: {
      status: "critical",
      text_de:
        "Die Lastschrift kam am 18.12.2026 zurück: Deckung unzureichend. Die Bank berechnet dafür 3,00 €. Bitte überweisen Sie 87,20 € an Stadtwerke Beispielstadt auf DE89 3704 0044 0532 0130 00, Verwendungszweck VK-0000001.",
    },
  },
};

const EMPTY: Overview = {
  account: "VK-0000002",
  open: {
    amount: "0.00",
    text_de: "Ausgeglichen",
    due: null,
    hint_de: "Es ist nichts offen.",
    reserved: [],
    debit: null,
    returned: null,
    notice: null,
  },
  last_bill: null,
  timeline: [],
};

const open = (amount: string) => ({
  amount,
  text_de: "",
  due: null,
  hint_de: "",
  reserved: [],
  debit: null,
  returned: null,
  notice: null,
});
const ME: Me = {
  person: "p-1",
  name: "Erika Beispiel",
  staff: [],
  working_at: null,
  signin: { method: "passkey", confirmed_until: null },
  accounts: [
    {
      creditor: "stadtwerke",
      company: "Stadtwerke Beispielstadt",
      account: "VK-0000001",
      kind: "holder",
      ends: null,
      ends_de: null,
      open: open("84.20"),
      payment_de: "Lastschrift",
    },
    {
      creditor: "stadtwerke",
      company: "Stadtwerke Beispielstadt",
      account: "VK-0000002",
      kind: "delegate",
      ends: "2027-03-31",
      ends_de: "31.03.2027",
      open: open("-12.50"),
      payment_de: "Überweisung",
    },
  ],
};

const nothing = () => undefined;

function Example({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="grid content-start gap-2">
      <p className="text-sm text-text-2">{name}</p>
      <div>{children}</div>
    </div>
  );
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid gap-4 border-t border-separator pt-6">
      <h2 className="text-title1 font-semibold">{title}</h2>
      <div className="grid gap-6 md:grid-cols-2">{children}</div>
    </section>
  );
}

export default function Gallery() {
  const [theme, setTheme] = useState<Theme>(() => {
    const asked = new URLSearchParams(location.search).get("theme");
    return asked === "light" || asked === "dark" ? asked : "system";
  });
  useEffect(() => {
    const root = document.documentElement;
    if (theme === "system") delete root.dataset.theme;
    else root.dataset.theme = theme;
    const url = new URL(location.href);
    if (theme === "system") url.searchParams.delete("theme");
    else url.searchParams.set("theme", theme);
    history.replaceState(null, "", url);
  }, [theme]);
  const [agree, setAgree] = useState(false);

  return (
    <div className="min-h-full">
      <header className="material sticky top-0 z-10 border-b border-separator">
        <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-6">
          <h1 className="text-title2 font-semibold">Galerie des Kundenportals</h1>
          <fieldset className="flex flex-wrap gap-3">
            <legend className="sr-only">{words.theme}</legend>
            {THEMES.map(([value, label]) => (
              <label key={value} className="flex items-center gap-1">
                <input
                  type="radio"
                  name="theme"
                  value={value}
                  checked={theme === value}
                  onChange={() => setTheme(value)}
                  className="accent-accent"
                />
                {label}
              </label>
            ))}
          </fieldset>
        </div>
      </header>
      <main className="mx-auto grid max-w-6xl gap-10 px-4 py-6 sm:px-6">
        <p className="measure text-text-2">
          Jedes Teil des Portals in jedem Zustand, mit erfundenen Daten.
        </p>

        <Part title="Zustände">
          {TONES.map(([tone, word, sentence]) => (
            <Example key={tone} name={tone}>
              <div className="grid justify-items-start gap-2">
                <Badge tone={tone}>{word}</Badge>
                <Note tone={tone}>{sentence}</Note>
              </div>
            </Example>
          ))}
          <Example name="Ohne Zustandswort">
            <Status>Wird nachgerechnet …</Status>
          </Example>
          <Example name="Teilweise">
            <Status>
              Nicht vollständig nachgerechnet. Die Einzelwerte zu „Solarstrom“ fehlen noch.
            </Status>
          </Example>
          <Example name="Laden">
            <Loading>Wird geladen …</Loading>
          </Example>
          <Example name="Fehler">
            <Failure>
              Die Rechnung ist gerade nicht erreichbar, weil der Server nicht antwortet. Laden Sie
              die Seite in einer Minute neu.
            </Failure>
          </Example>
        </Part>

        <Part title="Bausteine">
          <Example name="Karte, zu zahlen">
            <Card owed>
              <Label>Zu zahlen</Label>
              <Figure>
                <Money value="84.20" />
              </Figure>
              <p>fällig am 18.12.2026</p>
            </Card>
          </Example>
          <Example name="Karte">
            <Card>
              <Label>Ihr Guthaben</Label>
              <Figure>
                <Money value="12.50" />
              </Figure>
              <p>
                Stand <Money value="-12.50" signed />
              </p>
            </Card>
          </Example>
          <Example name="Schaltflächen">
            <div className="flex flex-wrap items-center gap-4">
              <Button>Rechnung nachrechnen</Button>
              <Button variant="secondary">Lastschrift erteilen</Button>
              <Button variant="link">PDF</Button>
              <Button disabled>Wird gesendet …</Button>
            </div>
          </Example>
          <Example name="Eingabe und Zustimmung">
            <div className="grid max-w-md gap-3">
              <Field label="IBAN" defaultValue="DE02 1203 0000 0000 2020 51" />
              <Check
                label="Ich erteile dieses SEPA-Lastschriftmandat."
                checked={agree}
                onChange={(e) => setAgree(e.target.checked)}
              />
            </div>
          </Example>
          <Example name="Aufklappbar">
            <More summary="Zahlungsweg ändern">
              <p>Hier steht das Formular, das nicht die Hauptsache der Seite ist.</p>
            </More>
          </Example>
        </Part>

        <Part title="Konto">
          <Example name="Gefüllt">
            <Account overview={{ state: "done", data: OVERVIEW }} onOpen={nothing} />
          </Example>
          <Example name="Lastschrift zurück">
            <Account overview={{ state: "done", data: RETURNED }} onOpen={nothing} />
          </Example>
          <Example name="Leer">
            <Account overview={{ state: "done", data: EMPTY }} onOpen={nothing} />
          </Example>
          <Example name="Laden">
            <Account overview={{ state: "loading" }} onOpen={nothing} />
          </Example>
          <Example name="Fehler">
            <Account
              overview={{
                state: "failed",
                error: new Problem(
                  "Das Konto ist gerade nicht erreichbar. Versuchen Sie es in einer Minute erneut.",
                  503,
                  "",
                ),
              }}
              onOpen={nothing}
            />
          </Example>
        </Part>

        <Accounts
          me={ME}
          chosen={keyOf({ creditor: "stadtwerke", account: "VK-0000001" })}
          onChoose={nothing}
          onMe={nothing}
        />
      </main>
    </div>
  );
}
