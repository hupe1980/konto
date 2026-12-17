// The portal's catalogue: the words a screen reader speaks without the screen showing them,
// in German, the source language. A component takes such a word from here, never writes it.

export const words = {
  /** The revoke button's name, so each one in the list says whose access it ends. */
  revokeAccess: (name: string) => `Zugang für ${name} entziehen`,
  /** A day in the calendar, and the heading of its quarter hours. */
  dayTotal: (day: string, quantity: string, unit: string) => `${day}: ${quantity} ${unit}`,
  /** The button opening a line's Herleitung; the visible „Herleitung“ starts the name. */
  derivation: (line: string) => `Herleitung: ${line}`,
  /** The gallery's theme switch. */
  theme: "Darstellung",
} as const;
