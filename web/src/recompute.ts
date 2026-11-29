// „Rechnung nachrechnen“: konto's own recompute, compiled to WebAssembly, in the browser.
import type { BillAnswer } from "./types.ts";

type Exports = {
  memory: WebAssembly.Memory;
  input(length: number): number;
  recompute(): number;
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

/** Recompute `bill` with the module at `url`; `null` when no module could run. */
export async function recompute(url: string, bill: BillAnswer["bill"]): Promise<Verdict | null> {
  const exports = await load(url);
  if (!exports) return null;
  const bytes = new TextEncoder().encode(JSON.stringify(bill));
  // input() may grow the memory, which detaches earlier views: take the view after it.
  const at = exports.input(bytes.length);
  new Uint8Array(exports.memory.buffer, at, bytes.length).set(bytes);
  const length = exports.recompute();
  const view = new Uint8Array(exports.memory.buffer, exports.output(), length);
  return JSON.parse(new TextDecoder().decode(view)) as Verdict;
}
