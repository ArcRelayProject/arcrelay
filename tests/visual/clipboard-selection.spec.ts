import { expect, test } from "@playwright/test";

test("select all preserves the first choice across a large loaded history", async ({ page }) => {
  await page.route("**/src/clipboard/bridge.mock.ts", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      body: `${await response.text()}
const baseHistory = clipboardBridge.history;
clipboardBridge.history = async options => {
  const page = await baseHistory(options);
  const base = page.entries.find(item => item.kind === "text");
  const entries = Array.from({ length: 10000 }, (_, i) => ({
    ...base, id: i + 1000, preview: "record " + i
  }));
  return { ...page, entries, totalCount: entries.length, nextCursor: null };
};
clipboardBridge.appPins = async () => [];
`,
    });
  });
  await page.setViewportSize({ width: 700, height: 580 });
  await page.goto("/clipboard.html?lang=zhCn");
  const first = page.locator('[data-clipboard-id="1000"] .clipboard-row');
  const second = page.locator('[data-clipboard-id="1001"] .clipboard-row');
  if (process.env.ARCRELAY_PERF) {
    // Measure dispatch through Svelte's DOM update, excluding paint and IPC.
    await first.waitFor();
    const times = await first.evaluate(async (node) => {
      const samples: number[] = [];
      for (let round = 0; round <= 11; round++) {
        const start = performance.now();
        node.dispatchEvent(
          new KeyboardEvent("keydown", {
            key: "a",
            code: "KeyA",
            ctrlKey: true,
            cancelable: true,
            bubbles: true,
          }),
        );
        await Promise.resolve();
        if (!node.querySelector(".selection-order")) throw new Error("selection missing");
        if (round) samples.push(performance.now() - start);
        node.dispatchEvent(
          new KeyboardEvent("keydown", {
            key: "Escape",
            code: "Escape",
            cancelable: true,
            bubbles: true,
          }),
        );
        await Promise.resolve();
        if (node.querySelector(".selection-order")) throw new Error("selection not cleared");
      }
      return samples.sort((a, b) => a - b);
    });
    console.log("Select 10,000 loaded clipboard entries, keydown to DOM p50 (ms)", times[5]);
  }
  await second.click({ modifiers: ["Meta"] });
  await first.press("Control+a");
  await expect(second.locator(".selection-order")).toHaveText("1");
  await expect(first.locator(".selection-order")).toHaveText("2");
  await expect(page.getByText(/已选 10000 项/)).toBeVisible();
  await first.press("Escape");
  await expect(page.locator(".multi-selected")).toHaveCount(0);
  await expect(first).toHaveClass(/selected/);
});
