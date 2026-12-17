// The stack's design lint: a component takes every colour, duration and font size from the
// tokens in src/design/, and every accessible name it does not show from the catalogue
// (src/words.ts). Fails on a raw colour, a raw duration, an off-ramp font size and an
// `aria-label` written as a literal.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";

// KONTO_WEB_ROOT points the lint at a planted copy in its own test.
const root = process.env.KONTO_WEB_ROOT ?? resolve(import.meta.dirname, "..");
const design = join(root, "src", "design");

function walk(dir: string): string[] {
  if (dir === design) return [];
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : /\.(ts|tsx)$/.test(name) ? [path] : [];
  });
}

const rules: [RegExp, string][] = [
  [/#[0-9a-fA-F]{3,8}\b/, "a raw colour; use a colour token"],
  [/\b(rgba?|hsla?|oklch|oklab|lab|lch)\(/, "a raw colour; use a colour token"],
  [/\b\d+(\.\d+)?ms\b/, "a raw duration; use --dur-fade or --dur-move"],
  [/\bduration-(\d|\[)/, "a raw duration; use --dur-fade or --dur-move"],
  [/\btext-\[\d[^\]]*\]/, "an off-ramp font size; use the type ramp"],
  [/font-size|fontSize/, "a raw font size; use the type ramp"],
  [
    /aria-label=\{?\s*["'`]|["']aria-label["']\s*:\s*["'`]/,
    "an aria-label written in the component; take it from words.ts",
  ],
];

const problems: string[] = [];
for (const file of walk(join(root, "src"))) {
  // A test plants what it checks for; it draws nothing.
  if (/\.test\.tsx?$/.test(file)) continue;
  readFileSync(file, "utf8")
    .split("\n")
    .forEach((line, i) => {
      for (const [rule, why] of rules)
        if (rule.test(line)) problems.push(`${relative(root, file)}:${i + 1}: ${why}`);
    });
}

if (problems.length > 0) {
  process.stderr.write(
    `✗ design-lint: ${problems.length} problem(s)\n${problems.map((p) => `  ${p}`).join("\n")}\n`,
  );
  process.exit(1);
}
process.stdout.write(
  "✓ design-lint: colours, durations and font sizes from the tokens, names from the catalogue\n",
);
