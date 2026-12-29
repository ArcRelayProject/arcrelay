import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { retry, staple, verifyArchitecture } from "./macos-release.mjs";

function stateFor(t) {
  const state = mkdtempSync(join(tmpdir(), "arcrelay-ticket-test-"));
  t.after(() => rmSync(state, { recursive: true, force: true }));
  return state;
}

test(
  "the installed Xcode accepts target checks and rejects the wrong architecture",
  { skip: process.platform !== "darwin" },
  (t) => {
    const state = stateFor(t);
    const source = join(state, "architecture.c");
    writeFileSync(source, "int architecture_fixture(void) { return 0; }\n");
    for (const architecture of ["arm64", "x86_64"]) {
      const binary = join(state, `${architecture} with spaces.o`);
      execFileSync("clang", ["-arch", architecture, "-c", source, "-o", binary]);
      verifyArchitecture(binary, architecture);
      assert.throws(
        () => verifyArchitecture(binary, architecture === "arm64" ? "x86_64" : "arm64"),
        /lipo failed/,
      );
    }
  },
);

test("ticket service connection failures recover within a bounded retry budget", () => {
  const responses = [68, 68, 0];
  const delays = [];
  assert.equal(
    retry("xcrun", [], {
      execute: () => responses.shift(),
      wait: (delay) => delays.push(delay),
      report: () => {},
    }),
    0,
  );
  assert.deepEqual(delays, [15, 30]);
});

test("persistent rejection never becomes a successful verification", () => {
  let attempts = 0;
  assert.equal(
    retry("spctl", [], {
      execute: () => {
        attempts += 1;
        return 3;
      },
      wait: () => {},
      report: () => {},
    }),
    3,
  );
  assert.equal(attempts, 5);
});

test("both stapling and ticket validation must succeed before publishing", () => {
  for (const fail of ["staple", "validate"]) {
    const operations = [];
    assert.throws(
      () =>
        staple("Demo.app", {
          execute(_, [, op]) {
            operations.push(op);
            return op === fail ? 1 : 0;
          },
          wait() {},
          report() {},
        }),
      new RegExp(fail + " failed"),
    );
    assert.equal(operations.filter((op) => op === fail).length, 5);
    assert.equal(operations[0], "staple");
  }
});
