# Native desktop windows

The desktop host starts the same executable with `--arcrelay-rune-ui` before normal CLI and service initialization in the child. This gives Rune its own process main thread for native events. One resident UI process handles the main window, clipboard picker, text and image editors, transfer popover, permission guide, continuous paste HUD and gaze calibration windows. Privacy masks use Rune-drawn content on native overlay surfaces to preserve the platform window level and input behavior.

The Rust host runs a windowless tao event loop. It dispatches native commands, owns the Tokio runtime and routes events to the Rune child. The Svelte desktop views use browser fixtures for visual comparisons. Web Files remains a separate browser client.

## Code map

- `src/native_ui.rs` tracks window identities and visibility. The host and its child exchange length-prefixed messages on inherited pipes. Reserve the child's standard output for the protocol. Closing the host ends the UI event loop. Unexpected loss of the UI pipe also terminates the host.
- `src/native_commands.txt` lists the allowed command paths. `build.rs` generates dispatch from the Rust signatures. Keep command authorization and clipboard access checks in the host. Add a test when changing a command's argument names or result shape.
- Keep Rune’s `layer-effects` feature enabled for the picker’s multi-selection toolbar and modal backdrops. Headless capture exercises the rendering pass that registers these effects.
- `rune-ui/src/runtime.rs` owns window creation, focus, event delivery and redraws. The `clipboard`, `main_window` and `auxiliary` modules own view state.
- `rune-ui/src/preview.rs` lays out sanitized clipboard HTML with Blitz and paints it to a bounded CPU pixel buffer. Selection uses the document layout. Previews have no JavaScript runtime or network provider. External resources and browser-specific styling may look different from their source.
- `rune-ui/src/promises.rs` requests remote files on drop and delivers them from local staging. The UI protocol carries paths, not file contents.

## Packaging

The native release entry point is `scripts/package-desktop.mjs`. It reads `desktop.json`, prepares Web Files, system sharing and Sniptra, and calls Cargo. The Windows jobs require NSIS 3 and the Windows SDK. The macOS jobs require Xcode and Python 3.10+ with the pinned DMG tools. Official packages require the existing Minisign private key through `ARCRELAY_SIGNING_PRIVATE_KEY` or `ARCRELAY_UPDATER_PRIVATE_KEY_FILE`. The release signer checks the result against `src/app_update/public.key`. Keep that public key and the existing manifest platform names stable across upgrades.

## Checks

From the integration workspace, use the pinned toolchain and run the following commands.

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo test --locked -p arcrelay-desktop --bin arcrelay-desktop
cargo test --locked -p arcrelay-rune-ui --lib --features headless
```

On a graphical runner, `cargo run --locked -p arcrelay-desktop -- --arcrelay-host-smoke` checks native dispatch, monitor enumeration and shutdown without opening the user profile. Windows release jobs also run this check on the compiled executable before bundling.

The regular tests use synthetic data. To capture PNGs and view trees, set the output directory explicitly.

```sh
ARCRELAY_RUNE_SCREENSHOTS=/tmp/arcrelay-scenes \
ARCRELAY_RUNE_AUX_SCREENSHOTS=/tmp/arcrelay-aux \
cargo test --locked -p arcrelay-rune-ui --features headless --lib capture_
```

For matched screenshots, first run the browser fixtures from the desktop repository with Playwright Chromium installed. These use mock data and never read the system clipboard. Keep the same output paths for the native pass. The separate sharing dialog tests require the settings fixture produced in the first step.

```sh
export ARCRELAY_RUNE_SCREENSHOTS=/tmp/arcrelay-scenes
export ARCRELAY_AUX_REFERENCE_DIR=/tmp/arcrelay-aux-reference
npx playwright test --config playwright.visual.config.ts rune-reference.spec.ts
ARCRELAY_SHARING_REFERENCE_DIR="$ARCRELAY_RUNE_SCREENSHOTS" \
ARCRELAY_RUNE_AUX_SCREENSHOTS=/tmp/arcrelay-aux \
cargo test --locked -p arcrelay-rune-ui --features headless --lib capture_
ARCRELAY_AUX_VITE_ORIGIN=http://127.0.0.1:1431 \
npx playwright test --config playwright.visual.config.ts rune-aux-reference.spec.ts
```

The main pass covers the picker, its multi-selection toolbar, actions, notifications, empty and populated automation lists, rule steps, triggers, conditions, preflight checks, activity history, privacy, transfers, files, printers, shared input and seven settings tabs in light and dark themes. The native capture replays the recorded command responses. Each browser reference ends in `-svelte.png` and the native capture has the same stem without that suffix. The picker retains relative timestamps and thumbnails. The browser-only automation notice is excluded. To narrow a native rerun, set `ARCRELAY_CAPTURE_FILTER` to comma-separated scene prefixes such as `automations,settings`.

The two sharing dialogs use `-svelte.png` and `-rune.png` suffixes. Text and image editors, both permission screens, two tray transfer states and four gaze calibration states use the same manifest under `ARCRELAY_AUX_REFERENCE_DIR`, with sibling `rune` and `svelte` directories. These twelve comparisons use the light theme. Keep screenshots out of source control. Use a fresh directory for independent mock captures.

The opt-in window test requires an interactive desktop. It opens real windows, answers commands with synthetic data and measures through the first drawn frame. The first interval includes process initialization. Later intervals measure a warm UI. Neither timing includes the real clipboard database or global shortcut path.

```sh
ARCRELAY_RUNE_SMOKE=1 cargo test --locked -p arcrelay-rune-ui --test native_windows
```

## Release verification

Check light and dark themes at the same logical dimensions, scale and locale as the Svelte reference. Compare long labels, missing thumbnails, HTML selection, keyboard navigation and IME composition. Exercise paste back into another application, pinned windows, editor drafts after a lock, continuous paste, and multi-monitor placement. Verify that overlays remain above protected windows without taking focus. Check file delivery to external applications, pairing and transfers between real peers, printer access and camera calibration on supported platforms. A successful frame test alone cannot establish parity for these interactions.
