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
