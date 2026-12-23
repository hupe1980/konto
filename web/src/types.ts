// What kontod answers, as far as the portal reads it. Money is a decimal string throughout.

/** What is left of a payment made for one contract; `title` names its section on the bill. */
export type Reserved = {
  payment: string;
  contract: string;
  title: string | null;
  amount: string;
  amount_de: string;
  on: string;
  on_de: string;
};

/** What is open on an account. */
export type Open = {
  amount: string;
  text_de: string;
  due: string | null;
  hint_de: string;
  /** Payments kept for one contract, as a prepaid balance; not part of `amount`. */
  reserved: Reserved[];
  /** A credit its terms keep from settling what is owed: paid out beside `amount`. */
  payout?: { amount: string; amount_de: string; text_de: string } | null;
  /** A confirmed debit still to be collected; `iban` is masked, and null for a delegate. */
  debit: {
    collection: string;
    collection_de: string;
    amount: string;
    amount_de: string;
    iban: string | null;
  } | null;
  /** A debit the bank sent back, while its amount is still open. */
  returned: {
    debit: string;
    on: string;
    on_de: string;
    reason: string;
    reason_de: string;
    fee: string;
    fee_de: string;
    transfer: { iban: string; name: string; reference: string };
  } | null;
  /** The one sentence the account leads with, when there is one. */
  notice: { status: "info" | "critical"; text_de: string } | null;
};

/** One account of the signed-in person, at one company. */
export type MyAccount = {
  creditor: string;
  company: string;
  account: string;
  kind: "holder" | "delegate";
  ends: string | null;
  ends_de: string | null;
  open: Open;
  payment_de: string;
};

/** `GET /v1/me`. */
/** How the session signed in, and until when a change needs no confirmation. */
export type SigninState = { method: "passkey" | "oidc"; confirmed_until: string | null };

/** A company the person works for at the Desk. */
export type Company = { creditor: string; company: string };

export type Me = {
  person: string;
  name: string;
  signin: SigninState;
  accounts: MyAccount[];
  /** The companies whose Desk the person may use; empty for a customer. */
  staff: Company[];
  /** The company a staff session acts for; null until one is chosen, and for a customer. */
  working_at: Company | null;
};

/** One account `GET /v1/search` found. */
export type Found = {
  account: string;
  name: string | null;
  matched: "account" | "name" | "bill" | "mandate";
  open: string;
  open_de: string;
  due?: string | null;
  due_de?: string | null;
};

/** One thing that waits for a person, from `GET /v1/worklist`. */
export type Work = {
  kind: "return" | "bank_line" | "payout_account" | "delivery" | "transmission";
  id: string;
  account?: string | null;
  since: string;
  since_de: string;
  sentence: string;
  amount?: string;
  action:
    | "settle"
    | "assign_or_dismiss"
    | "return_or_dismiss"
    | "dismiss"
    | "verify"
    | "wait"
    | "requeue"
    | "resolve"
    | "resend";
  revision?: number;
  /** A run's EBICS order id, when the bank named one. */
  order_id?: string | null;
  /** Days it has waited, by the business clock. */
  days?: number;
  /** A bank line's payer and Verwendungszweck. */
  name?: string | null;
  remittance?: string | null;
  /** The payments an outgoing bank line may take back: same amount, same reference or IBAN. */
  returns?: { payment: string; account: string; date_de: string }[];
};

type Recipient = {
  name: string;
  address: { lines: string[]; post_code: string; city: string; country: string };
  electronic_address?: string | null;
  /** The PEPPOL participant e-invoices go to, `<scheme>:<id>`. */
  peppol_id?: string | null;
};

/** `GET /v1/accounts/{account}/holder`: who the account's bills go to. */
export type Holder = {
  buyer: Recipient;
  delivery: "email" | "post" | "peppol";
  /** The engine's statement in use; none when a clerk entered the holder. */
  stated_by: { holder: string; valid_from_de: string } | null;
  /** A statement whose day is ahead. */
  next: { valid_from_de: string; buyer: Recipient } | null;
};

/** `GET /v1/accounts/{account}/charges`: what was delivered and is not billed yet. */
export type Inbox = {
  lines: {
    charge: string;
    contract: string;
    description: string;
    start: string;
    /** The day after the last one. */
    end: string;
    net: string;
    /** The end price, VAT included, where the charge states one. */
    gross_de?: string;
  }[];
  net: string;
  /** Every contract of the account, for assigning a payment to one of them. */
  contracts: { contract: string; title: string | null }[];
};

/** A colleague at the Desk, from `GET /v1/staff`. */
export type Colleague = {
  grant: string;
  person: string;
  name: string;
  current: boolean;
  granted: string;
  passkeys: { id: string }[];
  identities: { id: string; issuer: string }[];
};

/** `GET /v1/staff`. */
export type StaffList = {
  staff: Colleague[];
  invitations: { id: string; name: string; expires: string }[];
  ended: { grant: string; name: string; ended_by: string; ended: string }[];
  me: string | null;
};

/** One entry of the Verlauf, newest first. */
export type Entry = {
  date: string;
  kind: string;
  text_de: string;
  amount: string;
  balance: string;
  reference?: string | null;
  /** A payment still standing, which a clerk may take back. */
  payment?: string | null;
};

/** `GET /v1/accounts/{account}/overview`. */
export type Overview = {
  account: string;
  open: Open;
  last_bill: {
    number: string;
    /** „Rechnung“, „Gutschrift“ or „Aufstellung nicht steuerbarer Beträge“. */
    title_de: string;
    issue_date: string;
    due_date: string;
    gross: string;
    payable: string;
    change_de: string | null;
  } | null;
  timeline: Entry[];
};

type Period = { start: string; end: string };

/** A sealed bill, as konto composed it. */
export type Bill = {
  status: { kind: string; number?: InvoiceNumber };
  digest: string;
  request: {
    period: Period;
    issue_date: string;
    due_date: string;
    seller: { name: string };
    sections: { key: string; title: string; blocks: { id: string; text: string }[] }[];
    charges: { id: string; description: string; period: Period; vat: { category: string } }[];
    /** What was paid and is deducted, with the VAT in it where an invoice stated it. */
    payments?: { id: string; date: string; description: string; amount: string; tax?: string }[];
    /** The agreement under which the company bills itself: the bill is a Gutschrift. */
    self_billing?: { payee_iban: string };
    /** The earlier bills whose charges this one corrects. */
    preceding?: { number: InvoiceNumber; issue_date: string; charges: string[] }[];
  };
  computed: {
    sections: {
      key: string;
      net: string;
      /** `gross` is the end price, where the charge states one. */
      lines: { charge: string; net: string; gross?: string; correction: boolean }[];
    }[];
    vat_groups: { category: string; rate: string; base: string; tax: string; gross?: string }[];
    net_total: string;
    vat_total: string;
    gross_total: string;
    prepaid: string;
    payable: string;
  };
};

/** `GET /v1/bills/{number}`: the bill with konto's own verdict. */
export type BillAnswer = {
  bill: Bill;
  /** The `bill@1` digest anyone can recompute: `sha256:` over the RFC 8785 form. */
  digest?: string;
  /** „Rechnung“, „Gutschrift“ or „Aufstellung nicht steuerbarer Beträge“. */
  title: string;
  /** The charges whose quantity can be followed down to the interval. */
  evidence: string[];
  matches: boolean;
  message: string;
  /** The e-invoice the bill carries, as one sentence: „E-Rechnung nach XRechnung 3.0 …“. */
  einvoice?: { profile: string; text: string };
  /** How a line that needs a word reads, by charge: „Storno“, „Neu berechnet“, „Korrektur“,
   * „Nachberechnet“ for an earlier period, „Im Voraus“ for a later one. */
  labels?: Record<string, LineLabel>;
};

/** A line's tag and what the reader needs beside it. */
export type LineLabel = { tag: string; note?: string };

/** One interval of a trace: its time on a German clock and its exact quantities. */
export type Interval = { time: string; value: string; was?: string; factors: string[] };

/** One day of a line and what it adds to the quantity. */
export type Day = { date: string; label: string; quantity: string; intervals: Interval[] };

/** A line followed to its intervals, as the recompute module answers. */
export type Explanation = {
  quantity: string;
  unit: string;
  intervals: number;
  step_minutes: number;
  rule?: string;
  factors: { label: string; unit: string }[];
  /** A correction lists only what changed. */
  correction: boolean;
  /** How the line corrects: by the difference, as a reversal or as a new rating. */
  kind?: "difference" | "reversal" | "rerating";
  /** The price per unit before and now, when a new rating changed it. */
  prices?: { before: string; now: string };
  changed: number;
  days: Day[];
  message: string;
};

/** One delegation of an account the person holds. */
export type Delegation = {
  id: string;
  creditor: string;
  account: string;
  name: string;
  ends: string | null;
  ends_de: string | null;
  status: "active" | "pending";
  expires: string | null;
};

/** An invitation code, shown once. */
export type Issued = { id: string; name: string; code: string; expires: string };

/** `GET /v1/accounts/{account}/settings`. */
export type Settings = {
  holder: string;
  payment:
    | {
        method: "transfer";
        /** The mandate a bank return ended, and why. */
        ended: { mandate: string; on_de: string; reason_de: string; text_de: string } | null;
      }
    | {
        method: "direct_debit";
        mandate: string;
        iban: string;
        account_holder: string;
        signed_de: string;
      };
  /** `electronic_only`: a business in Germany receives an e-invoice, never paper alone. */
  delivery: (
    | { channel: "post"; address: string }
    | { channel: "email"; address: string; consent_de: string }
    | { channel: "peppol"; address: string }
  ) & { electronic_only: boolean };
  direct_debit_offered: boolean;
  mandate_text: string;
};

/** Whether the document states charges not subject to VAT only: then it is no invoice but a
 * statement of those charges. */
export function outOfScope(bill: Bill): boolean {
  return bill.request.charges.every((c) => c.vat.category === "out_of_scope");
}

/** A bill number: its series and its place in it. */
export type InvoiceNumber = { series: string; sequence: number };

/** `R-2027-000001`, as konto prints a bill number. */
export function formatNumber(n: InvoiceNumber): string {
  return `${n.series}-${String(n.sequence).padStart(6, "0")}`;
}

/** The bill's number, or „Vorschau“. */
export function billNumber(bill: Bill): string {
  const n = bill.status.number;
  return n ? formatNumber(n) : "Vorschau";
}

/** `GET /v1/legal`: the operator's texts, `null` where none is configured. */
export type LegalTexts = {
  authority: { name: string; url: string };
  imprint: string | null;
  privacy: string | null;
  accessibility: string | null;
};
