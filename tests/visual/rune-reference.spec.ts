import { expect, test } from "@playwright/test";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

// Never read the system clipboard. Use the same browser-only mock as the visual tests.
const directory = process.env.ARCRELAY_RUNE_SCREENSHOTS;
test.skip(!directory, "Set ARCRELAY_RUNE_SCREENSHOTS to capture Svelte references");
test.use({ deviceScaleFactor: 2 });

for (const theme of ["light", "dark"]) {
  test(`Rune reference surfaces in ${theme} mode`, async ({ page }) => {
    test.setTimeout(100_000);
    const output = directory!;
    await mkdir(output, { recursive: true });
    const query = `visual=1&lang=zhCn&theme=${theme}`;
    await page.emulateMedia({ colorScheme: theme as "light" | "dark", reducedMotion: "reduce" });
    await page.setViewportSize({ width: 588, height: 868 });
    await page.goto(`/clipboard.html?${query}`);
    await expect(
      page.getByText("https://www.arcrelay.app/clipboard", { exact: true }).first(),
    ).toBeVisible();
    const fixture = await page.evaluate(async () => {
      const file = "/src/clipboard/bridge.mock.ts";
      const { clipboardBridge: bridge } = await import(file);
      const history = await bridge.history({
        search: "",
        kind: null,
        favoriteOnly: false,
        cursor: null,
      });
      const rows: Record<number, string> = {};
      for (const item of history.entries) {
        if (item.kind === "html") rows[item.id] = await bridge.htmlPreview(item);
        if (item.kind !== "image") continue;
        const source = await bridge.thumbnail(item.id);
        if (!source) continue;
        const image = new Image();
        image.src = source;
        await image.decode();
        const canvas = document.createElement("canvas");
        canvas.width = image.naturalWidth;
        canvas.height = image.naturalHeight;
        canvas.getContext("2d")!.drawImage(image, 0, 0);
        rows[item.id] = canvas.toDataURL();
      }
      return { history, rows, labels: await bridge.labels(), now: Date.now() };
    });
    await writeFile(join(output, `clipboard-${theme}-fixture.json`), JSON.stringify(fixture));
    for (const [scene, url, visible] of [
      ["clipboard", "", "截图工具"],
      ["actions", "page=actions", "启动开发环境"],
      ["settings", "page=settings&settingsTab=connection", "我的 iPhone"],
      ["automations-history", "page=automations&automationScenario=dashboard", ""],
      ["automations-dashboard", "page=automations&automationScenario=dashboard", ""],
      ...["notifications", "transfer", "printers", "files", "privacy", "input", "automations"].map(
        (name) => [name, "page=" + name, ""],
      ),
      ...["general", "files", "clipboard", "screenshot", "notifications", "agent"].map((tab) => [
        "settings-" + tab,
        "page=settings&settingsTab=" + tab,
        "",
      ]),
    ]) {
      if (url) {
        await page.setViewportSize({ width: 1180, height: 760 });
        await page.goto(`/?${query}&${url}`);
      }
      if (scene === "settings-files") {
        await page.getByRole("button", { name: "文件共享", exact: true }).click();
        await expect(page.getByText("设计交付", { exact: true })).toBeVisible();
        await expect(page.getByText("公共素材", { exact: true })).toBeVisible();
      }
      if (scene.startsWith("automations")) {
        // The desktop app never renders the browser mock data notice.
        await page.addStyleTag({ content: ".au-preview-notice { display: none !important; }" });
        if (scene === "automations-history") {
          await page.getByRole("button", { name: /^活动记录/ }).click();
          await expect(page.getByRole("heading", { name: "活动记录", exact: true })).toBeVisible();
        }
      }
      if (visible) await expect(page.getByText(visible, { exact: true }).first()).toBeVisible();
      if (url) {
        await expect(page.locator("html")).toHaveAttribute("data-visual-ready", "true");
        await expect(page.locator("main.loading-state")).toHaveCount(0);
        const responses = await page.evaluate(async (scene) => {
          const file = "/src/bridge.mock.ts";
          const { bridge } = await import(file);
          const common = ["get_bootstrap_state", "get_app_settings", "get_runtime_modules"];
          const reads: Record<string, string[]> = {
            notifications: ["list_notifications"],
            transfer: ["get_transfer_state"],
            printers: [
              "get_printer_sharing_state",
              "get_print_job_activity",
              "refresh_printer_sharing_state",
            ],
            files: ["get_remote_file_state", "list_remote_file_transfers", "list_system_folders"],
            input: ["get_input_runtime_snapshot"],
            automations: [
              "list_automations",
              "list_automation_activities",
              "automation_capabilities",
            ],
            settings: ["get_log_status"],
            "settings-general": ["get_app_update_status", "get_log_status"],
            "settings-files": [
              "get_local_file_shares",
              "get_web_gateway_status",
              "list_system_folders",
            ],
            "settings-clipboard": [
              "get_clipboard_sensitive_settings",
              "get_clipboard_retention_days",
            ],
            "settings-notifications": ["get_sound_mute_until", "list_automations"],
            "settings-agent": ["list_mcp_clients", "list_mcp_configuration_changes"],
          };
          const calls: Record<string, unknown> = {};
          for (const command of [
            ...common,
            ...(reads[scene.startsWith("automations-") ? "automations" : scene] ?? []),
          ]) {
            const method = command.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase());
            calls[command] = await bridge[method]();
          }
          if (scene.startsWith("automations"))
            calls.check_automations = await bridge.checkAutomations(
              calls.list_automations,
              calls.automation_capabilities,
            );
          if (scene === "files") {
            const { devices } = await bridge.getRemoteFileState();
            const shares = await bridge.listRemoteFileShares(devices[0].id);
            calls.list_remote_file_shares = shares;
            calls.sampleFolder = "设计资料";
            const pages: Record<string, unknown> = {};
            for (const path of ["", "设计资料"]) {
              pages[path] = await bridge.listRemoteDirectory(devices[0].id, shares[0].id, path);
            }
            calls.list_remote_directory = pages;
          }
          if (scene === "actions") {
            const state = await bridge.getBootstrapState();
            calls.get_action_output = await bridge.getActionOutput(state.actions[0].id);
          }
          return calls;
        }, scene);
        await writeFile(
          join(output, scene + "-" + theme + "-fixture.json"),
          JSON.stringify(responses),
        );
      }
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(Array.from(document.images, (img) => img.decode().catch(() => {})));
      });
      // Exclude the browser-only 24px surround around the picker.
      const surface = url ? page : page.locator("#clipboard-root");
      await surface.screenshot({
        path: join(output, `${scene}-${theme}-svelte.png`),
        animations: "disabled",
        caret: "hide",
      });
      if (scene === "automations-dashboard") {
        await page
          .locator(".au-inspector")
          .getByRole("button", { name: "编辑", exact: true })
          .click();
        const editor = page.locator(".au-editor-main");
        await expect(editor).toBeVisible();
        await expect(editor.getByRole("textbox", { name: "自动化名称", exact: true })).toHaveValue(
          "会议模式",
        );
        const extra = await page.evaluate(async () => {
          const file = "/src/bridge.mock.ts";
          const { bridge } = await import(file);
          const rules = await bridge.listAutomations();
          return {
            list_installed_apps: await bridge.listInstalledApps(false),
            check_automation: await bridge.checkAutomation(rules[0]),
          };
        });
        const original = JSON.parse(
          await readFile(join(output, scene + "-" + theme + "-fixture.json"), "utf8"),
        );
        for (const step of ["edit", "trigger", "conditions", "check"]) {
          if (step === "trigger") await editor.locator(".au-section-toggle").nth(0).click();
          if (step === "conditions") await editor.locator(".au-section-toggle").nth(1).click();
          if (step === "check") {
            await page
              .locator(".au-sticky-footer")
              .getByRole("button", { name: "保存", exact: true })
              .click();
            await expect(page.locator(".au-check-grid")).toBeVisible();
          }
          // Compare the same viewport regardless of automatic focus scrolling.
          if (step !== "check") {
            await editor.evaluate((element) => element.scrollTo({ top: 0, behavior: "instant" }));
          }
          const stem = "automations-" + step + "-" + theme;
          await writeFile(
            join(output, stem + "-fixture.json"),
            JSON.stringify({ ...original, ...extra }),
          );
          await page.screenshot({
            path: join(output, stem + "-svelte.png"),
            animations: "disabled",
            caret: "hide",
          });
        }
      }
      if (scene === "clipboard") {
        for (const id of [102, 103]) {
          await page
            .locator(`[data-clipboard-id="${id}"] .clipboard-row`)
            .click({ modifiers: ["ControlOrMeta"] });
        }
        await expect(page.locator(".clipboard-row.multi-selected")).toHaveCount(2);
        await expect(page.getByRole("toolbar", { name: "多选操作" })).toBeVisible();
        await page.mouse.move(0, 0);
        await surface.screenshot({
          path: join(output, `clipboard-selection-${theme}-svelte.png`),
          animations: "disabled",
          caret: "hide",
        });
      }
      if (scene === "settings-files" && theme === "light") {
        for (const [key, label, title] of [
          ["gateway", "管理", "浏览器访问设置"],
          ["access", "管理访问", "管理“设计交付”访问"],
        ]) {
          await page.getByRole("button", { name: label, exact: true }).first().click();
          const dialog = page.getByRole("dialog");
          await expect(dialog.getByText(title, { exact: true })).toBeVisible();
          await page.screenshot({
            path: join(output, "sharing-" + key + "-svelte.png"),
            animations: "disabled",
            caret: "hide",
          });
          await dialog.getByRole("button", { name: "关闭", exact: true }).click();
          await expect(dialog).toHaveCount(0);
        }
      }
    }
  });
}
