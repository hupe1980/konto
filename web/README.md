# konto Kundenportal

The customer portal: passkey sign-in, the accounts of every company, the bill that
recomputes itself in the browser with konto's own WebAssembly, sharing, payment and
delivery; and, for staff, the Arbeitsplatz with search and worklist. React 19, Tailwind 4 on the open-utility-stack's design system, Vite, TypeScript;
Biome, Vitest, Playwright with axe, as the other open-utility-stack screens.

```sh
npm ci
npm run check     # types, Biome, guards, design lint, Vitest, build, budget, drift from the stack
npm run dev       # Vite on :5173, proxying /v1 to the sandbox (`just portal`)
```

| Path                                           | Holds                                                       |
| ---------------------------------------------- | ----------------------------------------------------------- |
| `index.html`, `src/main.tsx`, `src/Portal.tsx` | the portal and its screens                                  |
| `src/Evidence.tsx`                             | a line followed to its days and quarter hours               |
| `src/Desk.tsx`                                 | the Arbeitsplatz: search, worklist, colleagues              |
| `src/Legal.tsx`                                | the operator's imprint, privacy and accessibility texts     |
| `demo.html`, `src/demo.tsx`                    | the start page's bill demo, shown in a frame                |
| `src/design/`                                  | the stack's design (see `PROVENANCE.md`), konto's additions |
| `src/words.ts`                                 | the catalogue of words not shown on screen                  |
| `src/Gallery.tsx`                              | every part in every state, at `?gallery`                    |
| `scripts/`                                     | guards, design lint, budget, drift                          |
| `e2e/portal.ts`                                | the browser check against the sandbox (`just portal-check`) |
| `e2e/screenshots.ts`                           | the account screen and the Desk, light and dark             |
| `konto-wasm/`                                  | the recompute module (`just wasm`)                          |

Guide: [Kundenportal](https://hupe1980.github.io/konto/docs/portal/) ·
[The clerk's Desk](https://hupe1980.github.io/konto/docs/desk/) ·
[Recompute in the browser](https://hupe1980.github.io/konto/docs/browser-recompute/)
