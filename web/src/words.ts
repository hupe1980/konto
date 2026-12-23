// The portal's catalogue: the words a screen reader speaks without the screen showing them,
// in German, the source language. A component takes such a word from here, never writes it.

export const words = {
  /** The revoke button's name, so each one in the list says whose access it ends. */
  revokeAccess: (name: string) => `Zugang für ${name} entziehen`,
  /** A day in the calendar, and the heading of its quarter hours. */
  dayTotal: (day: string, quantity: string, unit: string) => `${day}: ${quantity} ${unit}`,
  /** The button opening a line's Herleitung; the visible „Herleitung“ starts the name. */
  derivation: (line: string) => `Herleitung: ${line}`,
  /** A worklist action's name, so each one says which item it settles. */
  assignLine: (sentence: string) => `Zuordnen: ${sentence}`,
  dismissLine: (sentence: string) => `Verwerfen: ${sentence}`,
  returnLine: (sentence: string) => `Als Rückgabe buchen: ${sentence}`,
  returnPayment: (payment: string, account: string) =>
    `Zahlung ${payment} auf Konto ${account} zurückbuchen`,
  takeBack: (payment: string) => `Zahlung ${payment} zurücknehmen`,
  release: (amount: string, contract: string) => `${amount} für ${contract} freigeben`,
  verifyPayout: (account: string) => `Auszahlungskonto von ${account} freigeben`,
  resend: (number: string) => `Rechnung ${number} erneut senden`,
  byPost: (number: string) => `Rechnung ${number} per Post senden`,
  openAccount: (account: string) => `Konto ${account} öffnen`,
  /** A run's way to the bank, settled by a clerk who checked with the bank. */
  bankHolds: (run: string) => `Lauf ${run}: Die Bank hat den Auftrag`,
  resendRun: (run: string) => `Lauf ${run} erneut an die Bank senden`,
  /** The button ending a colleague's access names the colleague. */
  endStaff: (name: string) => `Zugang von ${name} am Arbeitsplatz beenden`,
  withdrawInvitation: (name: string) => `Einladung für ${name} zurückziehen`,
  /** How many accounts a search found, spoken after each keystroke settles. */
  found: (count: number, more: boolean) =>
    count === 0
      ? "Kein Konto gefunden."
      : `${more ? "Mehr als " : ""}${count} ${count === 1 ? "Konto" : "Konten"} gefunden.`,
  /** A period, read as one phrase instead of two dates and a dash. */
  period: (first: string, last: string) => `${first} bis ${last}`,
  /** The gallery's theme switch. */
  theme: "Darstellung",
} as const;
