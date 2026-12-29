import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(resolve(root, path));
const config = JSON.parse(read("desktop.json"));
const nsis = config.bundle.windows.nsis;
const template = read(nsis.template).toString("utf8");
const hooks = read(nsis.installerHooks).toString("utf8");
// NSIS accepts mixed quote delimiters, but $" is not an escape. It leaves
// literal dollar signs in Explorer's command even when the installer builds.
assert.doesNotMatch(
  hooks,
  /\$"/,
  'Use literal double quotes inside single-quoted NSIS strings, or the NSIS $\\" escape',
);
const shareCommand = hooks
  .split("\n")
  .find((line) => line.includes("WriteRegStr") && line.includes("ArcRelay.Share\\command"));
assert.ok(shareCommand, "Explorer must have a Share with ArcRelay command");
const commandValue = shareCommand.match(/'([^']+)'\s*$/)?.[1];
assert.equal(
  commandValue,
  '"$INSTDIR\\${MAINBINARYNAME}.exe" --arcrelay-share-source windows-context-menu --arcrelay-share "%1"',
  "Explorer must quote both the installed executable and the selected file",
);
assert.ok(
  statSync(resolve(root, "binaries/windows-share")).isDirectory(),
  "The generated Windows Share Target resource directory must exist in clean checkouts",
);
assert.ok(
  statSync(resolve(root, "binaries/macos-share")).isDirectory(),
  "The generated macOS Share Extension directory must exist in clean checkouts",
);
assert.equal(
  config.bundle.macOS.files["PlugIns/ArcRelayShare.appex"],
  "binaries/macos-share/ArcRelayShare.appex",
  "The macOS Share Extension must be copied into the application PlugIns directory",
);
assert.equal(
  config.bundle.macOS.files["PlugIns/ArcRelayFiles.appex"],
  "binaries/macos-share/ArcRelayFiles.appex",
);
const fileProviderInfo = read("gen/apple-macos/ArcRelayFiles/Info.plist").toString("utf8");
assert.match(fileProviderInfo, /com\.apple\.fileprovider-nonui/);
assert.match(fileProviderInfo, /FileProviderExtension/);
const fileProviderEntitlements = read(
  "gen/apple-macos/ArcRelayFiles/ArcRelayFiles.entitlements",
).toString("utf8");
assert.match(fileProviderEntitlements, /group\.com\.arcrelay\.shared/);
assert.match(fileProviderEntitlements, /com\.apple\.security\.network\.client/);
const appEntitlements = read("gen/apple-macos/ArcRelay/ArcRelay.entitlements").toString("utf8");
assert.match(
  appEntitlements,
  /<key>com\.apple\.security\.device\.camera<\/key>\s*<true\/>/,
  "The hardened macOS application must retain camera access",
);
assert.equal(
  nsis.installMode,
  "currentUser",
  "Changing install scope requires an upgrade/migration review",
);
assert.equal(
  config.identifier,
  "com.arcrelay.desktop",
  "Keep the existing application/data identity",
);

const resources = read("native/windows.rc").toString("utf8");
assert.match(resources, /^1\s+24\s+"native\/windows\.manifest"$/m);
const windowsManifest = read("native/windows.manifest").toString("utf8");
assert.match(windowsManifest, /name="Microsoft\.Windows\.Common-Controls"\s+version="6\.0\.0\.0"/);
assert.match(windowsManifest, /publicKeyToken="6595b64144ccf1df"/);

const msixManifest = read("installer/msix/AppxManifest.xml.in").toString("utf8");
for (const placeholder of [
  "@IDENTITY_NAME@",
  "@PUBLISHER@",
  "@PUBLISHER_DISPLAY_NAME@",
  "@PACKAGE_VERSION@",
  "@PROCESSOR_ARCHITECTURE@",
]) {
  assert.match(msixManifest, new RegExp(placeholder), `MSIX manifest is missing ${placeholder}`);
}
assert.match(
  msixManifest,
  /MinVersion="10\.0\.19041\.0"/,
  "uap10 activation attributes require Windows 10 2004 or newer",
);
assert.match(
  msixManifest,
  /Executable="ArcRelay\.exe"[\s\S]*uap10:RuntimeBehavior="packagedClassicApp"/,
  "The main MSIX application must retain classic desktop behavior",
);
assert.equal(
  (msixManifest.match(/<Application\b/g) ?? []).length,
  1,
  "The Store package must expose one visible application and must not declare a hidden headless application",
);
assert.doesNotMatch(
  msixManifest,
  /AppListEntry="none"/,
  'Store packages using AppListEntry="none" require the unavailable HeadlessAppBypass waiver',
);
assert.match(
  msixManifest,
  /<uap:Extension[\s\S]*Category="windows\.shareTarget"[\s\S]*Executable="system-share\\windows\\ArcRelay\.ShareTarget\.exe"/,
  "The Store package must launch the Windows Share Target helper from the main application extension",
);
assert.match(
  msixManifest,
  /<rescap:Capability Name="runFullTrust" \/>/,
  "Packaged desktop applications require the runFullTrust capability",
);
const msixScript = read("scripts/build-msix.ps1").toString("utf8");
assert.doesNotMatch(
  msixScript,
  /MakeAppx[^\n]*\/nv/i,
  "Store packages must keep MakeAppx semantic validation enabled",
);
const shareApplicationManifest = read("native/windows-share/app.manifest.in").toString("utf8");
assert.match(
  shareApplicationManifest,
  /packageName="@PACKAGE_NAME@"/,
  "The Share Target executable identity must be supplied by its containing package",
);

for (const path of ["Info.plist", "gen/apple-macos/ArcRelay/Info.plist"]) {
  const infoPlist = read(path).toString("utf8");
  assert.match(
    infoPlist,
    /<key>NSLocalNetworkUsageDescription<\/key>\s*<string>[^<]+<\/string>/,
    `${path} must explain why ArcRelay needs local-network access`,
  );
  assert.match(
    infoPlist,
    /<key>NSBonjourServices<\/key>\s*<array>\s*<string>_arcrelay\._udp<\/string>\s*<\/array>/,
    `${path} must declare the ArcRelay Bonjour service`,
  );
}
const xcodeProject = read("gen/apple-macos/project.yml").toString("utf8");
assert.match(
  xcodeProject,
  /NSLocalNetworkUsageDescription:\s*\S/,
  "The generated macOS project must preserve the local-network usage description",
);
assert.match(
  xcodeProject,
  /NSBonjourServices:\s*\n\s*- _arcrelay\._udp/,
  "The generated macOS project must preserve the ArcRelay Bonjour service",
);

function bitmapSize(path) {
  const bytes = read(path);
  assert.equal(bytes.toString("ascii", 0, 2), "BM", `${path} is not a Windows bitmap`);
  // Match NSIS's LoadImageCanLoadFile restrictions. A valid top-down BMP
  // otherwise passes dimensions/bpp checks but is omitted from the installer.
  assert.equal(bytes.readUInt32LE(14), 40, `${path} must use BITMAPINFOHEADER`);
  assert.ok(
    bytes.readInt32LE(22) > 0,
    `${path} must store rows bottom-up; run normalize-installer-bitmaps.mjs`,
  );
  assert.equal(bytes.readUInt16LE(26), 1, `${path} must have one color plane`);
  assert.equal(bytes.readUInt16LE(28), 24, `${path} must be a 24-bit bitmap`);
  assert.equal(bytes.readUInt32LE(30), 0, `${path} must be uncompressed RGB`);
  return [bytes.readInt32LE(18), bytes.readInt32LE(22)];
}
function pngSize(path) {
  const bytes = read(path);
  assert.equal(bytes.toString("hex", 0, 8), "89504e470d0a1a0a", `${path} is not a PNG`);
  return [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
}
assert.deepEqual(bitmapSize(nsis.headerImage), [300, 114]);
assert.deepEqual(bitmapSize(nsis.sidebarImage), [328, 628]);
for (const path of [nsis.installerIcon, nsis.uninstallerIcon, nsis.installerHooks]) read(path);

assert.ok(template.includes("!insertmacro NSIS_HOOK_POSTINSTALL"));
assert.ok(template.includes("!insertmacro NSIS_HOOK_POSTUNINSTALL"));
assert.ok(template.includes("RequestExecutionLevel user"));
assert.ok(template.includes(config.identifier));
for (const flag of ["/P", "/UPDATE", "/R"]) {
  assert.ok(template.includes('${GetOptions} $1 "' + flag + '"'), "Missing updater flag " + flag);
}
assert.ok(template.includes('"InstallLocation"'));
assert.ok(template.includes('!include /CHARSET=UTF8 "${REMOVE_FILES}"'));
assert.doesNotMatch(template, /RMDir\s+\/r\s+"?\$INSTDIR/i);
let keys;
for (const language of nsis.languages) {
  const contents = read(nsis.customLanguageFiles[language]).toString("utf8");
  const translated = [...contents.matchAll(/^LangString (\w+) /gm)].map((match) => match[1]);
  assert.equal(
    new Set(translated).size,
    translated.length,
    `${language} has duplicate translations`,
  );
  const sorted = translated.sort();
  if (keys) assert.deepEqual(sorted, keys, "Installer languages must expose the same messages");
  keys = sorted;
  for (const [, key] of template.matchAll(/\$\(([A-Za-z]\w*)\)/g)) {
    assert.ok(translated.includes(key), `${language} is missing ${key}`);
  }
}

const dmg = config.bundle.macOS.dmg;
const size = [dmg.windowSize.width, dmg.windowSize.height];
assert.deepEqual(pngSize(dmg.background), size, "DMG artwork must fit the Finder window");
assert.deepEqual(
  pngSize(dmg.background.replace(/\.png$/, "@2x.png")),
  size.map((v) => v * 2),
);
for (const point of [dmg.appPosition, dmg.applicationFolderPosition]) {
  assert.ok(
    point.x >= 64 && point.x <= size[0] - 64 && point.y >= 240 && point.y <= 340,
    "DMG icons must stay inside the artwork’s clear interaction area",
  );
}
console.log("Installer assets, translations, identity and native installer are valid.");
