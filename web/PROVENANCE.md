# Provenance

Files copied unchanged from the open-utility-stack's design system (the umbrella's
`design/`, generated there by `design/build.py`). Each carries the stamp of the sources it
came from on its first line. `npm run drift` fails on a copy without its stamp and compares
each copy with the sibling checkout when it exists, reporting any difference.

| Copy                   | Origin             | Stamp          |
| ---------------------- | ------------------ | -------------- |
| `src/design/stack.css` | `design/stack.css` | `72d34a593c0b` |
| `src/design/Icon.tsx`  | `design/Icon.tsx`  | `72d34a593c0b` |

konto's own additions live in `src/design/tokens.css` and never redefine a stack token: the
reading type scale a customer portal needs, and money.
