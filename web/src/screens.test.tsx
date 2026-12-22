import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Accounts } from "./Accounts.tsx";
import { BillView } from "./Bill.tsx";
import { Legal, linked } from "./Legal.tsx";
import { explain, recompute } from "./recompute.ts";
import { Settings } from "./Settings.tsx";
import { Signin } from "./Signin.tsx";
import type { BillAnswer, Explanation, Me, Settings as SettingsData } from "./types.ts";

// The module itself is checked by its own tests and, in a browser, by e2e/portal.ts.
vi.mock("./recompute.ts", () => ({ recompute: vi.fn(), explain: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  history.replaceState(null, "", "/");
});

/** kontod answering `answers[path]` as JSON. */
function kontod(answers: Record<string, unknown>) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string) => {
      const path = new URL(url, "http://localhost").pathname;
      return new Response(JSON.stringify(answers[path] ?? {}), {
        status: path in answers ? 200 : 404,
        headers: { "Content-Type": "application/json" },
      });
    }),
  );
}

/** A browser that can use passkeys with JSON options. */
function withPasskeys() {
  vi.stubGlobal(
    "PublicKeyCredential",
    Object.assign(() => {}, {
      parseCreationOptionsFromJSON: () => ({}),
      parseRequestOptionsFromJSON: () => ({}),
    }),
  );
}

const provider = { methods: ["oidc", "passkey"], oidc: { name: "Stadtwerke-Login" } };

describe("signing in", () => {
  it("offers the operator's login first and the passkey second", async () => {
    withPasskeys();
    kontod({ "/v1/signin": provider });
    render(<Signin onSignedIn={() => {}} />);
    const first = await screen.findByRole("button", { name: "Weiter mit Stadtwerke-Login" });
    const buttons = screen.getAllByRole("button").map((b) => b.textContent);
    expect(buttons.slice(0, 2)).toEqual(["Weiter mit Stadtwerke-Login", "Mit Passkey anmelden"]);
    // The focus is set by an effect after the commit that rendered the button.
    await waitFor(() => expect(document.activeElement).toBe(first));
    expect(buttons).toContain("Mit Stadtwerke-Login verbinden");
  });

  it("offers the login alone where the browser has no passkeys", async () => {
    kontod({ "/v1/signin": provider });
    render(<Signin onSignedIn={() => {}} />);
    await screen.findByRole("button", { name: "Weiter mit Stadtwerke-Login" });
    expect(screen.queryByRole("button", { name: "Mit Passkey anmelden" })).toBeNull();
    expect(screen.queryByText(/unterstützt keine Passkeys/)).toBeNull();
  });

  it("shows a refused return in German, asks for the code and clears the address", async () => {
    history.replaceState(null, "", "/portal/#signin_error=signin_unlinked");
    kontod({ "/v1/signin": provider });
    render(<Signin onSignedIn={() => {}} />);
    const status = await screen.findByText(/noch mit keinem Kundenkonto verbunden/);
    expect(status).toBeTruthy();
    expect(location.hash).toBe("");
    expect(screen.queryByRole("button", { name: "Weiter mit Stadtwerke-Login" })).toBeNull();
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByLabelText("Einladungscode")),
    );
  });
});

const MARKUP = '<img src=x onerror="window.pwned=1">';

const SOURCES = { pdf: "p", xml: "x", wasm: "w", evidence: (charge: string) => `/e/${charge}` };

const answer = (seller: string, description: string): BillAnswer => ({
  title: "Rechnung",
  evidence: [],
  matches: true,
  message: "Stimmt auf den Cent.",
  bill: {
    status: { kind: "sealed", number: { series: "R-2027", sequence: 1 } },
    digest: "ab".repeat(32),
    request: {
      period: { start: "2027-01-01", end: "2027-02-01" },
      issue_date: "2027-02-03",
      due_date: "2027-02-17",
      seller: { name: seller },
      sections: [{ key: "strom", title: "Strom", blocks: [{ id: "b", text: MARKUP }] }],
      charges: [
        {
          id: "c1",
          description,
          period: { start: "2027-01-01", end: "2027-02-01" },
          vat: { category: "standard" },
        },
      ],
    },
    computed: {
      sections: [
        { key: "strom", net: "97.47", lines: [{ charge: "c1", net: "97.47", correction: false }] },
      ],
      vat_groups: [{ category: "S", rate: "19", base: "97.47", tax: "18.52" }],
      net_total: "97.47",
      vat_total: "18.52",
      gross_total: "115.99",
      prepaid: "88.28",
      payable: "27.71",
    },
  },
});

describe("the bill", () => {
  it("shows an end price beside the net it contains", () => {
    const priced = answer("Telco GmbH", "Mobilfunk");
    const line = priced.bill.computed.sections[0]?.lines[0];
    if (line) Object.assign(line, { net: "33.61", gross: "39.99" });
    render(<BillView answer={priced} sources={SOURCES} />);
    const row = screen.getByRole("row", { name: /Mobilfunk/ });
    expect(row.textContent?.replaceAll("\u00a0", " ")).toMatch(/33,61 €39,99 € inkl\. USt/);
  });

  it("shows what is to pay first, and every server text as text", () => {
    const { container } = render(<BillView answer={answer(MARKUP, MARKUP)} sources={SOURCES} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("Rechnung R-2027-000001");
    expect(container.textContent).toContain("fällig am 17.02.2027");
    expect(container.textContent).toContain("27,71");
    expect(container.textContent).toContain(MARKUP);
    expect(container.querySelector("img")).toBeNull();
    expect(screen.getByRole("table", { name: "Positionen Strom" })).toBeTruthy();
  });

  it("names the bills a correction corrects", () => {
    const corrected = answer("Stadtwerke", "Korrektur Dezember");
    corrected.bill.request.preceding = [
      { number: { series: "R-2026", sequence: 12 }, issue_date: "2026-12-31", charges: ["c0"] },
    ];
    const { container } = render(<BillView answer={corrected} sources={SOURCES} />);
    expect(container.textContent).toContain("Korrigiert Rechnung R-2026-000012 vom 31.12.2026.");
  });

  it("reads a late price as the line reversed and rated anew, and names the e-invoice", () => {
    const repriced = answer("Stadtwerke", "Reststrom Oktober");
    repriced.labels = {
      c1: { tag: "Neu berechnet", note: "0,318 €/kWh statt bisher 0,312 €/kWh" },
    };
    repriced.einvoice = {
      profile: "XRechnung 3.0",
      text: "E-Rechnung nach XRechnung 3.0 (EN 16931), als XML in CII und UBL; in der PDF eingebettet (ZUGFeRD).",
    };
    render(<BillView answer={repriced} sources={SOURCES} />);
    const row = screen.getByRole("rowheader", { name: /Reststrom Oktober/ });
    expect(row.textContent).toContain("Neu berechnet");
    expect(row.textContent).toContain("0,318 €/kWh statt bisher 0,312 €/kWh");
    expect(screen.getByText(/E-Rechnung nach XRechnung 3\.0/)).toBeTruthy();
  });

  it("lists each instalment with the tax in it", () => {
    const paid = answer("Stadtwerke", "Strom");
    paid.bill.request.payments = [
      {
        id: "z1",
        date: "2027-01-15",
        description: "Abschlag Januar",
        amount: "80.00",
        tax: "12.77",
      },
      { id: "z2", date: "2027-01-20", description: "Zahlung", amount: "8.28" },
    ];
    render(<BillView answer={paid} sources={SOURCES} />);
    const totals = screen.getByRole("table", { name: "Summen" }).textContent?.replace(/\s/g, " ");
    expect(totals).toContain(
      "Abschlag Januar, gezahlt am 15.01.2027, darin 12,77 € Umsatzsteuer−80,00 €",
    );
    expect(totals).toContain("Zahlung, gezahlt am 20.01.2027−8,28 €");
  });

  it("shows a Gutschrift from the generator's side", () => {
    const credit = answer("Stadtwerke", "Einspeisung");
    credit.title = "Gutschrift";
    credit.bill.request.self_billing = { payee_iban: "DE02120300000000202051" };
    credit.bill.computed.payable = "-27.71";
    const { container } = render(<BillView answer={credit} sources={SOURCES} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("Gutschrift R-2027-000001");
    expect(container.textContent).toContain("Wir zahlen Ihnen");
    expect(container.textContent).toContain("IBAN-Endung 2051");
    expect(container.textContent).not.toMatch(/Zu zahlen|fällig/);
  });

  it("shows a Gutschrift the generator has to pay as owed", () => {
    const credit = answer("Stadtwerke", "Korrektur Einspeisung");
    credit.title = "Gutschrift";
    credit.bill.request.self_billing = { payee_iban: "DE02120300000000202051" };
    const { container } = render(<BillView answer={credit} sources={SOURCES} />);
    expect(container.textContent).toContain("Zu zahlen");
    expect(container.textContent).toContain("fällig am 17.02.2027");
    expect(container.textContent).not.toMatch(/Wir zahlen|Wir überweisen/);
  });

  it("titles a statement of charges not subject to VAT, without VAT lines", () => {
    const fee = answer("Stadtwerke", "Mahngebühr");
    const charge = fee.bill.request.charges[0];
    if (charge) charge.vat = { category: "out_of_scope" };
    fee.title = "Aufstellung nicht steuerbarer Beträge";
    const { container } = render(<BillView answer={fee} sources={SOURCES} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe(
      "Aufstellung nicht steuerbarer Beträge R-2027-000001",
    );
    expect(container.textContent).toContain("Nicht umsatzsteuerbar");
    expect(container.textContent).not.toContain("Umsatzsteuer18");
    expect(screen.queryByText("Rechnungsbetrag")).toBeNull();
  });
});

/** Two days of the October clock change; texts a producer wrote are hostile on purpose. */
const october: Explanation = {
  quantity: "0.800",
  unit: "KWH",
  intervals: 3,
  step_minutes: 60,
  rule: MARKUP,
  factors: [{ label: MARKUP, unit: "KWH" }],
  correction: false,
  changed: 3,
  days: [
    {
      date: "2026-10-24",
      label: "Sa, 24.10.2026",
      quantity: "0.300",
      intervals: [{ time: "23:00", value: "0.300", factors: ["1.000"] }],
    },
    {
      date: "2026-10-25",
      label: "So, 25.10.2026",
      quantity: "0.500",
      intervals: [
        { time: "02:00 (2A)", value: "0.125", factors: ["0.250"] },
        { time: "02:00 (2B)", value: "0.375", factors: ["0.750"] },
      ],
    },
  ],
  message: "0,8 kWh aus 3 Stunden.",
};

describe("the Herleitung", () => {
  const measured = () => ({ ...answer("Stadtwerke", "Solarstrom"), evidence: ["c1"] });

  it("shows the days as one choice and the chosen day's intervals, all text as text", async () => {
    kontod({ "/e/c1": { document: {} } });
    vi.mocked(explain).mockResolvedValue({ matches: true, message: "", explanation: october });
    const { container } = render(<BillView answer={measured()} sources={SOURCES} />);
    const button = screen.getByRole("button", { name: "Herleitung: Solarstrom" });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(button);
    await screen.findByText("0,8 kWh aus 3 Stunden.");
    expect(button.getAttribute("aria-expanded")).toBe("true");
    const days = screen.getAllByRole("radio");
    expect(days.map((d) => d.getAttribute("aria-label"))).toEqual([
      "Sa, 24.10.2026: 0,300 kWh",
      "So, 25.10.2026: 0,500 kWh",
    ]);
    expect(screen.queryByRole("rowheader", { name: "02:00 (2A)" })).toBeNull();
    if (days[1]) fireEvent.click(days[1]);
    expect(screen.getByRole("rowheader", { name: "02:00 (2A)" })).toBeTruthy();
    expect(screen.getByRole("rowheader", { name: "02:00 (2B)" })).toBeTruthy();
    expect(container.textContent).toContain(MARKUP);
    expect(container.querySelector("img")).toBeNull();
  });

  it("shows a correction as before and now, without a calendar for one day", async () => {
    kontod({ "/e/c1": { document: {} } });
    const corrected: Explanation = {
      ...october,
      correction: true,
      factors: [],
      days: [
        {
          date: "2026-10-25",
          label: "So, 25.10.2026",
          quantity: "-0.060",
          intervals: [{ time: "14:45", value: "0.090", was: "0.150", factors: [] }],
        },
      ],
    };
    vi.mocked(explain).mockResolvedValue({ matches: true, message: "", explanation: corrected });
    render(<BillView answer={measured()} sources={SOURCES} />);
    fireEvent.click(screen.getByRole("button", { name: "Herleitung: Solarstrom" }));
    const table = await screen.findByRole("table", { name: /−0,060 kWh/ });
    expect(table.textContent).toContain("vorher (kWh)jetzt (kWh)");
    expect(table.textContent).toContain("14:450,1500,090");
    expect(screen.queryByRole("radio")).toBeNull();
  });

  it("is part of „Rechnung nachrechnen“, which names the line whose values differ", async () => {
    kontod({ "/e/c1": { document: {} } });
    vi.mocked(recompute).mockResolvedValue({ matches: true, message: "Stimmt auf den Cent." });
    vi.mocked(explain).mockResolvedValue({ matches: false, message: "Die Werte sind andere." });
    render(<BillView answer={measured()} sources={SOURCES} />);
    fireEvent.click(screen.getByRole("button", { name: "Rechnung nachrechnen" }));
    await screen.findByText(/Position „Solarstrom“: Die Werte sind andere\./);
    cleanup();
    vi.mocked(explain).mockResolvedValue({ matches: true, message: "", explanation: october });
    render(<BillView answer={measured()} sources={SOURCES} />);
    fireEvent.click(screen.getByRole("button", { name: "Rechnung nachrechnen" }));
    await screen.findByText(/Stimmt auf den Cent\. Die Einzelwerte hinter 1 Position/);
  });

  it("calls a line it could not load unchecked, not wrong", async () => {
    kontod({});
    vi.mocked(recompute).mockResolvedValue({ matches: true, message: "Stimmt auf den Cent." });
    const { container } = render(<BillView answer={measured()} sources={SOURCES} />);
    fireEvent.click(screen.getByRole("button", { name: "Rechnung nachrechnen" }));
    await screen.findByText(/Nicht vollständig nachgerechnet\. Die Einzelwerte zu „Solarstrom“/);
    expect(container.textContent).not.toMatch(/Nachgerechnet in Ihrem Browser/);
    expect(container.querySelector("[data-status=done], [data-status=critical]")).toBeNull();
  });
});

describe("the accounts of every company", () => {
  const me: Me = {
    person: "p",
    name: "Erika",
    staff: [],
    working_at: null,
    signin: { method: "passkey", confirmed_until: null },
    accounts: [
      {
        creditor: "gf",
        company: MARKUP,
        account: "GF-1",
        kind: "holder",
        ends: null,
        ends_de: null,
        open: {
          amount: "42.83",
          text_de: "Offen 42,83 €",
          due: "2027-01-18",
          hint_de: "fällig am 18.01.2027",
          reserved: [],
          debit: null,
          returned: null,
          notice: {
            status: "critical",
            text_de: "Die Lastschrift kam am 18.01.2027 zurück: Konto erloschen.",
          },
        },
        payment_de: "Per Überweisung auf DE12 …",
      },
      {
        creditor: "sw",
        company: "Stadtwerke Musterstadt GmbH",
        account: "VK-1",
        kind: "delegate",
        ends: "2027-06-30",
        ends_de: "30.06.2027",
        open: {
          amount: "0.00",
          text_de: "Ausgeglichen",
          due: null,
          hint_de: "Sie müssen nichts zahlen.",
          reserved: [],
          debit: null,
          returned: null,
          notice: null,
        },
        payment_de: "Wird per SEPA-Lastschrift eingezogen.",
      },
    ],
  };

  it("groups them by company, marks the chosen one and names it as text", () => {
    const choose = vi.fn();
    const { container } = render(
      <Accounts me={me} chosen="gf/GF-1" onChoose={choose} onMe={() => {}} />,
    );
    expect(screen.getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual([
      MARKUP,
      "Stadtwerke Musterstadt GmbH",
    ]);
    expect(container.querySelector("img")).toBeNull();
    const [first, second] = screen.getAllByRole("button").filter((b) => b.dataset.key);
    expect(first?.getAttribute("aria-pressed")).toBe("true");
    expect(second?.textContent).toContain("geteilt bis 30.06.2027");
    if (second) fireEvent.click(second);
    expect(choose).toHaveBeenCalledWith(me.accounts[1]);
  });

  it("leads an account whose debit came back with the critical note, as text", () => {
    const { container } = render(
      <Accounts me={me} chosen="gf/GF-1" onChoose={() => {}} onMe={() => {}} />,
    );
    const note = container.querySelector("[data-status=critical]");
    expect(note?.textContent).toBe("Die Lastschrift kam am 18.01.2027 zurück: Konto erloschen.");
    expect(container.textContent).not.toContain("fällig am 18.01.2027");
  });
});

describe("payment and delivery", () => {
  const settings: SettingsData = {
    holder: "Erika Muster",
    payment: { method: "transfer", ended: null },
    delivery: { channel: "post", address: "Musterweg 1", electronic_only: false },
    direct_debit_offered: true,
    mandate_text: "Mandat",
  };

  it("asks a customer signed in with the operator's login to confirm before a form opens", async () => {
    kontod({ "/v1/accounts/VK-1/settings": settings });
    const past = new Date(Date.now() - 60_000).toISOString();
    render(
      <Settings creditor="sw" account="VK-1" signin={{ method: "oidc", confirmed_until: past }} />,
    );
    expect(await screen.findByRole("button", { name: "Anmeldung bestätigen" })).toBeTruthy();
    expect(screen.queryByText("Lastschrift einrichten")).toBeNull();
    expect(screen.queryByText("Per E-Mail erhalten")).toBeNull();
  });

  it("opens the forms within the confirmation", async () => {
    kontod({ "/v1/accounts/VK-1/settings": settings });
    const soon = new Date(Date.now() + 600_000).toISOString();
    render(
      <Settings creditor="sw" account="VK-1" signin={{ method: "oidc", confirmed_until: soon }} />,
    );
    expect(await screen.findByText("Lastschrift einrichten")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Anmeldung bestätigen" })).toBeNull();
  });

  it("says why a bank return ended the mandate and opens the form for a new one", async () => {
    const text =
      "Ihr Lastschriftmandat endete am 04.03.2027, weil Ihre Bank „Konto erloschen“ meldete. Bis Sie ein neues Mandat erteilen, zahlen Sie per Überweisung.";
    kontod({
      "/v1/accounts/VK-1/settings": {
        ...settings,
        payment: {
          method: "transfer",
          ended: {
            mandate: "VK-1-01",
            on_de: "04.03.2027",
            reason_de: "Konto erloschen (AC04)",
            text_de: text,
          },
        },
      },
    });
    const { container } = render(<Settings creditor="sw" account="VK-1" />);
    expect(await screen.findByText(text)).toBeTruthy();
    expect(container.querySelector("[data-status=critical]")?.textContent).toBe(text);
    expect(container.querySelector("details")?.open).toBe(true);
  });

  it("offers a business no paper and asks it for no consent", async () => {
    kontod({
      "/v1/accounts/VK-1/settings": {
        ...settings,
        delivery: { channel: "peppol", address: "0088:4012345000009", electronic_only: true },
      },
    });
    render(<Settings creditor="sw" account="VK-1" />);
    expect(await screen.findByText("0088:4012345000009")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Wieder per Post" })).toBeNull();
    expect(screen.queryByLabelText("Ich möchte meine Rechnungen per E-Mail erhalten.")).toBeNull();
  });

  it("sends back the tag it read and, when someone changed it since, shows the new state", async () => {
    const email = {
      ...settings,
      delivery: {
        channel: "email",
        address: "erika@example.org",
        consent_de: "02.11.2026",
        electronic_only: false,
      },
    };
    const sent: (string | null)[] = [];
    let reads = 0;
    vi.stubGlobal(
      "fetch",
      vi.fn(async (_url: string, init: RequestInit = {}) => {
        if (init.method === "PUT") {
          sent.push(new Headers(init.headers).get("If-Match"));
          return new Response(
            JSON.stringify({ type: "urn:konto:refusal:precondition_failed", detail: "geändert" }),
            { status: 412, headers: { "Content-Type": "application/problem+json" } },
          );
        }
        reads += 1;
        return new Response(JSON.stringify(email), {
          headers: { "Content-Type": "application/json", ETag: `"v${reads}"` },
        });
      }),
    );
    render(<Settings creditor="sw" account="VK-1" />);
    fireEvent.click(await screen.findByRole("button", { name: "Wieder per Post" }));
    expect(await screen.findByText(/Inzwischen wurde hier etwas geändert/)).toBeTruthy();
    expect(sent).toEqual(['"v1"']);
    expect(reads).toBe(2);
  });
});

describe("the legal texts", () => {
  const legal = {
    authority: { name: "MLBF", url: "https://www.mlbf-barrierefrei.de/Kontakt/" },
    imprint: "Stadtwerke Musterstadt GmbH\nMusterweg 1",
    privacy: null,
    accessibility: "Diese Seite ist weitgehend barrierefrei.",
  };

  it("links every text the operator gave and leaves out the one it did not", async () => {
    kontod({ "/v1/legal": legal });
    render(<Legal />);
    expect(await screen.findByRole("button", { name: "Impressum" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Datenschutz" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Barrierefreiheit" }));
    expect(await screen.findByText("Diese Seite ist weitgehend barrierefrei.")).toBeTruthy();
    expect(screen.getByRole("link", { name: "MLBF" }).getAttribute("href")).toBe(
      legal.authority.url,
    );
  });

  it("shows nothing without any text", async () => {
    kontod({ "/v1/legal": { ...legal, imprint: null, accessibility: null } });
    const { container } = render(<Legal />);
    await waitFor(() => expect(container.innerHTML).toBe(""));
  });
});

describe("addresses in a legal text", () => {
  it("become links, and nothing else does", () => {
    const { container } = render(
      <p>
        {linked(
          "Schreiben Sie an info@stadtwerke.example oder https://stadtwerke.example/kontakt. <b>nein</b> javascript:alert(1)",
        )}
      </p>,
    );
    const links = [...container.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(links).toEqual(["mailto:info@stadtwerke.example", "https://stadtwerke.example/kontakt"]);
    expect(container.querySelector("b")).toBeNull();
    expect(container.textContent).toContain("javascript:alert(1)");
  });
});
