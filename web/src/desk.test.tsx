import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Desk } from "./Desk.tsx";
import { Portal } from "./Portal.tsx";
import type { Me, Work } from "./types.ts";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  history.replaceState(null, "", "/");
});

type Call = { method: string; path: string; search: string; body: unknown };

/** kontod answering `answers["METHOD /path"]`; every call is kept. */
function kontod(answers: Record<string, unknown>): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init: RequestInit = {}) => {
      const u = new URL(url, "http://localhost");
      const method = init.method ?? "GET";
      calls.push({
        method,
        path: u.pathname,
        search: u.search,
        body: init.body ? JSON.parse(String(init.body)) : undefined,
      });
      const key = `${method} ${u.pathname}`;
      return new Response(JSON.stringify(answers[key] ?? {}), {
        status: key in answers ? 200 : 404,
        headers: { "Content-Type": "application/json" },
      });
    }),
  );
  return calls;
}

const SW = { creditor: "sw", company: "Stadtwerke Musterstadt GmbH" };
const anna: Me = {
  person: "p-anna",
  name: "Anna Beispiel",
  signin: { method: "passkey", confirmed_until: null },
  accounts: [],
  staff: [SW],
  working_at: SW,
};

const work: Work[] = [
  {
    kind: "return",
    id: "DD-1-0001",
    account: "VK-1",
    since: "2027-03-05",
    since_de: "05.03.2027",
    sentence:
      "Die Lastschrift über 173,44 € kam am 05.03.2027 zurück: Deckung unzureichend (AM04).",
    amount: "176.44",
    action: "settle",
  },
  {
    kind: "bank_line",
    id: "L-1",
    account: null,
    since: "2027-03-04",
    since_de: "04.03.2027",
    sentence: "Eingang +42,00 € am 04.03.2027 von Max Fremd: keine Regel hat ihn zugeordnet.",
    amount: "42.00",
    action: "assign_or_dismiss",
  },
  {
    kind: "payout_account",
    id: "VK-2",
    account: "VK-2",
    since: "2027-03-06",
    since_de: "06.03.2027",
    sentence: "Auszahlungskonto für Solar Schmidt GbR, am 06.03.2027 von Anna Beispiel erfasst.",
    revision: 1,
    action: "wait",
  },
];

const desk = {
  "GET /v1/worklist": { items: work },
  "GET /v1/staff": { staff: [], invitations: [], ended: [], me: "p-anna" },
};

describe("the Arbeitsplatz", () => {
  it("lists what waits by kind, in order, each with the action that settles it", async () => {
    kontod(desk);
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    const kinds = await screen.findAllByRole("heading", { level: 3 });
    expect(kinds.map((h) => h.textContent)).toEqual([
      "Rücklastschrift",
      "Zahlung ohne Zuordnung",
      "Auszahlungskonto prüfen",
    ]);
    // A count per kind that filters the list; a kind with nothing waiting cannot be chosen.
    const delivery = screen.getByRole("button", { name: /^0\s*Nicht zugestellt$/ });
    expect(delivery.hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /^1\s*Rücklastschriften$/ }));
    expect(screen.getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual([
      "Rücklastschrift",
    ]);
    fireEvent.click(screen.getByRole("button", { name: /^1\s*Rücklastschriften$/ }));
    // Whoever entered a payout account waits for a colleague; nothing to press.
    expect(
      screen.queryByRole("button", { name: /Auszahlungskonto von VK-2 freigeben/ }),
    ).toBeNull();
    expect(screen.getByText(/eine zweite Person gibt frei/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Zuordnen: Eingang/ })).toBeTruthy();
  });

  it("settles an uncertain run only by what the clerk checked at the bank", async () => {
    const run: Work = {
      kind: "transmission",
      id: "DD20270301",
      account: null,
      since: "2027-03-01",
      since_de: "01.03.2027",
      sentence:
        "Lastschriftlauf DD20270301: Übermittlung am 01.03.2027 ungewiss, Auftrag N0A1; erst bei der Bank prüfen, dann als übermittelt melden oder erneut senden.",
      amount: "27.71",
      order_id: "N0A1",
      action: "resolve",
    };
    const calls = kontod({
      ...desk,
      "GET /v1/worklist": { items: [run] },
      "POST /v1/bank/outbox/DD20270301/sent": {},
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    await screen.findByRole("heading", { level: 3, name: "Lauf nicht übermittelt" });
    expect(
      screen.getByRole("button", { name: "Lauf DD20270301 erneut an die Bank senden" }),
    ).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Lauf DD20270301: Die Bank hat den Auftrag" }),
    );
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")?.body).toEqual({
        order_id: "N0A1",
        reason: "Bei der Bank geprüft",
      }),
    );
  });

  it("says when nothing waits", async () => {
    kontod({ ...desk, "GET /v1/worklist": { items: [] } });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    await screen.findByText("Alles erledigt");
  });

  it("finds as one types, from the second character, and opens the account on Enter", async () => {
    const calls = kontod({
      ...desk,
      "GET /v1/search": {
        results: [
          {
            account: "VK-1",
            name: "Erika Müller",
            matched: "name",
            open: "176.44",
            open_de: "Offen 176,44 €",
            due_de: "17.03.2027",
          },
        ],
        more: false,
      },
      "GET /v1/accounts/VK-1/overview": {
        account: "VK-1",
        open: {
          amount: "0.00",
          text_de: "Ausgeglichen",
          due: null,
          hint_de: "",
          reserved: [],
          debit: null,
          returned: null,
          notice: null,
        },
        last_bill: null,
        timeline: [],
      },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    const field = screen.getByRole("searchbox", { name: /^Konto finden/ });
    fireEvent.change(field, { target: { value: "m" } });
    expect(screen.getByText("Noch ein Zeichen, dann wird gesucht.")).toBeTruthy();
    fireEvent.change(field, { target: { value: "mül" } });
    await screen.findByText("1 Konto gefunden.");
    const searched = calls.filter((c) => c.path === "/v1/search");
    expect(searched).toHaveLength(1);
    expect(new URLSearchParams(searched[0]?.search).get("q")).toBe("mül");
    expect(new URLSearchParams(searched[0]?.search).get("creditor")).toBe("sw");
    fireEvent.submit(field.closest("form") as HTMLFormElement);
    await screen.findByRole("heading", { name: "Konto VK-1" });
    expect(screen.getByRole("button", { name: "Einladungscode erzeugen" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: /Arbeitsliste/ })).toBeNull();
  });

  it("shows who the bills go to, who said so and the change ahead", async () => {
    const buyer = {
      name: "Erika Mustermann",
      address: {
        lines: ["Musterstraße 4"],
        post_code: "12345",
        city: "Musterstadt",
        country: "DE",
      },
      electronic_address: "erika@example.org",
    };
    const at = "GET /v1/accounts/VK-1/holder";
    history.replaceState(null, "", "#konto=VK-1");
    const calls = kontod({
      ...desk,
      [at]: {
        buyer,
        delivery: "email",
        stated_by: { holder: "mako:holder/H-1", valid_from_de: "01.12.2026" },
        next: {
          valid_from_de: "01.03.2027",
          buyer: { ...buyer, address: { ...buyer.address, lines: ["Neue Gasse 9"] } },
        },
      },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    let card = await screen.findByRole("region", { name: "Rechnungsempfänger" });
    expect(within(card).getByText("erika@example.org")).toBeTruthy();
    expect(within(card).getByText("mako:holder/H-1")).toBeTruthy();
    expect(within(card).getByRole("heading", { name: "Ab 01.03.2027" })).toBeTruthy();
    expect(within(card).getByText("Neue Gasse 9")).toBeTruthy();
    expect(calls.find((c) => c.path.endsWith("/holder"))?.search).toBe("?creditor=sw");
    cleanup();

    // A business over PEPPOL.
    kontod({
      ...desk,
      [at]: {
        buyer: { ...buyer, peppol_id: "0088:4012345000009" },
        delivery: "peppol",
        stated_by: null,
        next: null,
      },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    card = await screen.findByRole("region", { name: "Rechnungsempfänger" });
    expect(within(card).getByText("0088:4012345000009")).toBeTruthy();
    cleanup();

    // A clerk entered it: by post, and nobody else to ask.
    kontod({ ...desk, [at]: { buyer, delivery: "post", stated_by: null, next: null } });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    card = await screen.findByRole("region", { name: "Rechnungsempfänger" });
    expect(within(card).getByText("Rechnungen per Post")).toBeTruthy();
    expect(within(card).getByText("Von Hand erfasst")).toBeTruthy();
  });

  it("shows what no bill has taken yet, and says when everything is billed", async () => {
    const overview = {
      account: "VK-1",
      open: {
        amount: "0.00",
        text_de: "Ausgeglichen",
        hint_de: "",
        reserved: [],
        returned: null,
        notice: null,
      },
      last_bill: null,
      timeline: [
        {
          date: "2027-02-03",
          kind: "receivable",
          text_de: "Rechnung TK-2027-000001, gesondert zugestellt",
          amount: "40.00",
          balance: "40.00",
          reference: "TK-2027-000001",
        },
      ],
    };
    const lines = [
      {
        charge: "c-1",
        contract: "telco:vertrag/1",
        description: "Glasfaser 500, Februar",
        start: "2027-02-01",
        end: "2027-03-01",
        net: "33.61",
      },
    ];
    const at = "GET /v1/accounts/VK-1/charges";
    const answers = { ...desk, "GET /v1/accounts/VK-1/overview": overview };
    history.replaceState(null, "", "#konto=VK-1");
    const calls = kontod({ ...answers, [at]: { lines, net: "33.61" } });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    const card = await screen.findByRole("region", { name: "Noch nicht abgerechnet" });
    expect(within(card).getByText("Glasfaser 500, Februar")).toBeTruthy();
    expect(within(card).getByText("01.02.2027 bis 28.02.2027")).toBeTruthy();
    expect(within(card).getAllByText(/33,61/)).toHaveLength(2);
    expect(calls.find((c) => c.path.endsWith("/charges"))?.search).toBe("?creditor=sw");
    // An invoice another system sealed is a line of the Verlauf without a bill to open.
    expect(await screen.findByText(/^Rechnung TK-2027-000001, gesondert/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /TK-2027-000001/ })).toBeNull();
    cleanup();

    kontod({ ...answers, [at]: { lines: [], net: "0" } });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    await screen.findByText("Alles, was geliefert wurde, steht auf einer Rechnung.");
  });

  it("assigns a payment after a search that starts from its payer, and a confirmation", async () => {
    const calls = kontod({
      ...desk,
      "GET /v1/worklist": {
        items: work.map((w) => (w.id === "L-1" ? { ...w, name: "Max Fremd" } : w)),
      },
      "GET /v1/search": {
        results: [
          {
            account: "VK-7",
            name: "Max Fremd",
            matched: "name",
            open: "0.00",
            open_de: "Ausgeglichen",
          },
        ],
        more: false,
      },
      "POST /v1/bank/lines/L-1/assign": { id: "L-1", state: "booked" },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Zuordnen: Eingang/ }));
    const field = screen.getByRole("searchbox", { name: "Konto für diese Zahlung" });
    expect((field as HTMLInputElement).value).toBe("Max Fremd");
    const card = field.closest("li") as HTMLElement;
    // ↓ walks from the field to the accounts found.
    const result = await within(card).findByRole("button", {
      name: /Max Fremd.*für diese Zahlung wählen/,
    });
    fireEvent.keyDown(field, { key: "ArrowDown" });
    expect(document.activeElement).toBe(result);
    fireEvent.click(result);
    expect(within(card).getByText(/dem Konto/).textContent).toMatch(
      /42,00\s€ dem Konto VK-7 \(Max Fremd\) zuordnen\?/,
    );
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    fireEvent.click(within(card).getByRole("button", { name: "Zuordnen bestätigen" }));
    await screen.findByText("Zahlung dem Konto VK-7 zugeordnet.");
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      path: "/v1/bank/lines/L-1/assign",
      body: { account: "VK-7" },
    });
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/v1/worklist").length).toBeGreaterThan(1),
    );
  });

  it("assigns a payment to one contract of the account", async () => {
    const calls = kontod({
      ...desk,
      "GET /v1/worklist": { items: work.filter((w) => w.id === "L-1") },
      "GET /v1/search": {
        results: [
          { account: "VK-7", name: "Max", matched: "name", open: "0.00", open_de: "Ausgeglichen" },
        ],
        more: false,
      },
      "GET /v1/accounts/VK-7/charges": {
        lines: [],
        net: "0",
        contracts: [{ contract: "telco:vertrag/M-1", title: "Mobilfunk" }],
      },
      "POST /v1/bank/lines/L-1/assign": { id: "L-1", state: "booked" },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Zuordnen: Eingang/ }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Konto für diese Zahlung" }), {
      target: { value: "max" },
    });
    fireEvent.click(await screen.findByRole("button", { name: /für diese Zahlung wählen/ }));
    const choice = await screen.findByRole("combobox", { name: "Zahlung gilt für" });
    expect((choice as HTMLSelectElement).selectedOptions[0]?.textContent).toBe("das ganze Konto");
    fireEvent.change(choice, { target: { value: "telco:vertrag/M-1" } });
    fireEvent.click(screen.getByRole("button", { name: "Zuordnen bestätigen" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")?.body).toEqual({
        account: "VK-7",
        contract: "telco:vertrag/M-1",
      }),
    );
  });

  it("releases a payment kept for one contract, after a confirmation", async () => {
    history.replaceState(null, "", "#konto=VK-1");
    const reserved = [
      {
        payment: "bank-1",
        contract: "telco:vertrag/M-1",
        title: "Mobilfunk",
        amount: "15.01",
        amount_de: "15,01 €",
        on: "2027-01-20",
        on_de: "20.01.2027",
      },
    ];
    const calls = kontod({
      ...desk,
      "GET /v1/accounts/VK-1/overview": {
        account: "VK-1",
        open: { amount: "0.00", text_de: "Ausgeglichen", hint_de: "", reserved },
        last_bill: null,
        timeline: [],
      },
      "POST /v1/payments/bank-1/release": {},
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "15,01 € für Mobilfunk freigeben" }));
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Ja, freigeben" }));
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/v1/accounts/VK-1/overview")).toHaveLength(2),
    );
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      path: "/v1/payments/bank-1/release",
      search: "?creditor=sw",
    });
  });

  it("books money going out as the return of the payment it matches", async () => {
    const line: Work = {
      ...(work.find((w) => w.id === "L-1") as Work),
      id: "L-9",
      sentence: "Ausgang −42,00 € am 06.03.2027 von Max Fremd: keine Regel hat ihn zugeordnet.",
      amount: "-42.00",
      action: "return_or_dismiss",
      returns: [{ payment: "bank-L-1", account: "VK-7", date_de: "04.03.2027" }],
    };
    const calls = kontod({
      ...desk,
      "GET /v1/worklist": { items: [line] },
      "POST /v1/bank/lines/L-9/assign": { id: "L-9", state: "booked" },
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    expect(screen.queryByRole("button", { name: /^Zuordnen/ })).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: /^Als Rückgabe buchen: Ausgang/ }));
    expect(screen.getByText(/04\.03\.2027 auf Konto VK-7/)).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Zahlung bank-L-1 auf Konto VK-7 zurückbuchen" }),
    );
    await screen.findByText("Zahlung bank-L-1 zurückgebucht.");
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      path: "/v1/bank/lines/L-9/assign",
      body: { payment: "bank-L-1" },
    });
  });

  it("takes back a payment from the Verlauf, for a reason", async () => {
    history.replaceState(null, "", "#konto=VK-7");
    const calls = kontod({
      ...desk,
      "GET /v1/accounts/VK-7/overview": {
        account: "VK-7",
        open: { amount: "-42.00", text_de: "Guthaben 42,00 €", hint_de: "", reserved: [] },
        last_bill: null,
        timeline: [
          {
            date: "2027-03-04",
            kind: "payment",
            text_de: "Zahlung, danke",
            amount: "-42.00",
            balance: "-42.00",
            payment: "bank-L-1",
          },
        ],
      },
      "POST /v1/payments/bank-L-1/return": {},
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Zahlung bank-L-1 zurücknehmen" }));
    fireEvent.click(screen.getByRole("button", { name: "Zahlung zurücknehmen" }));
    expect(screen.getByText("Bitte einen Grund angeben.")).toBeTruthy();
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    fireEvent.change(screen.getByRole("combobox", { name: "Grund" }), {
      target: { value: "Falschem Konto zugeordnet" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Zahlung zurücknehmen" }));
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/v1/accounts/VK-7/overview")).toHaveLength(2),
    );
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      path: "/v1/payments/bank-L-1/return",
      search: "?creditor=sw",
      body: { reason: "Falschem Konto zugeordnet" },
    });
  });

  it("offers only to dismiss a line that is no incoming payment", async () => {
    const line = {
      ...work.find((w) => w.id === "L-1"),
      sentence: "Die Bank lehnt eine Zahlung aus dem Lauf DD-1 ab.",
      amount: undefined,
      action: "dismiss",
    };
    kontod({ ...desk, "GET /v1/worklist": { items: [line] } });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    expect(await screen.findByRole("button", { name: /^Verwerfen: Die Bank/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Zuordnen/ })).toBeNull();
  });

  it("marks how long an item has waited", async () => {
    kontod({ ...desk, "GET /v1/worklist": { items: [{ ...work[0], days: 15 }] } });
    const { container } = render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    await screen.findByText("seit 15 Tagen");
    expect(container.querySelector("[data-status=critical]")?.textContent).toBe("seit 15 Tagen");
  });

  it("asks which company first when the person works for several, and switches", async () => {
    const calls = kontod(desk);
    const other = { creditor: "nord", company: "Musterwerke Nord" };
    const named: string[] = [];
    render(
      <Desk
        me={{ ...anna, staff: [SW, other], working_at: null }}
        onMe={() => {}}
        onCompany={(c) => named.push(c)}
      />,
    );
    const ask = { name: "Für welches Unternehmen arbeiten Sie?" };
    expect(screen.getByRole("heading", ask)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Musterwerke Nord" }));
    expect(screen.getByRole("heading", { name: /Arbeitsliste/ })).toBeTruthy();
    expect(named.at(-1)).toBe("Musterwerke Nord");
    await waitFor(() =>
      expect(calls.some((c) => c.path === "/v1/worklist" && c.search === "?creditor=nord")).toBe(
        true,
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Unternehmen wechseln" }));
    expect(screen.getByRole("heading", ask)).toBeTruthy();
  });

  it("joins another company's staff with its invitation", async () => {
    const other = { creditor: "nord", company: "Musterwerke Nord" };
    const calls = kontod({
      ...desk,
      "POST /v1/me/invitations": { ...anna, staff: [SW, other] },
    });
    const now: Me[] = [];
    render(<Desk me={anna} onMe={(me) => now.push(me)} onCompany={() => {}} />);
    fireEvent.click(screen.getByText("Einladung eines weiteren Unternehmens einlösen"));
    fireEvent.change(screen.getByLabelText("Einladungscode"), { target: { value: "ABCD-EFGH" } });
    fireEvent.click(screen.getByRole("button", { name: "Einlösen" }));
    await screen.findByText("Sie arbeiten jetzt auch für Musterwerke Nord.");
    expect(calls.find((c) => c.method === "POST")?.body).toEqual({ invitation: "ABCD-EFGH" });
    expect(now[0]?.staff).toHaveLength(2);
  });

  it("ends a colleague's access only after a second press", async () => {
    const calls = kontod({
      ...desk,
      "GET /v1/staff": {
        staff: [
          {
            grant: "g-anna",
            person: "p-anna",
            name: "Anna Beispiel",
            current: true,
            granted: "2027-03-01T09:00:00Z",
            passkeys: [{ id: "k" }],
            identities: [],
          },
          {
            grant: "g-bert",
            person: "p-bert",
            name: "Bert Beispiel",
            current: true,
            granted: "2027-03-02T09:00:00Z",
            passkeys: [],
            identities: [{ id: "i", issuer: "https://login.example/realms/sw" }],
          },
        ],
        invitations: [],
        ended: [],
        me: "p-anna",
      },
      "DELETE /v1/staff/g-bert": null,
    });
    render(<Desk me={anna} onMe={() => {}} onCompany={() => {}} />);
    await screen.findByText(/Login über login\.example/);
    // Nobody ends their own access from here.
    expect(screen.queryByRole("button", { name: /Zugang von Anna Beispiel/ })).toBeNull();
    fireEvent.click(
      screen.getByRole("button", { name: "Zugang von Bert Beispiel am Arbeitsplatz beenden" }),
    );
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Ja, sofort beenden" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "DELETE")?.path).toBe("/v1/staff/g-bert"),
    );
  });
});

describe("the portal", () => {
  it("shows the Arbeitsplatz to staff only", async () => {
    const erika: Me = { ...anna, name: "Erika Muster", staff: [], working_at: null };
    kontod({ "GET /v1/me": erika });
    render(<Portal />);
    await screen.findByText("Zu Ihrem Zugang gehört gerade kein Konto.");
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Ihr Kundenkonto");
    expect(screen.queryByRole("searchbox")).toBeNull();
    cleanup();

    kontod({ ...desk, "GET /v1/me": anna });
    render(<Portal />);
    // The Desk names its company after it has rendered.
    await screen.findByRole("heading", {
      level: 1,
      name: "Arbeitsplatz · Stadtwerke Musterstadt GmbH",
    });
    expect(screen.getByRole("searchbox")).toBeTruthy();
  });
});
