import { expect, test } from "@playwright/test";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

// Never read the system clipboard. Use the same browser-only mock as the visual tests.
const directory = process.env.ARCRELAY_RUNE_SCREENSHOTS;
test.skip(!directory, "Set ARCRELAY_RUNE_SCREENSHOTS to capture Svelte references");
test.use({ deviceScaleFactor: 2 });

for (const theme of ["light", "dark"]) {
  test(`Rune reference surfaces in ${theme} mode`, async ({ page }) => {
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
    ]) {
      if (url) {
        await page.setViewportSize({ width: 1180, height: 760 });
        await page.goto(`/?${query}&${url}`);
      }
      await expect(page.getByText(visible, { exact: true }).first()).toBeVisible();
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
    }
  });
}
