import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { plan, uninstallScript } from "./package-desktop.mjs";

test("release paths retain the updater manifest names for each target", () => {
  for (const [target, file] of [
    ["aarch64-apple-darwin", "aarch64.app.tar.gz"],
    ["x86_64-apple-darwin", "x64.app.tar.gz"],
    ["aarch64-pc-windows-msvc", "arm64-setup.exe"],
    ["x86_64-pc-windows-msvc", "x64-setup.exe"],
  ])
    assert.equal(plan(target, "1.2.3").artifact, "ArcRelay_1.2.3_" + file);
  const universal = plan("universal-apple-darwin", "0.1.10021");
  assert.deepEqual(universal.architectures, ["aarch64-apple-darwin", "x86_64-apple-darwin"]);
  assert.throws(() => plan("aarch64-apple-darwin", "../bad"));
  assert.throws(() => plan("unrecognized", "0.1.1"));
});

test("NSIS removes only staged files and then their empty directories", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "arcrelay-uninstall-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "icons"));
  writeFileSync(join(dir, "icons", "test.ico"), "test");
  assert.equal(
    uninstallScript(dir),
    'Delete "$INSTDIR\\icons\\test.ico"\nRMDir "$INSTDIR\\icons"\n',
  );
  writeFileSync(join(dir, "$INSTDIR"), "test");
  assert.throws(() => uninstallScript(dir), /Unsafe/);
});
