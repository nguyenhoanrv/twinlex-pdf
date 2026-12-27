// Screenshots and layout checks of every scene in apps/desktop/src/test/shots/scenes.ts, over `vite dev`.
//   node shoot.mjs --out <dir> [--engine webkit|chromium|webkitgtk] [--channel msedge] [--scene a,b] [--theme light,dark]
//                  [--size 1440x900,1024x700] [--scale 1,1.5] [--check]
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { playwrightDriver, webkitGtkDriver } from "./drivers.mjs";
import { layoutProblems } from "./layout-checks.mjs";

const { values: args } = parseArgs({
  options: {
    out: { type: "string", default: "" },
    engine: { type: "string", default: "webkit" },
    channel: { type: "string" },
    scene: { type: "string" },
    theme: { type: "string", default: "light,dark" },
    size: { type: "string", default: "1440x900" },
    scale: { type: "string", default: "1" },
    check: { type: "boolean", default: false },
    port: { type: "string", default: "1431" },
  },
});

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../apps/desktop");
const base = `http://localhost:${args.port}/shots.html`;
const vite = spawn("npx", ["vite", "--port", args.port, "--strictPort"], {
  cwd: desktop,
  stdio: "ignore",
  shell: process.platform === "win32",
  detached: process.platform !== "win32",
});
const stop = () => {
  try {
    if (process.platform === "win32") spawn("taskkill", ["/pid", String(vite.pid), "/t", "/f"]);
    else process.kill(-vite.pid, "SIGTERM");
  } catch {
    // already gone
  }
};

let failures = 0;
let driver;
try {
  for (let i = 0; ; i++) {
    if (
      await fetch(base).then(
        (r) => r.ok,
        () => false,
      )
    )
      break;
    if (i > 100 || vite.exitCode !== null) throw new Error("vite dev không lên");
    await new Promise((done) => setTimeout(done, 200));
  }
  driver = args.engine === "webkitgtk" ? await webkitGtkDriver() : await playwrightDriver(args.engine, args.channel);
  console.log(`engine: ${driver.version}`);
  const sizes = args.size.split(",").map((s) => s.split("x").map(Number));
  let names = args.scene?.split(",");
  if (!names) {
    await driver.open(`${base}?scene=library`, sizes[0], 1);
    names = (await driver.evaluate(() => window.__scenes.map((s) => s.name))) ?? [];
  }
  if (args.out) await mkdir(args.out, { recursive: true });
  for (const scale of args.scale.split(",").map(Number))
    for (const size of sizes)
      for (const theme of args.theme.split(","))
        for (const name of names) {
          const id = `${name}-${theme}-${size.join("x")}${scale === 1 ? "" : `@${scale}`}`;
          await driver.open(`${base}?scene=${name}&theme=${theme}`, size, scale);
          const problems = (await driver.evaluate(() => window.__errors)) ?? [];
          if (args.check) problems.push(...(await driver.evaluate(layoutProblems)));
          if (args.out) await writeFile(path.join(args.out, `${id}.png`), await driver.screenshot());
          if (problems.length) {
            failures++;
            console.log(`✗ ${id}\n  ${problems.join("\n  ")}`);
          } else console.log(`✓ ${id}`);
        }
} finally {
  // also after a failure: WebKitWebDriver allows one session, and a driver left running would keep it
  await driver?.close();
  stop();
}
process.exit(failures ? 1 : 0);
