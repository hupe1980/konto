import { describe, expect, it } from "vitest";
import { forged, plusTen } from "./demo.tsx";
import { abs, formatDate, formatMoney, formatQuantity, lastDay, negate, prose } from "./format.ts";

describe("money and dates", () => {
  it("formats German money with a true minus sign", () => {
    expect(formatMoney("-160.00")).toBe("−160,00 €");
    expect(formatMoney("1234.5", true)).toBe("+1.234,50 €");
    expect(formatMoney("0.00", true)).toBe("0,00 €");
  });
  it("turns signs on the decimal string, never through a float", () => {
    expect(negate("27.71")).toBe("-27.71");
    expect(negate("-0.10")).toBe("0.10");
    expect(abs("-0.30")).toBe("0.30");
    expect(plusTen("97.47")).toBe("107.47");
    expect(plusTen("0.1")).toBe("10.10");
  });
  it("shows a quantity with every decimal and zero without a sign", () => {
    expect(formatQuantity("-0.0125")).toBe("−0,0125");
    expect(formatQuantity("-0.000")).toBe("0,000");
    expect(formatQuantity("-0.04", 1)).toBe("0,0");
  });
  it("writes dates the German way and ends a half-open period a day early", () => {
    expect(formatDate("2027-02-17")).toBe("17.02.2027");
    expect(formatDate("2027-03-15T09:00:00Z")).toBe("15.03.2027");
    expect(lastDay("2027-03-01")).toBe("28.02.2027");
    expect(prose("Offen 42,83 €")).toBe("Offen 42,83 €");
  });
});

describe("the forger", () => {
  it("raises one line and nothing else", () => {
    const line = (charge: string, net: string) => ({ charge, net, correction: false });
    const answer = {
      matches: true,
      message: "",
      bill: {
        computed: {
          sections: [
            {
              key: "strom",
              net: "109.97",
              lines: [line("strom-2027-01-arbeit", "97.47"), line("x", "12.50")],
            },
          ],
        },
      },
    } as unknown as Parameters<typeof forged>[0];
    const lines = forged(answer).bill.computed.sections[0]?.lines;
    expect(lines?.map((l) => l.net)).toEqual(["107.47", "12.50"]);
    expect(answer.bill.computed.sections[0]?.lines[0]?.net).toBe("97.47");
  });
});
