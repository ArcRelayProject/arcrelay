import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const source = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the actual app mounts the staged workspace and incoming requests do not navigate", () => {
  const app = source("./App.svelte");
  assert.match(
    app,
    /loadTransferPage = createCachedLoader\(\s*async \(\) => \(await import\("\.\/TransferWorkspace\.svelte"\)\)/,
  );
  assert.doesNotMatch(app, /if \(page !== "workflows"\) page = "transfer"/);
});

test("native file drops call staging only and no recipient is implicitly selected", () => {
  const workspace = source("../../rune-ui/src/main_window/transfer.rs");
  const dropHandler = workspace.split(".on_drop_files(")[1]?.split(".on_drop_hover(")[0];
  assert.ok(dropHandler);
  assert.match(dropHandler, /inspect_transfer_files\(json!\(paths\)\)/);
  assert.doesNotMatch(dropHandler, /sendTransfer|sendTo|peer/);
  assert.doesNotMatch(workspace, /peers\[0\]|devices\[0\]|selectedPeer|selectedDevice/);
});

test("the metadata command is registered and uses a local blocking worker only", () => {
  const command = source("../../src/commands/transfer.rs")
    .split("pub async fn inspect_transfer_files")[1]
    ?.split("#[arcrelay_desktop_ipc::command]")[0];
  assert.ok(command);
  assert.match(command, /spawn_blocking\(move \|\| draft::inspect_paths\(paths\)\)/);
  assert.doesNotMatch(command, /backend|transfer_service|send_transfer/);
  assert.match(source("../../src/native_commands.txt"), /^commands::inspect_transfer_files$/m);
  assert.match(source("../../rune-ui/src/main_window/transfer.rs"), /"inspect_transfer_files"/);
});

test("notification clicks route to the exact incoming request", () => {
  const app = source("./App.svelte");
  const host = source("../../src/desktop_notification.rs");
  const main = source("../../rune-ui/src/main_window/mod.rs");
  const workspace = source("./TransferWorkspace.svelte");
  assert.match(host, /emit\("open-transfer-request"/);
  assert.match(main, /"take_pending_transfer_request"/);
  assert.match(main, /self\.open_transfer_task\(&id\)/);
  assert.match(app, /openTransferRequest\(transferId\)/);
  assert.match(app, /openRequest=\{transferOpenRequest\}/);
  assert.match(workspace, /openPanel\(\{ type: ["']incoming["'], id: openRequest\.transferId \}\)/);
});

test("incoming requests expose cancellation and close stale drawers", () => {
  const workspace = source("./TransferWorkspace.svelte");
  assert.match(workspace, /class="icon-button dismiss-request"/);
  assert.match(workspace, /taskAction\(request, ["']cancel["']\)/);
  assert.match(workspace, /previousRequest\?\.status === ["']awaitingApproval["']/);
  assert.match(workspace, /nextRequest\?\.status !== ["']awaitingApproval["']/);
});
