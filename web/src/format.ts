// German money and dates from konto's decimal strings: formatted here, never computed.

const EUR = new Intl.NumberFormat("de-DE", { style: "currency", currency: "EUR" });

/** `-160.00` → `−160,00 €`, with a true minus sign as on the bill; `signed` adds `+`. */
export function formatMoney(value: string, signed = false): string {
  const number = Number(value);
  const text = EUR.format(Math.abs(number));
  if (number < 0) return `−${text}`;
  if (signed && number > 0) return `+${text}`;
  return text;
}

/** A decimal string without its sign. */
export const abs = (value: string): string => value.replace(/^-/, "");

/** A decimal string with its sign turned: no float touches money. */
export const negate = (value: string): string => (value.startsWith("-") ? abs(value) : `-${value}`);

/** `2027-02-17` → `17.02.2027`, without time zones. */
export function formatDate(iso: string): string {
  const [y, m, d] = iso.slice(0, 10).split("-");
  return `${d}.${m}.${y}`;
}

/** The last day of a half-open period: `2027-02-01` → `31.01.2027`. */
export function lastDay(end: string): string {
  const [y = 0, m = 1, d = 1] = end.split("-").map(Number);
  return formatDate(new Date(Date.UTC(y, m - 1, d - 1)).toISOString());
}

/** A server sentence with each amount kept beside its `€`. */
export const prose = (text: string): string => text.replace(/ €/g, " €");

/** A local date as `YYYY-MM-DD`, `days` from today. */
export function isoDay(days: number): string {
  const d = new Date();
  d.setDate(d.getDate() + days);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const UNITS: Record<string, string> = { KWH: "kWh", MTQ: "m³", HUR: "h", MIN: "min" };

/** The reader's name of a UN/ECE unit. */
export const unitLabel = (code: string): string => UNITS[code] ?? code;

const QUANTITIES = new Map<number, Intl.NumberFormat>();

/** `-0.0125` → `−0,0125`: every decimal kept, or rounded to `digits`. `format` reads the
 * string itself, so no digit passes through a float. */
export function formatQuantity(value: string, digits?: number): string {
  const places = digits ?? value.split(".")[1]?.length ?? 0;
  let format = QUANTITIES.get(places);
  if (!format) {
    format = new Intl.NumberFormat("de-DE", {
      minimumFractionDigits: places,
      maximumFractionDigits: places,
      signDisplay: "negative", // no „−0“
    });
    QUANTITIES.set(places, format);
  }
  return format.format(value as `${number}`).replace("-", "−");
}
