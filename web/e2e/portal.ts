// The portal in a real Chromium against the sandbox (Playwright + axe): the read-only token
// mode, „Rechnung nachrechnen“ under the sandbox's CSP and its fallback, then a customer who
// sets up a passkey from an invitation link (a virtual authenticator as the phone), shares
// and revokes, signs out and in, grants a mandate, confirms with the passkey again, adds the
// second company and opens its bill; every server text stays text. Then a customer with the
// sandbox's demo login: unlinked, connected with a code, a change confirmed by a fresh
// login, signed out through the provider. No console error, no axe violation. Last, the
// landing page's bill demo with its forged line.
//
//   just portal-check                     (builds, starts the sandbox, runs this, stops it)
//   node e2e/portal.ts http://localhost:8080 <invitation> <second company's code>
import { strict as assert } from "node:assert";
import AxeBuilder from "@axe-core/playwright";
import { type BrowserContext, chromium, type Page } from "playwright";

const [base = "http://localhost:8080", invitation, second] = process.argv.slice(2);
assert.ok(invitation && second, "pass the sandbox's invitation and the second company's code");
const TOKEN = "token-of-portal";
const CLERK = "token-of-anna";
const portal = `${base}/portal/`;

const browser = await chromium.launch({ headless: !process.env.KONTO_HEADED });
const errors: string[] = [];

async function open(context: BrowserContext): Promise<Page> {
  const page = await context.newPage();
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("response", (r) => r.status() === 404 && errors.push(`404 ${r.url()}`));
  return page;
}

/** No axe violation at WCAG 2.2 AA. */
async function accessible(page: Page, what: string) {
  const { violations } = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"])
    .analyze();
  assert.deepEqual(
    violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`),
    [],
    `axe on ${what}`,
  );
}

try {
  // ── The operator's read-only mode: one account, its newest bill, the recompute. ──
  const reader = await browser.newContext();
  let page = await open(reader);
  await page.goto(`${portal}#token=${TOKEN}&account=VK-1000123`);
  await page.getByRole("heading", { level: 2, name: "Ihr Konto VK-1000123" }).waitFor();
  await page.getByRole("heading", { level: 2, name: /^Rechnung R-/ }).waitFor();
  assert.equal(await page.getByRole("heading", { level: 1 }).textContent(), "Ihr Kundenkonto");
  assert.equal(
    await page.getByRole("button", { name: "Zugang teilen" }).count(),
    0,
    "a token changes nothing",
  );
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page.getByText("Nachgerechnet in Ihrem Browser.").waitFor();
  assert.match(await page.locator("[aria-live=polite]").innerText(), /^✓ /);
  await accessible(page, "the read-only account");

  // Without the module the page says so and shows konto's own verdict.
  await page.route("**/konto_wasm.wasm", (route) => route.fulfill({ status: 404, body: "" }));
  await page.reload();
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page
    .getByText(/nicht verfügbar\. konto hat nachgerechnet: Stimmt auf den Cent\./)
    .waitFor();
  await reader.close();
  errors.length = 0; // the fallback asked for a missing module on purpose

  // ── A customer with an invitation link sets up a passkey: no name, no password. ──
  const customer = await browser.newContext();
  page = await open(customer);
  const cdp = await customer.newCDPSession(page);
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
  await page.goto(`${portal}#invitation=${invitation}`);
  const connect = page.getByRole("button", { name: "Mit Demo-Login verbinden" });
  await connect.waitFor();
  assert.equal(new URL(page.url()).hash, "", "the code leaves the address bar");
  assert.ok(
    await connect.evaluate((b) => b === document.activeElement),
    "with a code, connecting the login has the focus",
  );
  await accessible(page, "the sign-in screen with a code");
  await page.getByRole("button", { name: "Passkey einrichten" }).click();
  await page.getByText("Angemeldet als").waitFor();
  await page.getByRole("heading", { level: 2, name: "Ihr Konto VK-1000123" }).waitFor();
  assert.equal(await page.evaluate(() => document.cookie), "", "no script reads the session");

  // Share read-only until a date; the name stays text; the code is shown once.
  const markup = '<img src=x onerror="window.pwned=2">';
  await page.getByLabel("Name der Person").fill(markup);
  await page.getByRole("button", { name: "Zugang teilen" }).click();
  const code = await page.locator("[data-code]").innerText();
  assert.match(code, /^([0-9A-Z]{4}-){7}[0-9A-Z]{4}$/);
  await page.getByText(`${markup} · bis`).waitFor();
  assert.equal(await page.locator("img").count(), 0);
  await page.getByRole("button", { name: `Zugang für ${markup} entziehen` }).click();
  await page.getByText("Niemand sonst hat Zugang.").waitFor();

  // Sign out, then back in with the same passkey: one tap.
  await page.getByRole("button", { name: "Abmelden" }).click();
  await page.getByText("Sie sind abgemeldet.").waitFor();
  await page.getByRole("button", { name: "Mit Passkey anmelden" }).click();
  await page.getByText("Angemeldet als").waitFor();

  // Bezahlen: a new IBAN under the mandate text; it comes back masked.
  await page.getByText("Andere IBAN verwenden").click();
  assert.match(await page.locator("[data-mandate]").innerText(), /Ich ermächtige .* acht Wochen/s);
  await page.getByLabel("IBAN").fill("DE89 3704 0044 0532 0130 00");
  await page.getByLabel("Ich erteile dieses SEPA-Lastschriftmandat.").check();
  await page.getByRole("button", { name: "Neue IBAN verwenden" }).click();
  await page.getByText("Die Lastschrift ist eingerichtet").waitFor();
  const paying = await page.getByRole("region", { name: "Bezahlen" }).innerText();
  assert.ok(paying.includes("DE89 … 3000") && !paying.includes("0532013000"), paying);

  // A name with markup comes back as text.
  await page.getByText("Andere IBAN verwenden").click();
  await page.getByLabel("Kontoinhaber").fill("<b id=x>Erika</b>");
  await page.getByLabel("IBAN").fill("DE02120300000000202051");
  await page.getByLabel("Ich erteile dieses SEPA-Lastschriftmandat.").check();
  await page.getByRole("button", { name: "Neue IBAN verwenden" }).click();
  await page.getByText("(<b id=x>Erika</b>)").waitFor();
  assert.equal(await page.locator("b#x").count(), 0);

  // When konto wants a fresh confirmation, the browser asks for the passkey once and saves.
  let refuse = true;
  let signins = 0;
  await page.route("**/v1/signin", (route) => {
    signins += 1;
    return route.continue();
  });
  await page.route("**/v1/accounts/*/delivery*", (route) => {
    if (!refuse || route.request().method() !== "PUT") return route.continue();
    refuse = false;
    return route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      body: JSON.stringify({
        type: "urn:konto:refusal:reauth_required",
        status: 403,
        detail: "Bitte bestätigen Sie die Änderung erneut mit Ihrem Passkey.",
      }),
    });
  });
  await page.getByRole("button", { name: "Wieder per Post" }).click();
  await page.getByText("Ab der nächsten Rechnung kommt sie per Post.").waitFor();
  assert.equal(signins, 1, "one passkey prompt");
  await page.unrouteAll();

  // The fibre subsidiary's invitation adds its account; picking it shows its bill.
  await page.getByText("Konto eines weiteren Unternehmens hinzufügen").click();
  await page.getByRole("region", { name: "Ihre Konten" }).getByLabel("Einladungscode").fill(second);
  await page.getByRole("button", { name: "Konto hinzufügen" }).click();
  await page.getByRole("heading", { level: 3, name: "Musterstadt Glasfaser GmbH" }).waitFor();
  const fibre = page.locator('[data-key$="/GF-2000777"]');
  assert.match(await fibre.innerText(), /GF-2000777[\s\S]*Per Überweisung auf DE12/);
  await fibre.click();
  await page.getByRole("heading", { level: 2, name: "Ihr Konto GF-2000777" }).waitFor();
  await page.getByRole("heading", { level: 2, name: "Rechnung G-2026-000001" }).waitFor();
  assert.equal(await fibre.getAttribute("aria-pressed"), "true");
  await accessible(page, "the signed-in portal");
  if (process.env.KONTO_SHOT)
    await page.screenshot({ path: process.env.KONTO_SHOT, fullPage: true });

  // A company or account text with markup comes back as text.
  const evil = '<img src=x onerror="window.pwned=3">';
  await page.route("**/v1/me", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        person: "p",
        name: evil,
        accounts: [
          {
            creditor: "stadtwerke-musterstadt",
            company: evil,
            account: "VK-1000123",
            kind: "delegate",
            ends: null,
            ends_de: evil,
            open: { amount: "1.00", text_de: evil, due: null, hint_de: evil },
            payment_de: evil,
          },
        ],
      }),
    }),
  );
  await page.reload();
  await page.getByRole("heading", { level: 3, name: evil }).waitFor();
  assert.deepEqual(
    await page.evaluate(() => [document.querySelectorAll("img").length, "pwned" in window]),
    [0, false],
  );
  await page.unrouteAll();
  await customer.close();

  // ── A customer with the operator's login (the sandbox's demo login). ──
  const viaLogin = await browser.newContext();
  page = await open(viaLogin);
  await page.goto(portal);
  const onward = page.getByRole("button", { name: "Weiter mit Demo-Login" });
  await onward.waitFor();
  assert.ok(await onward.evaluate((b) => b === document.activeElement), "the login comes first");
  await accessible(page, "the sign-in screen");
  await onward.click();
  await page.getByRole("button", { name: "Als Erika Muster anmelden" }).click();
  // Not linked yet: the portal asks for the code once.
  await page.getByText(/noch mit keinem Kundenkonto verbunden/).waitFor();
  assert.equal(new URL(page.url()).hash, "", "the refusal leaves the address bar");
  const field = page.getByLabel("Einladungscode");
  assert.ok(await field.evaluate((f) => f === document.activeElement), "the code field");
  const issued = (await (
    await fetch(`${base}/v1/accounts/VK-1000123/invitations`, {
      method: "POST",
      headers: { Authorization: `Bearer ${CLERK}`, "Content-Type": "application/json" },
      body: "{}",
    })
  ).json()) as { code: string };
  await field.fill(issued.code);
  await page.getByRole("button", { name: "Mit Demo-Login verbinden" }).click();
  await page.getByRole("button", { name: "Als Erika Muster anmelden" }).click();
  await page.getByText("Angemeldet als").waitFor();
  await page.getByRole("heading", { level: 2, name: "Ihr Konto VK-1000123" }).waitFor();
  assert.equal(await page.evaluate(() => document.cookie), "", "no script reads the session");

  // A change after 15 minutes: the portal asks for a fresh login before the form opens.
  await page.route("**/v1/me", async (route) => {
    const response = await route.fetch();
    const me = (await response.json()) as { signin: { confirmed_until: string | null } };
    me.signin.confirmed_until = "2000-01-01T00:00:00Z";
    await route.fulfill({ response, json: me });
  });
  await page.reload();
  const confirm = page.getByRole("button", { name: "Anmeldung bestätigen" });
  await confirm.waitFor();
  assert.equal(await page.getByText("Per E-Mail erhalten").count(), 0, "no form before it");
  await page.unrouteAll();
  const fresh = page.waitForRequest((r) => r.url().includes("/demo-login/authorize"));
  await confirm.click();
  const asked = new URL((await fresh).url());
  assert.equal(asked.searchParams.get("prompt"), "login");
  assert.equal(asked.searchParams.get("max_age"), "0");
  await page.getByRole("button", { name: "Als Erika Muster anmelden" }).click();
  await page.locator("summary", { hasText: "Per E-Mail erhalten" }).waitFor();
  await accessible(page, "the account signed in with the login");

  // Signing out also signs out at the provider, and comes back to the portal.
  await page.getByRole("button", { name: "Abmelden" }).click();
  await page.waitForURL(/\/portal\/$/);
  await page.getByRole("button", { name: "Weiter mit Demo-Login" }).waitFor();
  await viaLogin.close();

  // ── The landing page's bill: change one amount and the recompute finds it. ──
  const visitor = await browser.newContext();
  page = await open(visitor);
  const latest = (await (
    await fetch(`${base}/v1/accounts/VK-1000123/overview`, {
      headers: { Authorization: `Bearer ${TOKEN}` },
    })
  ).json()) as { last_bill: { number: string } };
  const bill = await (
    await fetch(`${base}/v1/bills/${latest.last_bill.number}`, {
      headers: { Authorization: `Bearer ${TOKEN}` },
    })
  ).text();
  await page.route("**/portal/bill.json", (route) =>
    route.fulfill({ contentType: "application/json", body: bill }),
  );
  await page.goto(`${portal}demo.html`);
  await page.getByRole("button", { name: "Change one amount" }).click();
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page.getByText("Nachgerechnet in Ihrem Browser.").waitFor();
  assert.match(await page.locator("[aria-live=polite]").innerText(), /^✗ /);
  await accessible(page, "the bill demo");
  await visitor.close();

  // A signed-out page asks kontod who is signed in; that 401 is the answer, not an error.
  // The step-up's 403 above was staged.
  const real = errors.filter((e) => !/status of (401|403)/.test(e));
  assert.deepEqual(real, [], "no console error, so no CSP violation either");
  process.stdout.write(
    "🧭 browser: token mode, Nachrechnen under CSP and its fallback, passkey sign-in, sharing, mandate, step-up, two companies, markup as text, the operator's login, demo, axe\n",
  );
} finally {
  await browser.close();
}
