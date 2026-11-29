// Load one kontod answer for a screen, again whenever its URL changes.
import { useCallback, useEffect, useState } from "react";
import { type Problem, send } from "./api.ts";

export type Loaded<T> =
  | { state: "loading" }
  | { state: "done"; data: T }
  | { state: "failed"; error: Problem | Error };

/** `url`'s answer; `null` loads nothing. `reload` asks again, `set` replaces it. */
export function useLoad<T>(url: string | null) {
  const [loaded, setLoaded] = useState<Loaded<T>>({ state: "loading" });
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (url === null) return;
    // `round` asks again for the same URL.
    void round;
    let current = true;
    setLoaded({ state: "loading" });
    send<T>(url).then(
      (data) => current && setLoaded({ state: "done", data }),
      (error: Error) => current && setLoaded({ state: "failed", error }),
    );
    return () => {
      current = false;
    };
  }, [url, round]);
  const reload = useCallback(() => setRound((r) => r + 1), []);
  const set = useCallback((data: T) => setLoaded({ state: "done", data }), []);
  return { loaded, reload, set };
}
