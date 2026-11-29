// The one way the portal talks to kontod: same-origin JSON, the session cookie sent by the
// browser, problem documents turned into errors with their German detail.

/** A refusal or failure from kontod. */
export class Problem extends Error {
  /** The HTTP status. */
  readonly status: number;
  /** konto's refusal code, as `reauth_required`; empty without one. */
  readonly code: string;
  constructor(message: string, status: number, code: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

/** The portal token from `#token=…`, for the read-only mode an operator's backend uses. */
const token = new URLSearchParams(location.hash.slice(1)).get("token");

/** Whether the page reads with a portal token instead of a signed-in customer. */
export const tokenMode = token !== null;

/** kontod's `/v1`, on this origin. */
export const API = "/v1";

/** `path` naming the company, for a person with accounts at several. */
export function named(path: string, creditor?: string | null): string {
  if (!creditor) return path;
  return `${path}${path.includes("?") ? "&" : "?"}creditor=${encodeURIComponent(creditor)}`;
}

/** A raw request with the page's credential. */
export function request(url: string, init: RequestInit = {}): Promise<Response> {
  const headers = new Headers(init.headers);
  if (token) headers.set("Authorization", `Bearer ${token}`);
  return fetch(url, { credentials: "same-origin", ...init, headers });
}

/** A JSON call; anything but 2xx throws a [`Problem`]. */
export async function send<T>(url: string, method = "GET", body?: unknown): Promise<T> {
  const response = await request(url, {
    method,
    headers:
      body === undefined
        ? { Accept: "application/json" }
        : { Accept: "application/json", "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  if (response.status === 204) return null as T;
  const value = await response.json().catch(() => ({}));
  if (!response.ok) {
    const detail = typeof value.detail === "string" ? value.detail : "";
    throw new Problem(
      detail || `Die Anfrage ist fehlgeschlagen (${response.status}).`,
      response.status,
      String(value.type ?? "")
        .split(":")
        .pop() ?? "",
    );
  }
  return value as T;
}

/** The message to show for anything a call threw. */
export const messageOf = (error: unknown): string =>
  error instanceof Error ? error.message : "Etwas ist schiefgegangen.";
