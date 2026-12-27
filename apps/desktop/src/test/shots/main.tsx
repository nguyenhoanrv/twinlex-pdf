// Entry of shots.html: the real app over the fake backend. `?scene=<name>&theme=light|dark`. Dev server only, never built.
import { SCENES } from "./scenes";

declare global {
  interface Window {
    __scenes: typeof SCENES;
    __errors: string[];
    __ready?: boolean;
    __paragraphs?: Record<string, unknown>[];
  }
}

const params = new URLSearchParams(location.search);
const scene = SCENES.find((s) => s.name === params.get("scene")) ?? SCENES[0];
const theme = params.get("theme") === "dark" ? "dark" : "light";
window.__scenes = SCENES;
window.__errors = [];
window.addEventListener("error", (e) => window.__errors.push(String(e.message)));
window.addEventListener("unhandledrejection", (e) => window.__errors.push(String(e.reason)));

localStorage.clear();
localStorage.setItem("twinlex.theme", theme);
// the first-read hint shows once: only its own scene starts without having seen it
if (scene.name !== "reader-hint") localStorage.setItem("twinlex.coach", "1");

// The fake must be in place before any module of the app calls a command.
const { installFakeBackend } = await import("./fake-backend");
installFakeBackend(scene.data ?? "full", theme);
await import("../../main");
const { runSteps } = await import("./run-steps");
try {
  await runSteps([{ pause: 500 }, ...(scene.steps ?? [])]);
} catch (error) {
  window.__errors.push(String(error));
}
await document.fonts.ready;
window.__ready = true;
