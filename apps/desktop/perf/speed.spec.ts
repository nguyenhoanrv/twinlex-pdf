import { expect, type Page, test } from "@playwright/test";

/**
 * The longest time (ms) the window stood still during `action`, and until `done` holds. The limits are about five times what a laptop
 * needs, so that a slower CI machine passes. What must not depend on the machine is counted instead: rows built, pages drawn.
 */
async function freeze(page: Page, action: () => Promise<unknown>, done: () => Promise<unknown>): Promise<number> {
  await page.evaluate(() => {
    const w = window as unknown as { gap: number; watching: boolean };
    w.gap = 0;
    w.watching = true;
    let last = performance.now();
    const frame = () => {
      const now = performance.now();
      w.gap = Math.max(w.gap, now - last);
      last = now;
      if (w.watching) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  });
  await action();
  await done();
  await page.waitForTimeout(400); // work put off by a timer or an effect belongs to the action too
  return page.evaluate(() => {
    const w = window as unknown as { gap: number; watching: boolean };
    w.watching = false;
    return Math.round(w.gap);
  });
}

const report = (what: string, ms: number, limit: number) => {
  console.log(`${what}: ${ms} ms (giới hạn ${limit})`);
  expect.soft(ms, what).toBeLessThan(limit);
};

/** A list builds the rows near the window only, whatever the size of the book. */
const expectFewRows = async (page: Page, name: string) =>
  expect.soft(await page.getByRole("list", { name }).getByRole("listitem").count(), `số hàng dựng của ${name}`).toBeLessThan(60);

const rendered = (page: Page, side: "src" | "dst", n: number) =>
  page.locator(`[data-pane-scroll="${side}"] .page[data-page-number="${n}"][data-pt-ready]`);

async function openBook(page: Page) {
  await page.goto("");
  await page.getByText("Sách đo tốc độ").first().click();
  await expect(rendered(page, "src", 1)).toBeVisible({ timeout: 30_000 });
  await expect(rendered(page, "dst", 1)).toBeVisible({ timeout: 30_000 });
  await expect(page.locator(".pt-layer").first()).toBeAttached({ timeout: 30_000 });
  await page.waitForTimeout(1500);
}

const turnTo = (page: Page, n: number) =>
  page.evaluate((k) => {
    const pane = document.querySelector<HTMLElement>('[data-pane-scroll="src"]')!;
    pane.scrollTop = pane.querySelector<HTMLElement>(`.page[data-page-number="${k}"]`)!.offsetTop;
  }, n);

test("danh sách bên cạnh sách dài", async ({ page }) => {
  await openBook(page);
  const notes = page.getByRole("list", { name: "Highlight và ghi chú" });
  report(
    "mở tab Ghi chú",
    await freeze(
      page,
      () => page.getByRole("tab", { name: /^Highlight và ghi chú/ }).click(),
      () => notes.waitFor(),
    ),
    600,
  );
  await expectFewRows(page, "Highlight và ghi chú");
  report(
    "sang trang khi tab Ghi chú đang mở",
    await freeze(
      page,
      () => turnTo(page, 40),
      () => rendered(page, "dst", 40).waitFor(),
    ),
    600,
  );
  report(
    "mở tab Các trang",
    await freeze(
      page,
      () => page.getByRole("tab", { name: "Ảnh các trang" }).click(),
      () => page.getByRole("list", { name: "Các trang" }).waitFor(),
    ),
    600,
  );
  await expectFewRows(page, "Các trang");
  await page.screenshot({ path: test.info().outputPath("pages.png") });
});

test("bấm đoạn, sửa rồi dựng lại", async ({ page }) => {
  await openBook(page);
  await turnTo(page, 40);
  await rendered(page, "dst", 40).waitFor();
  await page.waitForTimeout(800);
  const line = page.locator('[data-pane-scroll="dst"] .page[data-page-number="40"] .textLayer span').nth(30);
  report(
    "bấm một đoạn",
    await freeze(
      page,
      () => line.click(),
      () => page.locator(".pt-active").first().waitFor(),
    ),
    600,
  );
  // highlights are on hundreds of pages; only the pages PDF.js keeps rendered carry their boxes
  expect.soft(await page.locator(".pt-layer").count(), "số trang có lớp highlight").toBeLessThan(60);

  const canvas = await page.locator('[data-pane-scroll="dst"] .page[data-page-number="40"] canvas').first().elementHandle();
  const edit = page.getByRole("button", { name: /Sửa bản dịch/ });
  report(
    "mở hộp sửa",
    await freeze(
      page,
      () => edit.click(),
      () => page.getByRole("dialog").waitFor(),
    ),
    600,
  );
  expect.soft(await canvas!.evaluate((el) => el.isConnected), "mở hộp sửa không vẽ lại trang").toBe(true);
  const dialog = page.getByRole("dialog");
  await dialog.locator('[contenteditable="true"], textarea').first().click();
  await page.keyboard.press("End");
  await page.keyboard.type(" thêm");
  const save = dialog.getByRole("button", { name: /^Lưu/ }).first();
  report(
    "lưu chỗ sửa",
    await freeze(
      page,
      () => save.click(),
      () => page.locator(".pt-previews").first().waitFor(),
    ),
    600,
  );
  await page.waitForTimeout(500);

  // how long the translation pane shows neither the old pages nor the new ones
  await page.evaluate(() => {
    const w = window as unknown as { blank: number; watching2: boolean; covered: boolean };
    w.blank = 0;
    w.covered = false;
    w.watching2 = true;
    let last = performance.now();
    const pane = document.querySelector<HTMLElement>('[data-pane-scroll="dst"]')!;
    const frame = () => {
      const now = performance.now();
      const cover = pane.parentElement!.querySelector<HTMLCanvasElement>(".pt-cover canvas");
      if (cover && !w.covered) {
        const { data } = cover.getContext("2d")!.getImageData(0, 0, cover.width, cover.height);
        w.covered = data.some((v, i) => i % 4 === 0 && v < 100 && data[i + 3]! > 200); // text of the old page
      }
      const { top, bottom } = pane.getBoundingClientRect();
      const shown = [...pane.parentElement!.querySelectorAll<HTMLElement>(".page[data-pt-ready]")].some((el) => {
        const at = el.getBoundingClientRect();
        return at.bottom > top + 50 && at.top < bottom - 50;
      });
      if (!shown) w.blank += now - last;
      last = now;
      if (w.watching2) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  });
  await page.getByRole("button", { name: /Dựng lại · 1/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Dựng lại 1 mục" }).click();
  await expect(page.getByText(/ngày 2 thg 1/)).toBeVisible(); // the new translation has been taken over
  await page.waitForTimeout(4000);
  await expect(page.locator(".pt-cover")).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath("rebuilt.png") });
  const blank = await page.evaluate(() => {
    const w = window as unknown as { blank: number; watching2: boolean };
    w.watching2 = false;
    return Math.round(w.blank);
  });
  const covered = await page.evaluate(() => (window as unknown as { covered: boolean }).covered);
  expect(covered, "trang cũ còn chữ trong lúc chờ trang mới").toBe(true);
  report("khung bản dịch trắng sau khi dựng lại", blank, 300);
});

test("cuộn", async ({ page }) => {
  await openBook(page);
  const fps = await page.evaluate(async () => {
    const pane = document.querySelector<HTMLElement>('[data-pane-scroll="src"]')!;
    let frames = 0;
    const start = performance.now();
    while (performance.now() - start < 4000) {
      await new Promise(requestAnimationFrame);
      pane.scrollTop += 24;
      frames += 1;
    }
    return Math.round(frames / 4);
  });
  console.log(`cuộn: ${fps} khung hình mỗi giây`);
  expect(fps).toBeGreaterThan(20);
});
