// The portal in a real Chromium against the sandbox (Playwright + axe): the read-only token
// mode with the operator's legal texts, „Rechnung nachrechnen“ under the sandbox's CSP and
// its fallback, a community member's bill followed to its quarter hours on a desktop and a phone, then a customer who
// sets up a passkey from an invitation link (a virtual authenticator as the phone), shares
// and revokes, signs out and in, grants a mandate, confirms with the passkey again, adds the
// second company and opens its bill; every server text stays text. Then a customer with the
// sandbox's demo login: unlinked, connected with a code, a change confirmed by a fresh
// login, signed out through the provider. No console error, no axe violation. Then the design
// gallery in light, dark and more contrast; a colleague at the Desk who finds an account,
// invites its customer and settles the worklist, light and dark; and last the landing page's
// bill demo with its forged line.
//
//   just portal-check                     (builds, starts the sandbox, runs this, stops it)
//   node e2e/portal.ts http://localhost:8080 <invitation> <second company's code> <colleague's code>
import { strict as assert } from "node:assert";
import AxeBuilder from "@axe-core/playwright";
import { type BrowserContext, chromium, type Page } from "playwright";

const [base = "http://localhost:8080", invitation, second, colleague] = process.argv.slice(2);
assert.ok(
  invitation && second && colleague,
  "pass the sandbox's invitation, the second company's code and the colleague's code",
);
const TOKEN = "token-of-portal";
const SUPPLIER = "token-of-portal-nord";
const CLERK = "token-of-anna";
const portal = `${base}/portal/`;

const browser = await chromium.launch({ headless: !process.env.KONTO_HEADED });
const errors: string[] = [];

// The page a failure happened on, so the report says what the browser showed.
let current: Page | undefined;

async function open(context: BrowserContext): Promise<Page> {
  const page = await context.newPage();
  current = page;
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
  await page.locator("[aria-live=polite] [data-status=done]").waitFor();
  await accessible(page, "the read-only account");

  // ── The operator's legal texts, at the foot of every screen, in a dialog. ──
  await page.getByRole("button", { name: "Impressum" }).click();
  const legal = page.getByRole("dialog", { name: "Impressum" });
  await legal.getByText("Stadtwerke Musterstadt GmbH").waitFor();
  await accessible(page, "the imprint");
  await legal.getByRole("button", { name: "Schließen" }).click();
  await legal.waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "Barrierefreiheit" }).click();
  await page
    .getByRole("dialog", { name: "Barrierefreiheit" })
    .getByRole("link", { name: /Marktüberwachungsstelle/ })
    .waitFor();
  await page.keyboard.press("Escape");

  // ── A member of the energy community: every quarter hour behind its bill. ──
  await page.goto("about:blank");
  await page.goto(`${portal}#token=${TOKEN}&account=VK-4000101`);
  await page.getByRole("heading", { level: 2, name: "Ihr Konto VK-4000101" }).waitFor();
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page.getByText(/Die Einzelwerte hinter 2 Positionen ergeben/).waitFor();
  // A correction shows its three quarter hours, before and now.
  await page.getByRole("button", { name: /^Herleitung: Korrektur .*Gemeinschaft/ }).click();
  const changed = page.getByRole("table", { name: /Mo, 12\.10\.2026/ });
  await changed.waitFor();
  assert.equal(await changed.getByRole("row").count(), 4, "a head and three quarter hours");
  assert.match(await changed.innerText(), /vorher[\s\S]*jetzt[\s\S]*12:00/);
  // A month is a calendar; the arrow keys walk through its days.
  await page.getByRole("button", { name: "Herleitung: Solarstrom aus der Gemeinschaft" }).click();
  const days = page.getByRole("radio");
  await days.first().waitFor();
  assert.equal(await days.count(), 30);
  await days.first().focus();
  await page.keyboard.press("ArrowRight");
  await page.getByRole("table", { name: /Mo, 02\.11\.2026/ }).waitFor();
  await accessible(page, "the Herleitung");
  if (process.env.KONTO_SHOT)
    await page.screenshot({ path: `${process.env.KONTO_SHOT}.member.png`, fullPage: true });

  // October's bill has the day with 25 hours, and fits a phone.
  await page.setViewportSize({ width: 390, height: 844 });
  const october = (await (
    await fetch(`${base}/v1/bills/E-2026-000001`, { headers: { Authorization: `Bearer ${TOKEN}` } })
  ).json()) as { bill: unknown };
  assert.ok(october.bill, "October's bill");
  await page.getByRole("button", { name: "E-2026-000001" }).first().click();
  await page.getByRole("heading", { level: 2, name: "Rechnung E-2026-000001" }).waitFor();
  await page.getByRole("button", { name: "Herleitung: Solarstrom aus der Gemeinschaft" }).click();
  await page.getByRole("radio", { name: /^So, 25\.10\.2026/ }).check();
  const long = page.getByRole("table", { name: /So, 25\.10\.2026/ });
  await long.waitFor();
  assert.equal(await long.getByRole("row").count(), 101, "a head and 100 quarter hours");
  assert.match(await long.innerText(), /02:45 \(2A\)[\s\S]*02:00 \(2B\)/);
  assert.deepEqual(
    await page.evaluate(() =>
      [...document.querySelectorAll("main *")]
        .filter((e) => !e.closest("section[tabindex]") && e.getBoundingClientRect().right > 391)
        .map((e) => `${e.tagName}.${e.className}`),
    ),
    [],
    "nothing wider than the phone",
  );
  await accessible(page, "the Herleitung on a phone");
  if (process.env.KONTO_SHOT)
    await page.screenshot({ path: `${process.env.KONTO_SHOT}.phone.png`, fullPage: true });

  // A value changed on the way is named with its line.
  await page.route("**/evidence/mako%3Agemeinschaft*", async (route) => {
    const response = await route.fetch();
    const evidence = (await response.json()) as {
      document: { trace: { values: string[] } };
    };
    evidence.document.trace.values[50] = "9";
    await route.fulfill({ response, json: evidence });
  });
  await page.reload();
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page
    .getByText(/Position „.*Solarstrom aus der Gemeinschaft“: .*nicht der Nachweis/)
    .waitFor();
  await page.unrouteAll();

  // The residual supplier billed October again at its raised price: reversal and new rating.
  await page.goto("about:blank");
  await page.goto(`${portal}#token=${SUPPLIER}&account=VN-7000101`);
  await page.getByRole("heading", { level: 2, name: "Rechnung N-2026-000004" }).waitFor();
  await page.getByRole("button", { name: "Rechnung nachrechnen" }).click();
  await page.getByText(/Die Einzelwerte hinter 3 Positionen ergeben/).waitFor();
  await page.getByText(/Abschlag November 2026, gezahlt am 15\.11\.2026, darin 7,18/).waitFor();
  const supplier = (await page.locator("main").innerText()).replace(/\s+/g, " ");
  assert.match(supplier, /Storno hebt die bisherige Berechnung auf/);
  assert.match(supplier, /Neu berechnet 0,318 €\/kWh statt bisher 0,312 €\/kWh/);
  assert.match(supplier, /E-Rechnung nach EN 16931/);
  const rerated = page.getByRole("button", { name: /^Herleitung: Oktober: Strom aus dem Netz/ });
  await rerated.last().click();
  const panel = page.locator(`#${await rerated.last().getAttribute("aria-controls")}`);
  await panel.getByText("Nachgerechnet in Ihrem Browser.").waitFor();
  assert.match(
    await panel.innerText(),
    /^321,405423 kWh neu berechnet zu 0,318 statt bisher 0,312\s€\/kWh: Zeitraum lückenlos, Summe stimmt\./,
  );
  await accessible(page, "a reversal and its new rating");

  // The plant sees its Gutschrift from its own side.
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto("about:blank");
  await page.goto(`${portal}#token=${TOKEN}&account=VK-4000100`);
  await page.getByRole("heading", { level: 2, name: "Gutschrift G-2026-000002" }).waitFor();
  const plant = (await page.locator("main").innerText()).replace(/\s+/g, " ");
  assert.match(plant, /Letzte Gutschrift 124,44 €.*Der Gutschriftsbetrag ist um .* niedriger/);
  assert.match(plant, /Korrigiert Gutschrift G-2026-000001.*Wir zahlen Ihnen 124,44 €/);
  assert.match(plant, /Strom an die Gemeinschaft 01\.11\.2026 – 30\.11\.2026 Herleitung 52,66 €/);
  await page.getByRole("button", { name: "Gutschrift nachrechnen" }).click();
  await page.getByText(/Die Einzelwerte hinter 4 Positionen ergeben/).waitFor();
  await accessible(page, "the Gutschrift");
  if (process.env.KONTO_SHOT)
    await page.screenshot({ path: `${process.env.KONTO_SHOT}.plant.png`, fullPage: true });

  // Without the module the page says so and shows konto's own verdict.
  await page.route("**/konto_wasm.wasm", (route) => route.fulfill({ status: 404, body: "" }));
  await page.goto("about:blank");
  await page.goto(`${portal}#token=${TOKEN}&account=VK-1000123`);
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
        staff: [],
        working_at: null,
        accounts: [
          {
            creditor: "stadtwerke-musterstadt",
            company: evil,
            account: "VK-1000123",
            kind: "delegate",
            ends: null,
            ends_de: evil,
            open: { amount: "1.00", text_de: evil, due: null, hint_de: evil, reserved: [] },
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

  // ── The design gallery: every part in every state, light and dark, with more contrast. ──
  // Reduced motion settles every colour at once: axe measures a theme, not a transition
  // between two.
  const designer = await browser.newContext({ reducedMotion: "reduce" });
  page = await open(designer);
  for (const theme of ["light", "dark"])
    for (const contrast of ["no-preference", "more"] as const) {
      await page.emulateMedia({ contrast });
      await page.goto(`${portal}?gallery&theme=${theme}`);
      await page.getByRole("heading", { level: 1, name: "Galerie des Kundenportals" }).waitFor();
      await accessible(page, `the gallery, ${theme}, contrast ${contrast}`);
    }
  await designer.close();

  // ── A colleague at the Desk: finds, opens, invites, and settles what waits. ──
  const desk = await browser.newContext({ reducedMotion: "reduce" });
  page = await open(desk);
  const deskCdp = await desk.newCDPSession(page);
  await deskCdp.send("WebAuthn.enable");
  await deskCdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  await page.goto(`${portal}#invitation=${colleague}`);
  await page.getByRole("button", { name: "Passkey einrichten" }).click();
  await page.getByRole("heading", { level: 2, name: /^Arbeitsliste/ }).waitFor();
  assert.match(
    (await page.getByRole("heading", { level: 1 }).textContent()) ?? "",
    /^Arbeitsplatz · /,
  );
  for (const kind of [
    "Zahlung ohne Zuordnung",
    "Auszahlungskonto prüfen",
    "Rechnung nicht zugestellt",
  ])
    await page.getByRole("heading", { level: 3, name: kind }).waitFor();
  await accessible(page, "the Desk");
  await page.emulateMedia({ colorScheme: "dark" });
  await accessible(page, "the Desk, dark");
  await page.emulateMedia({ colorScheme: "light" });

  // A name typed as the customer says it, umlauts and case aside; Enter opens the first.
  const find = page.getByRole("searchbox", { name: /^Konto finden/ });
  await find.fill("MUSTER");
  await page.getByText(/(Konto|Konten) gefunden\./).waitFor();
  await find.press("Enter");
  await page.getByRole("heading", { level: 2, name: /^Konto / }).waitFor();
  // What was delivered and waits for a later bill is on the account's page.
  const unbilled = page.getByRole("region", { name: "Noch nicht abgerechnet" });
  await unbilled.getByText("Glasfaser 500 Mbit/s, Februar").waitFor();
  // Who the bills go to, and the move the contract system announced.
  const recipient = page.getByRole("region", { name: "Rechnungsempfänger" });
  await recipient.getByRole("heading", { name: /^Ab 01\./ }).waitFor();
  await recipient.getByText("Neue Gasse 9").waitFor();
  await page.getByRole("button", { name: "Einladungscode erzeugen" }).click();
  assert.match(await page.locator("[data-code]").innerText(), /^([0-9A-Z]{4}-){7}[0-9A-Z]{4}$/);
  await page.getByRole("button", { name: "Drucken" }).waitFor();
  await accessible(page, "an account at the Desk");
  // A top-up is kept for its contract until the clerk lets it go.
  await page.getByText("Für einzelne Verträge bezahlt").waitFor();
  await page.getByRole("button", { name: "25,00 € für Mobilfunk Prepaid freigeben" }).click();
  await accessible(page, "releasing a kept payment");
  await page.getByRole("button", { name: "Ja, freigeben" }).click();
  await page.getByText("Für einzelne Verträge bezahlt").waitFor({ state: "detached" });
  // The browser's Back returns to the worklist.
  await page.goBack();
  await page.getByRole("heading", { level: 2, name: "Arbeitsliste" }).waitFor();

  // Each item settles in place and leaves the list.
  await page.getByRole("button", { name: /^Auszahlungskonto von .* freigeben$/ }).click();
  await page.getByText(/^Auszahlungskonto von .* freigegeben\.$/).waitFor();
  await page.getByRole("button", { name: /^Rechnung .* per Post senden$/ }).click();
  await page.getByText(/geht per Post\.$/).waitFor();
  await page.getByRole("button", { name: /^Zuordnen: / }).click();
  // The search starts from the payer; this one is no customer, so the clerk types the number.
  const payee = page.getByRole("searchbox", { name: "Konto für diese Zahlung" });
  assert.equal(await payee.inputValue(), "Max Fremd");
  await payee.fill("1000123");
  await page
    .getByRole("button", { name: /für diese Zahlung wählen/ })
    .first()
    .click();
  await page
    .getByRole("combobox", { name: "Zahlung gilt für" })
    .selectOption({ label: "nur Mobilfunk Prepaid (telco:vertrag/M-9)" });
  await accessible(page, "choosing a payment's contract");
  await page.getByRole("button", { name: "Zuordnen bestätigen" }).click();
  await page.getByText(/^Zahlung dem Konto .* zugeordnet\.$/).waitFor();
  await page.getByText("Alles erledigt").waitFor();
  await accessible(page, "the settled worklist");
  await desk.close();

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
  await page.locator("[aria-live=polite] [data-status=critical]").waitFor();
  await accessible(page, "the bill demo");
  await visitor.close();

  // A signed-out page asks kontod who is signed in; that 401 is the answer, not an error.
  // The step-up's 403 above was staged.
  const real = errors.filter((e) => !/status of (401|403)/.test(e));
  assert.deepEqual(real, [], "no console error, so no CSP violation either");
  process.stdout.write(
    "🧭 browser: token mode, Nachrechnen under CSP and its fallback, a community bill down to the quarter hour, passkey sign-in, sharing, mandate, step-up, two companies, markup as text, the operator's login, the design gallery in light, dark and more contrast, the Desk, demo, axe\n",
  );
} catch (error) {
  const shown = await current
    // biome-ignore lint/performance/useDomNodeTextContent: what was rendered, not the DOM's text
    ?.evaluate(() => [location.href, document.body.innerText.slice(0, 2000)])
    .catch(() => ["(page closed)", ""]);
  process.stderr.write(
    `\n❌ ${shown?.[0] ?? "no page"}\n${shown?.[1] ?? ""}\nconsole: ${JSON.stringify(errors)}\n\n`,
  );
  throw error;
} finally {
  await browser.close();
}
