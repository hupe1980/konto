// The few parts every screen shares, on the stack's tokens: one accent, a state as its word,
// its icon and its tint. Every text is React text, never markup.
import { type ComponentProps, type ReactNode, useId } from "react";
import { Icon, STATUS_ICON } from "./design/Icon.tsx";
import { abs, formatMoney } from "./format.ts";

/** The four states that carry colour; any other state stays grey text. */
export type Tone = keyof typeof STATUS_ICON;

// Whole class names, so Tailwind finds them in the source.
const TINT: Record<Tone, string> = {
  critical: "bg-critical-fill text-critical",
  soon: "bg-soon-fill text-soon",
  done: "bg-done-fill text-done",
  info: "bg-info-fill text-info",
};

/** A short state next to what it is about, as „aktiv“ or „Korrektur“. */
export const Badge = ({ tone, children }: { tone: Tone; children: ReactNode }) => (
  <span
    data-status={tone}
    className={`inline-flex items-center gap-1 rounded-full px-2 text-sm ${TINT[tone]}`}
  >
    <Icon name={STATUS_ICON[tone]} size={14} className="shrink-0" />
    {children}
  </span>
);

/** A sentence that carries a state: a recompute's verdict, a refusal. */
export const Note = ({ tone, children }: { tone: Tone; children: ReactNode }) => (
  <span
    data-status={tone}
    className={`flex items-start gap-2 rounded-control px-3 py-2 ${TINT[tone]}`}
  >
    <Icon name={STATUS_ICON[tone]} className="mt-1 shrink-0" />
    <span>{children}</span>
  </span>
);

/** An amount in German, tabular, with a true minus sign. */
export function Money({
  value,
  signed = false,
  unsigned = false,
}: {
  value: string;
  signed?: boolean;
  unsigned?: boolean;
}) {
  return (
    <span className="tabular-nums whitespace-nowrap">
      {formatMoney(unsigned ? abs(value) : value, signed)}
    </span>
  );
}

/** A panel; `owed` marks what the customer has to pay. */
export function Card({
  children,
  owed = false,
  className = "",
}: {
  children: ReactNode;
  owed?: boolean;
  className?: string;
}) {
  return (
    <div
      className={`rounded-panel bg-surface p-4 ${owed ? "border-2 border-accent" : "border border-separator"} ${className}`}
    >
      {children}
    </div>
  );
}

/** The small label above a figure. */
export const Label = ({ children }: { children: ReactNode }) => (
  <p className="text-sm font-semibold text-text-2">{children}</p>
);

/** A big figure: the amount a card is about. */
export const Figure = ({ children }: { children: ReactNode }) => (
  <p className="text-amount">{children}</p>
);

type Variant = "primary" | "secondary" | "link";

const variants: Record<Variant, string> = {
  primary:
    "rounded-full bg-accent px-5 py-2 font-semibold text-text-on-accent hover:brightness-110 disabled:opacity-60",
  secondary:
    "rounded-full border-2 border-accent px-5 py-2 font-semibold text-accent hover:bg-fill disabled:opacity-60",
  link: "text-accent underline underline-offset-4 hover:no-underline disabled:opacity-60",
};

/** A button: one primary per form, a secondary, or a link-like action. */
export function Button({
  variant = "primary",
  className = "",
  type = "button",
  ...props
}: ComponentProps<"button"> & { variant?: Variant }) {
  return (
    <button
      type={type}
      className={`cursor-pointer transition-colors ${variants[variant]} ${className}`}
      {...props}
    />
  );
}

/** A labelled input. */
export function Field({
  label,
  className = "",
  ...input
}: ComponentProps<"input"> & { label: string }) {
  const id = useId();
  return (
    <div className="grid gap-1">
      <label htmlFor={id} className="font-semibold">
        {label}
      </label>
      <input
        id={id}
        className={`rounded-control border border-separator bg-surface px-3 py-2 text-text ${className}`}
        {...input}
      />
    </div>
  );
}

/** A labelled choice from a few. */
export function Select({
  label,
  children,
  ...select
}: ComponentProps<"select"> & { label: string }) {
  const id = useId();
  return (
    <div className="grid gap-1">
      <label htmlFor={id} className="font-semibold">
        {label}
      </label>
      <select
        id={id}
        className="rounded-control border border-separator bg-surface px-3 py-2 text-text"
        {...select}
      >
        {children}
      </select>
    </div>
  );
}

/** A labelled checkbox, for agreements. */
export function Check({ label, ...input }: ComponentProps<"input"> & { label: string }) {
  const id = useId();
  return (
    <div className="flex items-start gap-2">
      <input id={id} type="checkbox" className="mt-1 size-5 accent-accent" {...input} />
      <label htmlFor={id}>{label}</label>
    </div>
  );
}

/** A polite status line; empty until something happens. */
export const Status = ({ children }: { children?: ReactNode }) => (
  <p role="status" className="min-h-6 text-text-2">
    {children}
  </p>
);

/** What went wrong, announced at once. */
export const Failure = ({ children }: { children: ReactNode }) => (
  <p role="alert">
    <Note tone="critical">{children}</Note>
  </p>
);

/** While something loads. */
export const Loading = ({ children }: { children: ReactNode }) => (
  <p aria-busy="true" className="text-text-2">
    {children}
  </p>
);

/** A disclosure for a form that is not the page's main action. */
export const More = ({
  summary,
  open,
  children,
}: {
  summary: string;
  open?: boolean;
  children: ReactNode;
}) => (
  <details className="group" open={open}>
    <summary className="cursor-pointer font-semibold text-accent">{summary}</summary>
    <div className="mt-3">{children}</div>
  </details>
);
