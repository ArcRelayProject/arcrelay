# Native desktop windows

The desktop host starts the same executable with `--arcrelay-rune-ui` before normal CLI and service initialization in the child. This gives Rune its own process main thread for native events. One resident UI process handles the main window, clipboard picker, text and image editors, transfer popover, permission guide, continuous paste HUD and gaze calibration windows. Privacy masks use Rune-drawn content on native overlay surfaces to preserve the platform window level and input behavior.

The host keeps Tauri for single-instance handling, system integrations, notifications, shortcuts, the tray and updates. The desktop configuration creates no WebView. The host still links Tauri's runtime dependencies, so the platform build prerequisites still apply. Web Files is a separate browser client. The Svelte desktop views remain available for comparison with the native UI.

## Code map

- `src/native_ui.rs` tracks window identities and visibility. The host and its child exchange length-prefixed messages on inherited pipes. Reserve the child's standard output for the protocol. Closing the host ends the UI event loop. Unexpected loss of the UI pipe also terminates the host.
- `src/native_commands.txt` lists the allowed command paths. `build.rs` generates dispatch from the Rust signatures. Keep command authorization and clipboard access checks in the host. Add a test when changing a command's argument names or result shape.
- `rune-ui/src/runtime.rs` owns window creation, focus, event delivery and redraws. The `clipboard`, `main_window` and `auxiliary` modules own view state.
- `rune-ui/src/preview.rs` lays out sanitized clipboard HTML with Blitz and paints it to a bounded CPU pixel buffer. Selection uses the document layout. Previews have no JavaScript runtime or network provider. External resources and browser-specific styling may look different from their source.
- `rune-ui/src/promises.rs` requests remote files on drop and delivers them from local staging. The UI protocol carries paths, not file contents.

## Checks

From the integration workspace, use the pinned toolchain and run the following commands.

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo test --locked -p arcrelay-desktop --bin arcrelay-desktop
cargo test --locked -p arcrelay-rune-ui --lib --features headless
```

The regular tests use synthetic data. To capture PNGs and view trees, set the output directory explicitly.

```sh
ARCRELAY_RUNE_SCREENSHOTS=/tmp/arcrelay-scenes \
ARCRELAY_RUNE_AUX_SCREENSHOTS=/tmp/arcrelay-aux \
cargo test --locked -p arcrelay-rune-ui --features headless --lib capture_
```

To compare the picker, actions and device settings against Svelte, run the following from the desktop repository with Playwright Chromium installed. Run the native capture command above again using the same directory. The picker test reads the browser mock's entries, labels, thumbnails and HTML, and preserves relative timestamps. Each reference ends in `-svelte.png` and the native capture has the same stem without that suffix. Use a clean directory for independent mock captures.

```sh
ARCRELAY_RUNE_SCREENSHOTS=/tmp/arcrelay-scenes \
npx playwright test --config playwright.visual.config.ts rune-reference.spec.ts
```

The opt-in window test requires an interactive desktop. It opens real windows, answers commands with synthetic data and measures through the first drawn frame. The first interval includes process initialization. Later intervals measure a warm UI. Neither timing includes the real clipboard database or global shortcut path.

```sh
ARCRELAY_RUNE_SMOKE=1 cargo test --locked -p arcrelay-rune-ui --test native_windows
```

## Release verification

Check light and dark themes at the same logical dimensions, scale and locale as the Svelte reference. Compare long labels, missing thumbnails, HTML selection, keyboard navigation and IME composition. Exercise paste back into another application, pinned windows, editor drafts after a lock, continuous paste, and multi-monitor placement. Verify that overlays remain above protected windows without taking focus. Check file delivery to external applications, pairing and transfers between real peers, printer access and camera calibration on supported platforms. A successful frame test alone cannot establish parity for these interactions.
