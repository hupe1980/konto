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
