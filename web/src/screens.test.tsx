import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Accounts } from "./Accounts.tsx";
import { BillView } from "./Bill.tsx";
import type { BillAnswer, Me } from "./types.ts";

afterEach(cleanup);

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
      charges: [{ id: "c1", description, period: { start: "2027-01-01", end: "2027-02-01" } }],
    },
    computed: {
      sections: [
        { key: "strom", net: "97.47", lines: [{ charge: "c1", net: "97.47", correction: false }] },
      ],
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
});

describe("the accounts of every company", () => {
  const me: Me = {
    person: "p",
    name: "Erika",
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
