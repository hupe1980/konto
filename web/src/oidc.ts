// Sign-in with the operator's own customer login: kontod is the provider's client, the
// browser only goes there and comes back. The refusal of a return arrives in the fragment.
import { API, send } from "./api.ts";

/** Which ways of signing in kontod offers. */
export type Methods = { methods: string[]; oidc: { name: string } | null };

/** Go to the provider: to sign in, to connect the login with an invitation code, or to
 *  confirm a change with a fresh login. The browser comes back to this page. */
export async function viaProvider(options: { invitation?: string; fresh?: boolean } = {}) {
  const { url } = await send<{ url: string }>(`${API}/signin/oidc`, "POST", {
    ...options,
    path: `${location.pathname}${location.search}`,
  });
  location.assign(url);
}

const MESSAGES: Record<string, string> = {
  signin_failed: "Die Anmeldung ist fehlgeschlagen. Bitte versuchen Sie es erneut.",
  signin_cancelled: "Anmeldung abgebrochen.",
  signin_unlinked:
    "Ihr Login ist noch mit keinem Kundenkonto verbunden. Geben Sie einmalig den Einladungscode aus Ihrem Brief oder Ihrer E-Mail ein.",
  invitation_invalid: "Der Einladungscode ist ungültig, schon verwendet oder abgelaufen.",
};

/** The refusal a return from the provider carries, taken out of the address bar at once:
 *  its code and the German message. */
export function returned(): { code: string; message: string } | null {
  const params = new URLSearchParams(location.hash.slice(1));
  const code = params.get("signin_error");
  if (code === null) return null;
  params.delete("signin_error");
  history.replaceState(
    null,
    "",
    `${location.pathname}${location.search}${params.size ? `#${params}` : ""}`,
  );
  return { code, message: MESSAGES[code] ?? MESSAGES.signin_failed ?? "" };
}

/** Whether a session may change payment or delivery without confirming first. */
export const confirmed = (signin: { method: string; confirmed_until: string | null }): boolean =>
  signin.method !== "oidc" ||
  (signin.confirmed_until !== null && Date.parse(signin.confirmed_until) > Date.now());
