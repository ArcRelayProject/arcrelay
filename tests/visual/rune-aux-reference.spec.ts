import { expect, test } from "@playwright/test";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const directory = process.env.ARCRELAY_AUX_REFERENCE_DIR;
const origin = process.env.ARCRELAY_AUX_VITE_ORIGIN;

type Scene = {
  id: string;
  path: string;
  width: number;
  height: number;
  snapshot: { kind: "text" | "image"; text: string | null } | null;
  gazeFlow: Record<string, unknown> | null;
};

test.use({ colorScheme: "light", locale: "zh-CN", deviceScaleFactor: 2, reducedMotion: "reduce" });

// Use capture_auxiliary_reference_states to generate matching Rune screenshots
// and a manifest, then run this spec with the same directory and a Vite origin.
test("captures the original Svelte auxiliary scenes with matching Rune data", async ({ page }) => {
  test.skip(!directory || !origin, "Auxiliary reference output and Vite origin not configured");
  if (!directory || !origin) return;
  const output = join(directory, "svelte");
  await mkdir(output, { recursive: true });
  const scenes: Scene[] = JSON.parse(await readFile(join(directory, "scenes.json"), "utf8"));
  expect(scenes).toHaveLength(10);
  const gazeScenes = Object.fromEntries(
    scenes.filter((scene) => scene.gazeFlow).map((scene) => [scene.id, scene.gazeFlow]),
  );
  await page.addInitScript((flows) => {
    const id = new URL(location.href).searchParams.get("referenceScene") ?? "";
    if (location.pathname !== "/gaze-calibration.html" || !flows[id]) return;
    const callbacks = new Map<number, (event: unknown) => void>();
    let handler = 0;
    const update = (payload: unknown) =>
      callbacks.get(handler)?.({
        id: handler,
        event: "gaze-calibration-flow",
        payload,
      });
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        metadata: {
          currentWindow: { label: "gaze-calibration-0" },
          currentWebview: { label: "gaze-calibration-0" },
        },
        transformCallback(callback: (event: unknown) => void) {
          const id = callbacks.size + 1;
          callbacks.set(id, callback);
          return id;
        },
        async invoke(command: string, args: Record<string, unknown>) {
          if (command === "plugin:event|listen" && args.event === "gaze-calibration-flow") {
            handler = Number(args.handler);
            update(flows[id]);
            return handler;
          }
          if (command === "request_gaze_calibration_cancel") {
            document.documentElement.dataset.referenceCancel = JSON.stringify(args);
          }
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: {
        unregisterListener(_event: string, id: number) {
          callbacks.delete(id);
        },
      },
    });
    window.addEventListener("reference-gaze-flow", (event) => {
      update((event as CustomEvent).detail);
    });
  }, gazeScenes);
  for (const scene of scenes) {
    await test.step(scene.id, async () => {
      const url = new URL(scene.path, origin);
      url.searchParams.set("visual", "1");
      url.searchParams.set("lang", "zhCn");
      url.searchParams.set("theme", "light");
      if (scene.gazeFlow) url.searchParams.set("referenceScene", scene.id);
      await page.setViewportSize({ width: scene.width, height: scene.height });
      await page.unrouteAll({ behavior: "wait" });
      if (scene.snapshot) {
        await page.route(/\/src\/clipboard\/editor\/mock\.ts(?:\?.*)?$/, (route) =>
          route.fulfill({
            contentType: "application/javascript",
            body: `
              export async function snapshot() {
                return ${JSON.stringify(scene.snapshot)};
              }
              export async function preview(source, format) {
                return { source, format, safeHtml: null, renderLimited: false };
              }
              export async function save() { return 279; }
              export async function copy() {}
            `,
          }),
        );
      }
      await page.goto(url.href);
      if (!scene.snapshot && !scene.gazeFlow) {
        await expect(page.locator("html")).toHaveAttribute("data-visual-ready", "true");
      }
      if (scene.id.startsWith("tray-")) {
        // The preview CSS adds a browser page margin around the native panel.
        await page.evaluate(() => document.documentElement.classList.remove("tray-preview"));
        await page.addStyleTag({ content: ".preview-action { display: none; }" });
      }
      const selector = {
        "editor-text": ".cm-merge-b .cm-content",
        "editor-image": ".image-canvas",
        "permission-missing": ".permission-card",
        "permission-settings": ".drag-guide",
        "tray-hover": ".tray-panel",
        "tray-choose": ".tray-panel",
        "gaze-waiting": ".waiting",
        "gaze-calibrating": ".target",
        "gaze-paused": ".pause-card",
        "gaze-transition": ".transition-card",
      }[scene.id]!;
      await expect(page.locator(selector)).toBeVisible();
      await page.evaluate(async () => {
        await document.fonts.ready;
      });
      if (scene.gazeFlow) {
        await expect(page.locator("body")).toHaveCSS("margin-top", "0px");
      }
      if (scene.snapshot?.kind === "text") {
        await expect(page.locator(selector)).toContainText("把文件发送到附近设备");
      }
      if (scene.snapshot?.kind === "image") {
        await expect(page.locator(".image-canvas canvas").first()).toBeVisible();
        await expect(page.locator(".error-message")).toHaveCount(0);
        await expect(page.getByRole("button", { name: "44%", exact: true })).toBeVisible();
      }
      if (scene.id === "tray-choose") {
        await expect(page.getByText("设计稿.zip", { exact: true })).toBeVisible();
        await expect(page.getByText("办公室 MacBook Pro", { exact: true })).toBeVisible();
      }
      const bounds = await page.evaluate(() => {
        const selectors = [
          ".editor-shell",
          ".editor-header",
          ".editor-toolbar",
          ".editor-subtoolbar",
          ".editor-footer",
          ".cm-merge-b .cm-content",
          ".image-tools",
          ".image-canvas",
          ".image-properties",
          ".image-hint",
          ".permission-window",
          ".header",
          ".drag-guide",
          ".permission-card",
          ".steps",
          "footer",
          ".tray-panel",
          ".panel-header",
          ".panel-content",
          ".panel-actions",
          ".device-section",
          ".drop-target",
          ".brand",
          ".screen-label",
          ".progress-track",
          ".target",
          ".instruction",
          ".counter",
          ".pause-card",
          ".transition-card",
          ".monitor-flow",
          ".waiting",
        ];
        return Object.fromEntries(
          selectors.flatMap((selector) => {
            const element = document.querySelector(selector);
            return element ? [[selector, element.getBoundingClientRect().toJSON()]] : [];
          }),
        );
      });
      await writeFile(join(output, scene.id + ".json"), JSON.stringify(bounds, null, 2));
      await page.screenshot({
        path: join(output, scene.id + ".png"),
        animations: "disabled",
        omitBackground: scene.id.startsWith("tray-"),
      });

      if (scene.id === "editor-text") {
        await page.getByRole("button", { name: "修改对比", exact: true }).click();
        await expect(page.locator(".cm-merge-a .cm-content")).toContainText("把文件发送到附近设备");
        await expect(page.locator(".cm-merge-b .cm-content")).toContainText("把文件发送到附近设备");
      } else if (scene.id === "editor-image") {
        await page.getByRole("button", { name: "裁剪", exact: true }).click();
        await page.getByRole("button", { name: "裁剪比例" }).click();
        await expect(page.getByRole("option", { name: "1 : 1", exact: true })).toBeVisible();
      } else if (scene.id === "tray-choose") {
        await expect(page.getByRole("button", { name: "选择接收设备" })).toBeDisabled();
        await page.getByText("办公室 MacBook Pro", { exact: true }).click();
        await expect(page.getByRole("radio", { name: /办公室 MacBook Pro/ })).toBeChecked();
        await expect(page.getByRole("button", { name: "发送到 办公室 MacBook Pro" })).toBeEnabled();
      } else if (scene.id === "gaze-calibrating" && scene.gazeFlow) {
        const flow = scene.gazeFlow;
        await page.evaluate(
          (detail) => {
            window.dispatchEvent(new CustomEvent("reference-gaze-flow", { detail }));
          },
          { ...flow, stage: "paused" },
        );
        await expect(page.locator(".pause-card")).toBeVisible();
        await page.evaluate((detail) => {
          window.dispatchEvent(new CustomEvent("reference-gaze-flow", { detail }));
        }, flow);
        await expect(page.locator(".pause-card")).toHaveCount(0);
        await expect(page.locator(".counter")).toHaveText("8 / 15");
        await page.keyboard.press("Escape");
        await expect(page.locator("html")).toHaveAttribute(
          "data-reference-cancel",
          JSON.stringify({
            sessionId: flow.sessionId,
            sourceDeviceId: flow.sourceDeviceId,
          }),
        );
      }
    });
  }
});
