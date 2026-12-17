// What a customer's browser downloads for the portal: its JavaScript and CSS, gzipped. The
// bill demo and the design gallery are pages of their own and not counted.
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";

const LIMIT = 96 * 1024;
const dir = resolve(import.meta.dirname, "../dist/assets");
const total = readdirSync(dir)
  .filter((f) => /\.(js|css)$/.test(f) && !/^(demo|Gallery)\b/.test(f))
  .reduce((sum, f) => sum + gzipSync(readFileSync(join(dir, f)), { level: 9 }).length, 0);
const kb = (n: number) => `${(n / 1024).toFixed(1)} KB`;
if (total > LIMIT) {
  process.stderr.write(`✗ budget: the portal is ${kb(total)} gzipped, above ${kb(LIMIT)}\n`);
  process.exit(1);
}
process.stdout.write(`✓ budget: the portal is ${kb(total)} gzipped (budget ${kb(LIMIT)})\n`);
