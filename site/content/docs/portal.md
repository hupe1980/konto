+++
title = "Kundenportal"
description = "konto's customer portal in React and Tailwind: accounts of every company, bills that recompute themselves, sharing, mandate and delivery. Serve and theme it."
weight = 90

[extra]
seo_title = "Customer portal for utilities in React"
topic = "Embed and integrate"
+++

The Kundenportal answers a customer's questions in the order they ask them: what is open and
by when, with which company and how it is paid; what changed against the last bill; what
happened on the account. A holder also shares the account, grants a SEPA mandate and chooses
e-mail or post. It is a React 19 application, styled with Tailwind 4 on the Open Utility
Stack's design, as the other open-utility-stack screens are. You can see its bill on the
[start page](@/_index.md) and all of it in the sandbox (`just portal`).

## Run it

```sh
just portal            # builds web/ and the recompute module, starts the sandbox
```

The sandbox prints an invitation link, a second company's invitation code and a read-only
token link. Its demo login (`/demo-login`) plays the operator's provider, so „Weiter mit
Demo-Login“ runs the whole provider sign-in offline. To work on the screens with hot
reload, run the sandbox and, in `web/`, `npm run dev`: Vite proxies `/v1` to it. Passkeys
are bound to the sandbox's origin, so sign in on `http://localhost:8080/portal/` and use the
dev server with a `#token=` link. `KONTO_SANDBOX_PORT` takes another port.

## Serve it

kontod serves it itself when `KONTO_PORTAL` names its directory, as the
[container image](@/docs/demo.md#the-image) does: at `/portal/`, and nothing from that
directory but the pages, the module and the build's assets. Its page then gets a stricter
policy than the one below: a fresh nonce on every load with `'strict-dynamic'`, and Trusted
Types ([pages and headers](@/docs/security.md#pages-and-headers)).

Or serve it yourself. `npm run build` in `web/` writes `web/dist/`: `index.html`,
`demo.html` (the page this website frames; leave it out) and hashed files under `assets/`.
Put them on the sign-in origin (`KONTO_SIGNIN_ORIGIN`) next to kontod's `/v1`, for example
behind your reverse proxy, with the recompute module beside `index.html`:

```text
https://kunden.stadtwerke-musterstadt.example/          → web/dist/index.html
https://kunden.stadtwerke-musterstadt.example/assets/…  → web/dist/assets/
https://kunden.stadtwerke-musterstadt.example/konto_wasm.wasm
https://kunden.stadtwerke-musterstadt.example/v1/…      → kontod
```

The build needs no inline script or style. Send at least this policy:

```text
Content-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self';
  img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none';
  form-action 'none'
```

The portal reads kontod as the signed-in customer: the session is an HttpOnly cookie no
script can read. With `#token=…&account=…` it reads one account with a token of the role
`portal` instead, as an operator's backend does; it then changes nothing.

## Legal texts

Every screen ends with the operator's imprint [DDG § 5 Abs. 1], privacy notice
[DSGVO Art. 13] and accessibility statement [BFSG § 14 Abs. 1, Anlage 3]. Each opens in a
dialog. kontod serves them at `GET /v1/legal` from the directory `KONTO_LEGAL` names:

```text
impressum.txt         the imprint
datenschutz.txt       the privacy notice
barrierefreiheit.txt  the accessibility statement
```

Plain UTF-8 text, at most 64 KiB each, shown as written, with its line breaks. The
accessibility statement is followed by the market surveillance authority the customer can
turn to, the MLBF [BFSG Anlage 3 Nr. 1]. konto writes none of
these texts: what they must say depends on the operator. A text that is missing is left out,
and `/readyz` warns while the portal is served. The demo carries invented ones in
`deploy/demo/legal/`.

## What it shows

| Screen | Does |
|---|---|
| Anmelden | „Weiter mit {Login}“ first where the operator's login is configured, then „Mit Passkey anmelden“; with an invitation code or an `#invitation=` link (which leaves the address bar at once) it connects the login or sets up a passkey; a refused or cancelled return shows its German message |
| Ihre Konten | every account at every company, grouped by company: what is open, when, how it is paid; adds another company's invitation ([several companies](@/docs/several-creditors.md)) |
| Ihr Konto | what is open, led by a note when there is one (a confirmed debit's day and masked IBAN; a returned debit, critical, with the transfer that settles it), the last bill, „Was hat sich geändert?“ and the Verlauf; a bill in the Verlauf opens beside it |
| Rechnung, Gutschrift | amount and due date first, „Rechnung nachrechnen“ in the browser, PDF and e-invoice, sections and totals with every instalment deducted; a Gutschrift from the generator's side |
| Herleitung | on a line with [evidence](@/docs/evidence.md): the rule, the days as a calendar, a day's quarter hours with what they were computed from; a correction before and now |
| Bezahlen, Rechnungen erhalten | for the holder: a SEPA mandate under its text, or transfer, and why a bank return ended the mandate ([returns](@/docs/bank.md#returns)); e-mail with consent, or post ([payment and delivery](@/docs/self-service.md)) |
| Zugang teilen | for the holder: share read-only until a date, see who has access, revoke ([sign-in](@/docs/sign-in.md)) |
| Arbeitsplatz | for staff instead of the accounts: search, the worklist with its actions, an account as its customer sees it with „Kunden einladen“, colleagues ([the Desk](@/docs/desk.md)) |

A browser without passkeys sees a German note instead of a button that cannot work, and the
operator's login where there is one. The JSON forms of WebAuthn
(`PublicKeyCredential.parseCreationOptionsFromJSON`, `toJSON()`) are in Chrome 129, Safari
18 and Firefox 119 and later.

## Theme

Colours, surfaces, status, focus, icons and motion are the stack's design
(`web/src/design/stack.css` and `Icon.tsx`, copied verbatim with their stamp; `npm run
drift` reports when the stack's change). Every colour is a `light-dark()` pair, so the
portal follows the system's appearance, and more contrast and reduced motion are honoured.
A status is always a word, an icon and a tint, never colour alone, and every accessible
name comes from one catalogue (`web/src/words.ts`). konto adds a customer's reading size
and the money sizes in `web/src/design/tokens.css`. Your brand is the one accent:

```css
:root { --accent: light-dark(#c4161c, #ff8a82); }
```

## Built to be checked

`npm run check` in `web/` (and `just web`) runs:

- the types (TypeScript, strict) and Biome;
- the guards: no `dangerouslySetInnerHTML`, `innerHTML`, `eval` or `new Function` in the
  source, every dependency at an exact version, nothing at run time beyond React;
- Vitest with Testing Library: money and dates, markup shown as text, the account list, the
  Herleitung;
- the build and its budget: the portal's JavaScript and CSS under 96 KB gzipped (about
  85 KB, most of it React);
- the design lint: no raw colour, duration or off-scale font size, and no `aria-label`
  outside the catalogue;
- the drift from the stack's design.

Every component, in every status and in its loading, empty and error states, is on one
page: open the portal with `?gallery` (`&theme=light` or `dark`). `just portal-check` runs
axe on it in light and dark, each with normal and more contrast.

`just portal-check` runs every flow in Chromium against the sandbox with Playwright: a
virtual authenticator as the customer's phone, the sandbox's Content-Security-Policy, axe
at WCAG 2.2 AA on every screen, and no console error.
