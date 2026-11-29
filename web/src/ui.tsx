// The few parts every screen shares, on mako's tokens: one accent, status as tinted text
// with a word, a focus ring every control wears. Every text is React text, never markup.
import { type ComponentProps, type ReactNode, useId } from "react";
import { abs, formatMoney } from "./format.ts";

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
      className={`squircle rounded-panel bg-surface p-4 ${owed ? "border-2 border-accent" : "border border-separator"} ${className}`}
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
    "rounded-full bg-accent px-5 py-2 font-semibold text-on-accent hover:brightness-110 disabled:opacity-60",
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
      className={`focus-ring cursor-pointer transition-colors ${variants[variant]} ${className}`}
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
        className={`focus-ring rounded-control border border-separator bg-surface px-3 py-2 text-text ${className}`}
        {...input}
      />
    </div>
  );
}

/** A labelled checkbox, for agreements. */
export function Check({ label, ...input }: ComponentProps<"input"> & { label: string }) {
  const id = useId();
  return (
    <div className="flex items-start gap-2">
      <input id={id} type="checkbox" className="focus-ring mt-1 size-5 accent-accent" {...input} />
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
  <p role="alert" className="rounded-control bg-critical-fill px-3 py-2 text-critical">
    {children}
  </p>
);

/** While something loads. */
export const Loading = ({ children }: { children: ReactNode }) => (
  <p aria-busy="true" className="text-text-2">
    {children}
  </p>
);

/** A disclosure for a form that is not the page's main action. */
export const More = ({ summary, children }: { summary: string; children: ReactNode }) => (
  <details className="group">
    <summary className="focus-ring cursor-pointer font-semibold text-accent">{summary}</summary>
    <div className="mt-3">{children}</div>
  </details>
);
