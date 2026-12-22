# Provenance

Files copied unchanged from the open-utility-stack's design system (the umbrella's
`design/`, generated there by `design/build.py`). Each carries the stamp of the sources it
came from on its first line. `npm run drift` fails on a copy without its stamp and compares
each copy with the sibling checkout when it exists, reporting any difference.

| Copy                   | Origin             | Stamp          |
| ---------------------- | ------------------ | -------------- |
| `src/design/stack.css` | `design/stack.css` | `0701943357d9` |
| `src/design/Icon.tsx`  | `design/Icon.tsx`  | `0701943357d9` |

The stack's `design/tokens.css` is not copied: it is for a kit embedded in another site's
page, and konto embeds none. konto's own additions live in `src/design/konto.css` and never
redefine a stack token: the customer's reading size, which follows the browser's, and money.
