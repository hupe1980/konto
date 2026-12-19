// The portal as pictures for the site and for the stack's overview: the sandbox's invented
// household with an open amount and its newest bill recomputed in the browser; and the
// clerk's Desk with its worklist. Light and dark, 1600×1000.
//
//   just screenshots                       (builds, starts the sandbox, runs this, stops it)
//   node e2e/screenshots.ts http://localhost:8080 ../site/static/screenshots <colleague's code>
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "playwright";

const [base = "http://localhost:8080", out = "../site/static/screenshots", colleague] =
  process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
try {
  for (const colorScheme of ["light", "dark"] as const) {
    const context = await browser.newContext({
      viewport: { width: 1600, height: 1000 },
      colorScheme,
      locale: "de-DE",
      reducedMotion: "reduce",
    });
    const page = await context.newPage();
    await page.goto(`${base}/portal/#token=token-of-portal&account=VK-1000123`);
    await page.getByRole("heading", { level: 2, name: /^Rechnung R-/ }).waitFor();
    await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
    await page.locator("[aria-live=polite] [data-status=done]").waitFor();
    const file = join(out, `konto-account-${colorScheme}.png`);
    await page.screenshot({ path: file });
    process.stdout.write(`${file}\n`);
    await context.close();
  }
  // The Desk: a colleague signs in once with a passkey, then both themes.
  if (colleague) {
    const context = await browser.newContext({
      viewport: { width: 1600, height: 1000 },
      locale: "de-DE",
      reducedMotion: "reduce",
    });
    const page = await context.newPage();
    const cdp = await context.newCDPSession(page);
    await cdp.send("WebAuthn.enable");
    await cdp.send("WebAuthn.addVirtualAuthenticator", {
      options: {
        protocol: "ctap2",
        transport: "internal",
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });
    await page.goto(`${base}/portal/#invitation=${colleague}`);
    await page.getByRole("button", { name: "Passkey einrichten" }).click();
    await page.getByRole("heading", { level: 2, name: /^Arbeitsliste/ }).waitFor();
    await page.getByRole("searchbox", { name: /^Konto finden/ }).fill("muster");
    await page.getByText(/(Konto|Konten) gefunden\./).waitFor();
    for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme });
      const file = join(out, `konto-desk-${colorScheme}.png`);
      await page.screenshot({ path: file });
      process.stdout.write(`${file}\n`);
    }
    await context.close();
  }
} finally {
  await browser.close();
}
