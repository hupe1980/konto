import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Accounts } from "./Accounts.tsx";
import { BillView } from "./Bill.tsx";
import { Settings } from "./Settings.tsx";
import { Signin } from "./Signin.tsx";
import type { BillAnswer, Me, Settings as SettingsData } from "./types.ts";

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

const answer = (seller: string, description: string): BillAnswer => ({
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
  it("shows what is to pay first, and every server text as text", () => {
    const { container } = render(
      <BillView answer={answer(MARKUP, MARKUP)} sources={{ pdf: "p", xml: "x", wasm: "w" }} />,
    );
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
      { number: { series: "R-2026", sequence: 12 }, issue_date: "2026-12-31" },
    ];
    const { container } = render(
      <BillView answer={corrected} sources={{ pdf: "p", xml: "x", wasm: "w" }} />,
    );
    expect(container.textContent).toContain("Korrigiert Rechnung R-2026-000012 vom 31.12.2026.");
  });

  it("titles a statement of charges not subject to VAT, without VAT lines", () => {
    const fee = answer("Stadtwerke", "Mahngebühr");
    const charge = fee.bill.request.charges[0];
    if (charge) charge.vat = { category: "out_of_scope" };
    const { container } = render(
      <BillView answer={fee} sources={{ pdf: "p", xml: "x", wasm: "w" }} />,
    );
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe(
      "Aufstellung nicht steuerbarer Beträge R-2027-000001",
    );
    expect(container.textContent).toContain("Nicht umsatzsteuerbar");
    expect(container.textContent).not.toContain("Umsatzsteuer18");
    expect(screen.queryByText("Rechnungsbetrag")).toBeNull();
  });
});

describe("the accounts of every company", () => {
  const me: Me = {
    person: "p",
    name: "Erika",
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
});

describe("payment and delivery", () => {
  const settings: SettingsData = {
    holder: "Erika Muster",
    payment: { method: "transfer" },
    delivery: { channel: "post", address: "Musterweg 1" },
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
});
