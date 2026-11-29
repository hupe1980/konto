// The browser's passkey dialog for kontod's ceremonies.
import { API, send } from "./api.ts";
import type { Me } from "./types.ts";

/** Whether this browser can use passkeys with JSON options. */
export const passkeys = (): boolean =>
  typeof PublicKeyCredential === "function" &&
  typeof PublicKeyCredential.parseCreationOptionsFromJSON === "function";

type Start = { ceremony: string; options: { publicKey: unknown } };

/** Start a ceremony, let the browser answer it, finish it; a cancel reads as „abgebrochen“. */
async function ceremony(
  start: () => Promise<Start>,
  finish: (body: unknown) => Promise<Me>,
  create: boolean,
): Promise<Me> {
  const { ceremony: id, options } = await start();
  let credential: Credential | null;
  try {
    credential = create
      ? await navigator.credentials.create({
          publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(
            options.publicKey as PublicKeyCredentialCreationOptionsJSON,
          ),
        })
      : await navigator.credentials.get({
          publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(
            options.publicKey as PublicKeyCredentialRequestOptionsJSON,
          ),
        });
  } catch (error) {
    const name = error instanceof DOMException ? error.name : "";
    if (name === "NotAllowedError" || name === "AbortError")
      throw new Error("Anmeldung abgebrochen.");
    if (name === "InvalidStateError")
      throw new Error("Auf diesem Gerät ist für dieses Konto schon ein Passkey eingerichtet.");
    throw error;
  }
  if (!(credential instanceof PublicKeyCredential)) throw new Error("Anmeldung abgebrochen.");
  return finish({ ceremony: id, credential: credential.toJSON() });
}

/** Sign in with a passkey the device holds: no name, no number. */
export const signIn = (): Promise<Me> =>
  ceremony(
    () => send<Start>(`${API}/signin`, "POST"),
    (body) => send<Me>(`${API}/signin/finish`, "POST", body),
    false,
  );

/** Set up a passkey with an invitation code. */
export const setUp = (invitation: string): Promise<Me> =>
  ceremony(
    () => send<Start>(`${API}/signin/register`, "POST", { invitation }),
    (body) => send<Me>(`${API}/signin/register/finish`, "POST", body),
    true,
  );
