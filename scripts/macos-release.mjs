#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(import.meta.url);
const pause = (seconds) =>
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, seconds * 1000);

function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

export function retry(command, args, { execute = run, wait = pause, report = console.error } = {}) {
  const delays = [15, 30, 60, 120];
  for (let attempt = 0; ; attempt += 1) {
    const status = execute(command, args);
    if (status === 0 || attempt === delays.length) return status;
    report(`Apple ticket check failed (${status}); retrying in ${delays[attempt]}s.`);
    wait(delays[attempt]);
  }
}

export function staple(path, options = {}) {
  for (const operation of ["staple", "validate"]) {
    if (retry("/usr/bin/xcrun", ["stapler", operation, path], options) !== 0) {
      throw new Error("Apple ticket " + operation + " failed for " + path);
    }
  }
}

function requireSuccess(command, args) {
  if (run(command, args) !== 0) throw new Error(`${command} failed`);
}

export function verifyArchitecture(binary, architecture) {
  // Older Xcode lipo treats everything after -verify_arch as an architecture.
  requireSuccess("lipo", [binary, "-verify_arch", architecture]);
}

function verifyPackage(target) {
  const arch = { "aarch64-apple-darwin": "aarch64", "x86_64-apple-darwin": "x64" }[target];
  if (!arch) throw new Error(`Unsupported macOS target: ${target}`);
  const identity = process.env.APPLE_SIGNING_IDENTITY;
  if (!identity) throw new Error("Missing Apple signing identity");
  const { version } = JSON.parse(readFileSync("package.json", "utf8"));
  const dmg = resolve(`target/${target}/release/bundle/dmg/ArcRelay_${version}_${arch}.dmg`);
  if (!existsSync(dmg)) throw new Error(`Missing release package: ${dmg}`);
  requireSuccess("codesign", ["--verify", "--strict", "--verbose=4", dmg]);
  const mount = mkdtempSync(join(tmpdir(), "arcrelay-verify-"));
  let mounted = false;
  try {
    requireSuccess("hdiutil", ["attach", dmg, "-nobrowse", "-readonly", "-mountpoint", mount]);
    mounted = true;
    const app = join(mount, "ArcRelay.app");
    const executable = spawnSync(
      "/usr/libexec/PlistBuddy",
      ["-c", "Print:CFBundleExecutable", join(app, "Contents/Info.plist")],
      { encoding: "utf8" },
    );
    if (executable.status !== 0 || !executable.stdout.trim()) {
      throw new Error("Cannot determine the packaged application executable");
    }
    const machoArch = arch === "aarch64" ? "arm64" : "x86_64";
    for (const name of [executable.stdout.trim(), "sniptra", "sniptra-ocr-worker"]) {
      if (basename(name) !== name) throw new Error("Invalid packaged executable name");
      verifyArchitecture(join(app, "Contents/MacOS", name), machoArch);
    }
    requireSuccess("codesign", ["--verify", "--deep", "--strict", "--verbose=4", app]);
    const signature = spawnSync("codesign", ["-d", "--verbose=4", app], { encoding: "utf8" });
    if (signature.status !== 0 || !signature.stderr.split("\n").includes(`Authority=${identity}`)) {
      throw new Error("The packaged app does not have the expected Developer ID signature");
    }
    if (retry("/usr/bin/xcrun", ["stapler", "validate", app]) !== 0) {
      throw new Error("The packaged app failed notarization ticket validation");
    }
    if (retry("spctl", ["--assess", "--type", "execute", "--verbose=4", app]) !== 0) {
      throw new Error("The packaged app failed Gatekeeper assessment");
    }
  } finally {
    // Never recursively remove a directory while an installer is still mounted.
    if (mounted) requireSuccess("hdiutil", ["detach", mount]);
    rmdirSync(mount);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === script) {
  if (process.argv[2] !== "verify") throw new Error("Usage: macos-release.mjs verify <target>");
  verifyPackage(process.argv[3]);
}
