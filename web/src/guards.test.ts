import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";

const script = resolve(import.meta.dirname, "../scripts/guards.ts");

function run(files: Record<string, string>, pkg: object) {
  const root = mkdtempSync(join(tmpdir(), "konto-guards-"));
  mkdirSync(join(root, "src"));
  writeFileSync(join(root, "package.json"), JSON.stringify(pkg));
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

const clean = {
  dependencies: { react: "19.3.1", "react-dom": "19.3.1" },
  devDependencies: { vite: "8.3.8" },
};

describe("the guards", () => {
  it("pass clean source", () => {
    expect(run({ "A.tsx": "export const A = () => <p>{name}</p>;" }, clean)).toBe("");
  });
  it("name an HTML sink with its line", () => {
    const out = run(
      { "A.tsx": "\nexport const A = () => <p dangerouslySetInnerHTML={{ __html: x }} />;" },
      clean,
    );
    expect(out).toMatch(/A\.tsx:2: .*dangerouslySetInnerHTML/);
  });
  it("refuse a version range and a third run-time dependency", () => {
    const out = run(
      {},
      { dependencies: { react: "^19.3.1", "react-dom": "19.3.1", lodash: "4.17.21" } },
    );
    expect(out).toContain("react@^19.3.1 is not an exact version");
    expect(out).toContain("lodash at run time");
  });
});
