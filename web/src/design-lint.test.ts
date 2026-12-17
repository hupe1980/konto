import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";

const script = resolve(import.meta.dirname, "../scripts/design-lint.ts");

function run(files: Record<string, string>) {
  const root = mkdtempSync(join(tmpdir(), "konto-design-lint-"));
  mkdirSync(join(root, "src", "design"), { recursive: true });
  for (const [name, text] of Object.entries(files)) writeFileSync(join(root, "src", name), text);
  try {
    execFileSync("node", [script], {
      env: { ...process.env, KONTO_WEB_ROOT: root },
      stdio: "pipe",
    });
    return "";
  } catch (error) {
    return String((error as { stderr: Buffer }).stderr);
  }
}

describe("the design lint", () => {
  it("passes tokens and catalogue words, and leaves the tokens' own files alone", () => {
    expect(
      run({
        "A.tsx": `export const A = () => <p className="text-title2 text-critical" aria-label={words.x}>a</p>;`,
        "design/Icon.tsx": `const a = { "aria-label": "x", color: "#fff" };`,
      }),
    ).toBe("");
  });
  it("names a raw colour, duration and font size with their line", () => {
    const out = run({
      "A.tsx": `\nconst a = "bg-[#0b6e66]";\nconst b = "rgb(0 0 0)";\nconst c = { transition: "120ms" };\nconst d = "text-[15px]";`,
    });
    expect(out).toMatch(/A\.tsx:2: a raw colour/);
    expect(out).toMatch(/A\.tsx:3: a raw colour/);
    expect(out).toMatch(/A\.tsx:4: a raw duration/);
    expect(out).toMatch(/A\.tsx:5: an off-ramp font size/);
  });
  it("refuses an aria-label written in the component", () => {
    const out = run({
      "A.tsx": `const a = <b aria-label="Schließen" />;\nconst b = <b aria-label={\`Herleitung: \${x}\`} />;`,
    });
    expect(out).toMatch(/A\.tsx:1: an aria-label/);
    expect(out).toMatch(/A\.tsx:2: an aria-label/);
  });
});
