// „Herleitung“: a line followed from its quantity to the day and the metering interval. The
// browser checks the producer's values against the bill before it shows one of them.
import { useCallback, useEffect, useId, useState } from "react";
import { messageOf } from "./api.ts";
import { abs, formatQuantity, prose, unitLabel } from "./format.ts";
import type { Verdict } from "./recompute.ts";
import type { Day, Explanation } from "./types.ts";
import { Failure, Loading } from "./ui.tsx";

/** A line's verdict with its days; `null` where no module could run. */
export type Explained = (Verdict & { explanation?: Explanation }) | null;

type State =
  | { state: "busy" }
  | { state: "done"; line: Explained }
  | { state: "failed"; why: string };

export function Evidence({ load }: { load: () => Promise<Explained> }) {
  const [state, setState] = useState<State>({ state: "busy" });
  useEffect(() => {
    let current = true;
    load().then(
      (line) => current && setState({ state: "done", line }),
      (error) => current && setState({ state: "failed", why: messageOf(error) }),
    );
    return () => {
      current = false;
    };
  }, [load]);

  if (state.state === "busy") return <Loading>Einzelwerte werden nachgerechnet …</Loading>;
  if (state.state === "failed") return <Failure>{state.why}</Failure>;
  if (!state.line) return <Failure>Ihr Browser kann die Einzelwerte nicht nachrechnen.</Failure>;
  if (!state.line.explanation) return <Failure>✗ {prose(state.line.message)}</Failure>;
  return <Trace trace={state.line.explanation} />;
}

function Trace({ trace }: { trace: Explanation }) {
  const [first] = trace.days;
  const [picked, setPicked] = useState(first?.date);
  const day = trace.days.find((d) => d.date === picked) ?? first;
  return (
    // A size container: inside the bill's table its scrolling parts must not widen the page.
    <div className="@container rounded-control bg-fill p-3 sm:p-4">
      <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4">
        <p>
          <span className="text-done">
            <strong>✓ </strong>
            {prose(trace.message)}
          </span>{" "}
          <span className="text-text-2">Nachgerechnet in Ihrem Browser.</span>
        </p>
        {trace.rule && (
          <p>
            <span className="block text-sm font-semibold text-text-2">So wird gerechnet</span>
            {trace.rule}
          </p>
        )}
        {trace.days.length > 1 && (
          <Calendar trace={trace} picked={day?.date ?? ""} onPick={setPicked} />
        )}
        {day && <Intervals key={day.date} trace={trace} day={day} />}
      </div>
    </div>
  );
}

const WEEKDAYS = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
const DAY = 86_400_000;

/** Every date from `first` to `last`, in UTC so that no clock change skips one. */
function dates(first: string, last: string): string[] {
  const list: string[] = [];
  for (let t = Date.parse(first); t <= Date.parse(last); t += DAY)
    list.push(new Date(t).toISOString().slice(0, 10));
  return list;
}

/** The days as a calendar, each with its quantity as a column: weekends and weather show at
 * a glance, and every day is a target a thumb can hit. */
function Calendar({
  trace,
  picked,
  onPick,
}: {
  trace: Explanation;
  picked: string;
  onPick: (date: string) => void;
}) {
  const name = useId();
  const unit = unitLabel(trace.unit);
  const days = new Map(trace.days.map((d) => [d.date, d]));
  const all = dates(trace.days[0]?.date ?? "", trace.days.at(-1)?.date ?? "");
  const most = Math.max(...trace.days.map((d) => Math.abs(Number(d.quantity)))) || 1;
  const blank = (new Date(all[0] ?? 0).getUTCDay() + 6) % 7;
  return (
    <fieldset className="min-w-0">
      <legend className="mb-2 text-sm font-semibold text-text-2">
        {trace.correction ? "Änderung je Tag" : "Menge je Tag"} in {unit}
      </legend>
      <div aria-hidden="true" className="grid grid-cols-7 gap-1 text-center text-sm text-text-2">
        {WEEKDAYS.map((w) => (
          <span key={w}>{w}</span>
        ))}
      </div>
      <div className="grid max-h-[32rem] grid-cols-7 gap-1 overflow-y-auto p-1">
        {Array.from({ length: blank }, (_, i) => (
          <span key={WEEKDAYS[i]} />
        ))}
        {all.map((date, i) => {
          const [, month, number] = date.split("-").map(Number);
          const shown = `${number}.${i === 0 || number === 1 ? `${month}.` : ""}`;
          const day = days.get(date);
          if (!day)
            return (
              <span key={date} aria-hidden="true" className="px-1 text-callout text-text-2">
                {shown}
              </span>
            );
          const height = Math.round((Math.abs(Number(day.quantity)) / most) * 100);
          return (
            <label
              key={date}
              className="relative grid cursor-pointer gap-0.5 rounded-control bg-surface px-1 py-1 text-callout outline-offset-1 outline-accent hover:outline-1 has-checked:outline-2 has-focus-visible:outline-3"
            >
              <input
                type="radio"
                name={name}
                value={date}
                checked={date === picked}
                onChange={() => onPick(date)}
                aria-label={`${day.label}: ${formatQuantity(day.quantity)} ${unit}`}
                className="absolute inset-0 size-full cursor-pointer opacity-0"
              />
              <span aria-hidden="true" className="text-text-2">
                {shown}
              </span>
              <span aria-hidden="true" className="flex h-8 items-end justify-center">
                <span className="w-3 rounded-t-sm bg-accent" style={{ height: `${height}%` }} />
              </span>
              <span aria-hidden="true" className="truncate text-center tabular-nums">
                {formatQuantity(day.quantity, trace.correction ? undefined : 1)}
              </span>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}

/** One day's intervals: the value, what it was computed from, and before a correction. */
function Intervals({ trace, day }: { trace: Explanation; day: Day }) {
  const unit = unitLabel(trace.unit);
  const title = `${day.label}: ${formatQuantity(day.quantity)} ${unit}`;
  const most = Math.max(...day.intervals.map((i) => Number(abs(i.value)))) || 1;
  const places = (column: (string | undefined)[]) =>
    Math.max(...column.map((v) => v?.split(".")[1]?.length ?? 0));
  const factors = trace.factors.map((_, at) => places(day.intervals.map((i) => i.factors[at])));
  const exact = places(day.intervals.flatMap((i) => [i.value, i.was]));
  // A day opens where something happens: a solar line's night is above, one scroll away.
  const begin = Math.max(day.intervals.findIndex((i) => Number(i.value) !== 0) - 1, 0);
  const open = useCallback(
    (region: HTMLElement | null) => {
      const row = region?.querySelectorAll<HTMLElement>("tbody tr")[begin];
      const head = region?.querySelector<HTMLElement>("thead");
      if (region && row && head) region.scrollTop = row.offsetTop - head.offsetHeight;
    },
    [begin],
  );
  const value = trace.correction ? ["vorher", "jetzt"] : ["Menge"];
  const head = "sticky top-0 bg-surface px-3 py-2 text-right align-bottom font-semibold";
  return (
    <div className="grid gap-2">
      <p className="font-semibold">{title}</p>
      <section
        ref={open}
        aria-label={title}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a keyboard must reach what scrolls
        tabIndex={0}
        className="focus-ring relative max-h-80 overflow-auto rounded-control border border-separator bg-surface"
      >
        <table className="w-full border-separate border-spacing-0 text-left text-sm">
          <caption className="sr-only">Einzelwerte {title}</caption>
          <thead className="text-text-2">
            <tr>
              <th scope="col" className={`${head} left-0 z-2 text-left`}>
                Uhrzeit
              </th>
              {trace.factors.map((f) => (
                <th key={f.label} scope="col" className={`${head} z-1`}>
                  {f.label} <span className="whitespace-nowrap">({unitLabel(f.unit)})</span>
                </th>
              ))}
              {value.map((v) => (
                <th key={v} scope="col" className={`${head} z-1`}>
                  {v} <span className="whitespace-nowrap">({unit})</span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="tabular-nums">
            {day.intervals.map((i) => (
              <tr key={i.time}>
                <th
                  scope="row"
                  className="sticky left-0 border-t border-separator bg-surface px-3 py-1 font-normal whitespace-nowrap"
                >
                  {i.time}
                </th>
                {trace.factors.map((f, at) => (
                  <td key={f.label} className="border-t border-separator px-3 py-1 text-right">
                    {formatQuantity(i.factors[at] ?? "0", factors[at])}
                  </td>
                ))}
                {trace.correction && (
                  <td className="border-t border-separator px-3 py-1 text-right text-text-2">
                    {formatQuantity(i.was ?? "0", exact)}
                  </td>
                )}
                <td className="border-t border-separator px-3 py-1 text-right font-semibold">
                  {formatQuantity(i.value, exact)}
                  <span
                    aria-hidden="true"
                    className="ml-auto block h-0.5 rounded-full bg-accent"
                    style={{ width: `${Math.round((Number(abs(i.value)) / most) * 100)}%` }}
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </div>
  );
}
