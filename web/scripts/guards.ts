// The portal's guards: no HTML or code sink in the source, and every dependency pinned to
// an exact version, with nothing at run time beyond React.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";

// KONTO_WEB_ROOT points the guards at a planted copy in their own test.
const root = process.env.KONTO_WEB_ROOT ?? resolve(import.meta.dirname, "..");
const problems: string[] = [];

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : /\.(ts|tsx)$/.test(name) ? [path] : [];
  });
}

const sinks = [
  /dangerouslySetInnerHTML/,
  /\.innerHTML\b/,
  /\.outerHTML\b/,
  /insertAdjacentHTML/,
  /document\.write/,
  /\beval\s*\(/,
  /new Function\s*\(/,
];
for (const file of walk(join(root, "src"))) {
  if (/\.test\.tsx?$/.test(file)) continue;
  readFileSync(file, "utf8")
    .split("\n")
    .forEach((line, i) => {
      for (const sink of sinks)
        if (sink.test(line)) problems.push(`${file}:${i + 1}: ${sink} renders or runs raw text`);
    });
}

const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
for (const [name, version] of Object.entries({ ...pkg.dependencies, ...pkg.devDependencies })) {
  if (!/^\d+\.\d+\.\d+$/.test(String(version)))
    problems.push(`package.json: ${name}@${version} is not an exact version`);
}
const runtime = Object.keys(pkg.dependencies ?? {}).filter(
  (n) => !["react", "react-dom"].includes(n),
);
if (runtime.length > 0)
  problems.push(`package.json: ${runtime.join(", ")} at run time; the portal ships React only`);

if (problems.length > 0) {
  process.stderr.write(
    `✗ guards: ${problems.length} problem(s)\n${problems.map((p) => `  ${p}`).join("\n")}\n`,
  );
  process.exit(1);
}
process.stdout.write("✓ guards: no HTML or code sink, exact versions, React only at run time\n");
