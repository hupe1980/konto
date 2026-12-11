// The browser's recompute, run by Node on the real module: the household bill matches, an
// altered line is named, garbage never matches. `just wasm` runs it.
import { readFile } from 'node:fs/promises';
import assert from 'node:assert/strict';

const [wasmPath, billPath, casesPath] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(await readFile(wasmPath));
const { memory, input, recompute, explain, output } = instance.exports;

function run(text, answer = recompute) {
  const bytes = new TextEncoder().encode(text);
  // input() may grow the memory, which detaches earlier views: take the view after it.
  const at = input(bytes.length);
  new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
  const len = answer();
  return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, output(), len)));
}

const bill = await readFile(billPath, 'utf8');
assert.deepEqual([run(bill).matches, run(bill).message], [true, 'Stimmt auf den Cent.']);
const altered = JSON.parse(bill);
altered.computed.sections[0].lines[0].net = '1.00';
const differs = run(JSON.stringify(altered));
assert.equal(differs.matches, false);
assert.match(differs.message, /^Abweichung bei Zeile /);
assert.equal(run('kaputt').matches, false);
const cases = JSON.parse(await readFile(casesPath, 'utf8'));
for (const [name, changed] of [['first', 100], ['correction', 1]]) {
  const line = run(JSON.stringify(cases[name]), explain);
  assert.deepEqual([line.matches, line.explanation?.changed], [true, changed], line.message);
}
cases.first.evidence.document.trace.values[0] = '9';
assert.match(run(JSON.stringify(cases.first), explain).message, /nicht der Nachweis der Position/);
assert.equal(run(bill, explain).matches, false);
console.log('🧮 wasm: the browser recomputes the bill on the cent and a line to the quarter hour');
