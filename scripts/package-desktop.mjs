import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { staple } from "./macos-release.mjs";

const script = fileURLToPath(import.meta.url);
const root = dirname(dirname(script));
const config = JSON.parse(readFileSync(join(root, "desktop.json"), "utf8"));
const env = process.env;

function run(command, args, capture = false, signing = false, timeout = 0) {
  // The desktop binary and component builds do not need release credentials.
  const childEnv = { ...env };
  delete childEnv.NOTARY_APP_PASSWORD;
  delete childEnv.APPLE_PASSWORD;
  if (!signing) {
    delete childEnv.ARCRELAY_SIGNING_PRIVATE_KEY;
    delete childEnv.ARCRELAY_SIGNING_PASSWORD;
    delete childEnv.ARCRELAY_UPDATER_PRIVATE_KEY_FILE;
  }
  const result = spawnSync(command, args, {
    cwd: root,
    env: childEnv,
    timeout,
    encoding: "utf8",
    stdio: capture ? ["ignore", "pipe", "inherit"] : "inherit",
  });
  // Arguments to the Apple tools can include credentials.
  if (result.error || result.status !== 0)
    throw new Error(command + " failed (" + (result.error?.code ?? result.status) + ")");
  return result.stdout?.trim();
}

export function plan(target, version) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("Invalid application version");
  const targets = {
    "x86_64-pc-windows-msvc": "x64",
    "aarch64-pc-windows-msvc": "arm64",
    "x86_64-apple-darwin": "x64",
    "aarch64-apple-darwin": "aarch64",
    "universal-apple-darwin": "universal",
    "x86_64-unknown-linux-gnu": "x64",
    "aarch64-unknown-linux-gnu": "arm64",
  };
  if (!Object.hasOwn(targets, target)) throw new Error("Unsupported desktop target " + target);
  const windows = target.includes("windows");
  const mac = target.endsWith("darwin");
  const name = ["ArcRelay", version, targets[target]].join("_");
  return {
    windows,
    mac,
    target,
    version,
    name,
    ext: windows ? ".exe" : "",
    artifact: name + (mac ? ".app.tar.gz" : windows ? "-setup.exe" : ".tar.gz"),
    architectures:
      targets[target] === "universal" ? ["aarch64-apple-darwin", "x86_64-apple-darwin"] : [target],
  };
}

function copy(from, to) {
  mkdirSync(dirname(to), { recursive: true });
  cpSync(from, to, { recursive: true, filter: (path) => basename(path) !== ".gitignore" });
}

function stage(build, folder, binaries) {
  const executables = build.mac ? join(folder, "Contents/MacOS") : folder;
  const resources = build.mac ? join(folder, "Contents/Resources") : folder;
  mkdirSync(executables, { recursive: true });
  const main = join(executables, "arcrelay-desktop" + build.ext);
  if (binaries.length > 1) run("lipo", ["-create", ...binaries, "-output", main]);
  else copy(binaries[0], main);
  for (const [src, dst] of Object.entries(config.bundle.resources)) {
    if (!build.windows && dst.startsWith("system-share/windows")) continue;
    // Match the resource lookup used by the Xcode app and drag preview.
    const target = build.mac && dst.startsWith("icons/") ? basename(dst) : dst;
    copy(src, join(resources, target));
  }
  const programs = [];
  for (const name of ["sniptra", "sniptra-ocr-worker"]) {
    const src = join("binaries", name + "-" + build.target + build.ext);
    if (!build.official && !existsSync(src)) continue;
    const dst = join(executables, name + build.ext);
    copy(src, dst);
    programs.push(dst);
  }
  if (existsSync("binaries/sniptra-notices"))
    copy("binaries/sniptra-notices", join(resources, "sniptra-notices"));
  return programs;
}

function notarize(file, ticket) {
  const response = JSON.parse(
    run(
      "/usr/bin/xcrun",
      [
        "notarytool",
        "submit",
        file,
        "--apple-id",
        env.APPLE_ID || env.NOTARY_APPLE_ID,
        "--password",
        env.APPLE_PASSWORD || env.NOTARY_APP_PASSWORD,
        "--team-id",
        env.APPLE_TEAM_ID || env.MACOS_TEAM_ID,
        "--wait",
        "--output-format",
        "json",
      ],
      true,
    ),
  );
  if (response.status !== "Accepted") throw new Error("Apple rejected submission " + response.id);
  staple(ticket);
}

function macPackage(build, out, binaries, temp) {
  const folder = join(out, "macos");
  const app = join(folder, "ArcRelay.app");
  rmSync(app, { recursive: true, force: true });
  const programs = stage(build, app, binaries);
  const plist = join(app, "Contents/Info.plist");
  copy("Info.plist", plist);
  for (const [key, value] of Object.entries({
    CFBundleName: config.productName,
    CFBundleDisplayName: config.productName,
    CFBundleIdentifier: config.identifier,
    CFBundleExecutable: "arcrelay-desktop",
    CFBundleIconFile: "icon.icns",
    CFBundlePackageType: "APPL",
    CFBundleShortVersionString: build.version,
    CFBundleVersion: build.version,
    NSHumanReadableCopyright: config.bundle.copyright,
    LSMinimumSystemVersion: env.MACOSX_DEPLOYMENT_TARGET || "12.3",
  }))
    run("plutil", ["-insert", key, "-string", value, plist]);
  run("plutil", ["-insert", "NSHighResolutionCapable", "-bool", "YES", plist]);
  copy("icons/icon.icns", join(app, "Contents/Resources/icon.icns"));
  for (const [dst, src] of Object.entries(config.bundle.macOS.files))
    copy(src, join(app, "Contents", dst));
  const identity =
    env.ARCRELAY_MACOS_SIGNING_IDENTITY ||
    env.APPLE_SIGNING_IDENTITY ||
    env.MACOS_SIGNING_IDENTITY ||
    "-";
  if (build.official && identity === "-") throw new Error("Missing signing identity");
  const sign = ["--force", "--sign", identity, ...(identity === "-" ? [] : ["--timestamp"])];
  for (const binary of programs) run("codesign", [...sign, "--options", "runtime", binary]);
  run("codesign", [
    ...sign,
    "--options",
    "runtime",
    "--entitlements",
    "gen/apple-macos/ArcRelay/ArcRelay.entitlements",
    app,
  ]);
  run("codesign", ["--verify", "--deep", "--strict", app]);
  if (build.official) {
    const zip = join(temp, "ArcRelay.zip");
    run("ditto", ["-c", "-k", "--keepParent", app, zip]);
    notarize(zip, app);
  }
  const archive = join(folder, build.artifact);
  run("/usr/bin/tar", ["--no-mac-metadata", "-czf", archive, "-C", folder, basename(app)]);
  if (build.bundles.includes("dmg")) {
    const dmg = join(out, "dmg", build.name + ".dmg");
    mkdirSync(dirname(dmg), { recursive: true });
    run("python3", ["installer/macos/build_dmg.py", "--app", app, "--output", dmg]);
    if (build.official) {
      run("codesign", [...sign, dmg]);
      notarize(dmg, dmg);
    }
  }
  return archive;
}

// The install directory can contain user files. Only remove files we shipped.
export function uninstallScript(folder, prefix = "") {
  let script = "";
  for (const item of readdirSync(folder, { withFileTypes: true })) {
    if (/[$"\r\n]/.test(item.name) || item.isSymbolicLink()) throw new Error("Unsafe NSIS entry");
    const path = prefix + "\\" + item.name;
    if (item.isDirectory()) script += uninstallScript(join(folder, item.name), path);
    script += (item.isDirectory() ? "RMDir" : "Delete") + ' "$INSTDIR' + path + '"\n';
  }
  return script;
}

function packageFiles(build, out, binaries, temp) {
  if (build.mac) return macPackage(build, out, binaries, temp);
  const folder = join(temp, "ArcRelay");
  stage(build, folder, binaries);
  const artifact = join(out, build.windows ? "nsis" : "linux", build.artifact);
  mkdirSync(dirname(artifact), { recursive: true });
  if (build.windows) {
    const remove = join(temp, "remove.nsh");
    writeFileSync(remove, uninstallScript(folder));
    const installed = join(env["ProgramFiles(x86)"] || env.ProgramFiles, "NSIS", "makensis.exe");
    run(env.MAKENSIS || (existsSync(installed) ? installed : "makensis"), [
      "/DVERSION=" + build.version,
      "/DOUTPUT=" + artifact,
      "/DSTAGE=" + folder,
      "/DREMOVE_FILES=" + remove,
      config.bundle.windows.nsis.template,
    ]);
  } else run("tar", ["-czf", artifact, "-C", temp, basename(folder)]);
  return artifact;
}

function main() {
  process.chdir(root);
  const { values: options } = parseArgs({
    options: {
      target: { type: "string" },
      bundles: { type: "string" },
      "no-bundle": { type: "boolean" },
      official: { type: "boolean" },
    },
  });
  const build = plan(
    options.target || run("rustc", ["--print", "host-tuple"], true),
    config.version,
  );
  build.official = options.official;
  build.bundles = options.bundles?.split(",") ?? [
    build.mac ? "app" : build.windows ? "nsis" : "tar",
  ];
  const allowed = build.mac ? ["app", "dmg"] : build.windows ? ["nsis"] : ["tar"];
  if (!build.bundles.every((b) => allowed.includes(b)))
    throw new Error("Unsupported bundle format");
  if (env.ARCRELAY_UPDATER_ENDPOINT && new URL(env.ARCRELAY_UPDATER_ENDPOINT).protocol !== "https:")
    throw new Error("HTTPS updater endpoint required");
  if (build.official) env.ARCRELAY_REQUIRE_SNIPTRA = "1";
  env.ARCRELAY_TARGET = env.SNIPTRA_SIDECAR_TARGET = build.target;
  env.ARCRELAY_BUILD_VERSION = build.version;
  run(process.execPath, [env.npm_execpath, "run", "prepare:desktop"]);
  const dir = JSON.parse(
    run("cargo", ["metadata", "--locked", "--no-deps", "--format-version=1"], true),
  ).target_directory;
  const release = (target) => join(dir, options.target ? target : "", "release");
  const binaries = build.architectures.map((target) => {
    run("cargo", [
      "build",
      "--locked",
      "--release",
      "-p",
      "arcrelay-desktop",
      ...(options.target ? ["--target", target] : []),
    ]);
    return join(release(target), "arcrelay-desktop" + build.ext);
  });
  if (build.windows && build.official) {
    // Exercise the actual executable and Windows loader before signing an installer.
    run(binaries[0], ["--arcrelay-host-smoke"], false, false, 30_000);
  }
  if (options["no-bundle"]) return;
  const temp = mkdtempSync(join(tmpdir(), "arcrelay-bundle-"));
  try {
    const artifact = packageFiles(build, join(release(build.target), "bundle"), binaries, temp);
    if (build.official)
      run(
        "cargo",
        ["run", "--locked", "--manifest-path", "ci/update-sign/Cargo.toml", "--", artifact],
        false,
        true,
      );
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}
if (process.argv[1] && resolve(process.argv[1]) === script) main();
