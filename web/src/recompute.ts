// „Rechnung nachrechnen“ and „Herleitung“: konto's own code, compiled to WebAssembly, in the
// browser.
import type { Bill, Explanation } from "./types.ts";

type Exports = {
  memory: WebAssembly.Memory;
  input(length: number): number;
  recompute(): number;
  explain(): number;
  output(): number;
};

const modules = new Map<string, Promise<Exports | null>>();

/** The module at `url`, instantiated once; `null` where the browser cannot. */
function load(url: string): Promise<Exports | null> {
  let module = modules.get(url);
  if (!module) {
    module = (async () => {
      const response = await fetch(url);
      if (!response.ok) throw new Error(String(response.status));
      const { instance } = await WebAssembly.instantiateStreaming(response);
      return instance.exports as unknown as Exports;
    })().catch(() => null);
    modules.set(url, module);
  }
  return module;
}

/** What the recompute says: whether the bill matches, and the first difference in German. */
export type Verdict = { matches: boolean; message: string };

/** Put `question` to one of the module's checks; `null` when no module could run. */
async function ask<T>(
  url: string,
  check: "recompute" | "explain",
  question: unknown,
): Promise<T | null> {
  const exports = await load(url);
  if (!exports) return null;
  const bytes = new TextEncoder().encode(JSON.stringify(question));
  // input() may grow the memory, which detaches earlier views: take the view after it.
  const at = exports.input(bytes.length);
  new Uint8Array(exports.memory.buffer, at, bytes.length).set(bytes);
  const length = exports[check]();
  const view = new Uint8Array(exports.memory.buffer, exports.output(), length);
  return JSON.parse(new TextDecoder().decode(view)) as T;
}

/** Recompute `bill` with the module at `url`. */
export const recompute = (url: string, bill: Bill): Promise<Verdict | null> =>
  ask(url, "recompute", bill);

/** Follow the line `charge` of `bill` through `evidence`, as kontod answers it. */
export const explain = (
  url: string,
  bill: Bill,
  charge: string,
  evidence: unknown,
): Promise<(Verdict & { explanation?: Explanation }) | null> =>
  ask(url, "explain", { bill, charge, evidence });
