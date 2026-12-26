// Two ways to show a page: Playwright (its WebKit, or Edge on Windows) and the system's WebKitGTK through WebKitWebDriver.
import { spawn } from "node:child_process";

const READY_MS = 40_000;

export async function playwrightDriver(engine, channel) {
  const playwright = await import("playwright");
  const browser = await playwright[engine].launch(channel ? { channel } : {});
  let context;
  let page;
  let key = "";
  let errors = [];
  return {
    version: `${channel ?? engine} ${browser.version()} (Playwright)`,
    async open(url, [width, height], scale) {
      if (key !== `${width}x${height}@${scale}`) {
        await context?.close();
        context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, reducedMotion: "reduce" });
        key = `${width}x${height}@${scale}`;
      }
      await page?.close();
      page = await context.newPage();
      errors = [];
      page.on("console", (m) => m.type() === "error" && errors.push(m.text().slice(0, 300)));
      await page.goto(url);
      await page.waitForFunction(() => window.__ready, null, { timeout: READY_MS });
      if (errors.length) await page.evaluate((list) => window.__errors.push(...list), errors);
    },
    evaluate: (fn) => page.evaluate(fn),
    screenshot: () => page.screenshot(),
    close: () => browser.close(),
  };
}

/** The same engine as the Linux app. Needs `webkit2gtk-driver` and a display (Xvfb). */
export async function webkitGtkDriver(port = 4488) {
  const server = spawn("WebKitWebDriver", [`--port=${port}`], { stdio: "ignore" });
  const url = `http://127.0.0.1:${port}`;
  const call = async (method, path, body) => {
    const response = await fetch(url + path, {
      method,
      body: body && JSON.stringify(body),
      headers: { "content-type": "application/json" },
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`${path}: ${value?.message ?? response.status}`);
    return value;
  };
  for (
    let i = 0;
    i < 50 &&
    !(await fetch(`${url}/status`).then(
      (r) => r.ok,
      () => false,
    ));
    i++
  )
    await new Promise((done) => setTimeout(done, 200));
  const session = await call("POST", "/session", {
    capabilities: {
      // "none": a navigation command returns at once and `open` waits for the page itself. Waiting inside the driver hung for its
      // whole 5-minute limit now and then on the narrow sizes.
      alwaysMatch: { pageLoadStrategy: "none", "webkitgtk:browserOptions": { args: ["--automation"] } },
    },
  });
  const at = `/session/${session.sessionId}`;
  const evaluate = (fn) => call("POST", `${at}/execute/sync`, { script: `return (${fn.toString()})();`, args: [] });
  return {
    version: `WebKitGTK ${session.capabilities.browserVersion}`,
    async open(target, [width, height], scale) {
      // WebDriver has no device scale: zoom stands in for it (the window keeps its size in physical pixels).
      const until = async (what, fn) => {
        const deadline = Date.now() + READY_MS;
        // a command sent while a page is being replaced can fail: ask again
        while (!(await evaluate(fn).catch(() => false))) {
          if (Date.now() > deadline) throw new Error(`Trang không sẵn sàng: ${what}`);
          await new Promise((done) => setTimeout(done, 100));
        }
      };
      // Resize on an empty page, so that the scene starts once, at its final size.
      await call("POST", `${at}/url`, { url: "about:blank" });
      await until("about:blank", () => location.href === "about:blank");
      await call("POST", `${at}/window/rect`, { width, height });
      const inner = await evaluate(() => [window.innerWidth, window.innerHeight]);
      if (inner[0] !== width || inner[1] !== height)
        await call("POST", `${at}/window/rect`, { width: 2 * width - inner[0], height: 2 * height - inner[1] });
      await call("POST", `${at}/url`, { url: target });
      if (scale !== 1) console.log(`  (WebKitGTK: bỏ qua tỷ lệ ${scale})`);
      await until(target, () => location.href !== "about:blank" && !!window.__ready);
    },
    evaluate,
    screenshot: async () => Buffer.from(await call("GET", `${at}/screenshot`), "base64"),
    async close() {
      await call("DELETE", at).catch(() => {});
      server.kill();
    },
  };
}
