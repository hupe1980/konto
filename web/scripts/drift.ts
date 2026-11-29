// Report drift between the files copied from mako's Desk and their origin (PROVENANCE.md).
// Reports, never fails: adopting a mako change is a decision, not an automatic merge.
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const copies: [string, string][] = [
  ["src/design/mako-tokens.css", "../../mako/desk/src/design/tokens.css"],
];
for (const [copy, origin] of copies) {
  const o = resolve(root, origin);
  if (!existsSync(o)) {
    process.stdout.write(`· drift: ${copy}: no sibling checkout of mako, skipped\n`);
    continue;
  }
  const same = readFileSync(resolve(root, copy), "utf8") === readFileSync(o, "utf8");
  process.stdout.write(
    same
      ? `✓ drift: ${copy} matches mako\n`
      : `⚠ drift: ${copy} differs from mako's ${origin}: review, copy again, update PROVENANCE.md\n`,
  );
}
