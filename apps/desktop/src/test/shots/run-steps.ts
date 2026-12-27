import type { Step } from "./scenes";

const sleep = (ms: number) => new Promise((done) => window.setTimeout(done, ms));
const CONTROLS =
  "button, a, [role=button], [role=tab], [role=menuitem], [role=menuitemradio], [role=radio], [role=option], [role=checkbox]";

async function until<T>(find: () => T | null | undefined, what: string): Promise<T> {
  for (let i = 0; i < 160; i++) {
    const found = find();
    if (found) return found;
    await sleep(50);
  }
  throw new Error(`Không thấy: ${what}`);
}

const shown = (el: Element) => (el as HTMLElement).getClientRects().length > 0;
const nameOf = (el: Element) => (el.getAttribute("aria-label") || el.textContent || "").trim();

/** The control named `text`: an exact name wins over one that only starts with or contains it. */
function control(text: string): HTMLElement | null {
  const all = [...document.querySelectorAll<HTMLElement>(CONTROLS)].filter(shown);
  return (
    all.find((el) => nameOf(el) === text) ??
    all.find((el) => nameOf(el).startsWith(text)) ??
    all.find((el) => nameOf(el).includes(text)) ??
    null
  );
}

/** `tap` sends the click itself with its coordinates: `el.click()` reports (0, 0), and the page text is hit-tested by position. */
function click(el: HTMLElement, tap = false) {
  const box = el.getBoundingClientRect();
  const at = {
    bubbles: true,
    cancelable: true,
    composed: true,
    clientX: box.x + box.width / 2,
    clientY: box.y + box.height / 2,
    button: 0,
  };
  el.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerType: "mouse" }));
  el.dispatchEvent(new MouseEvent("mousedown", at));
  el.focus();
  el.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerType: "mouse" }));
  el.dispatchEvent(new MouseEvent("mouseup", at));
  if (tap) el.dispatchEvent(new MouseEvent("click", at));
  else el.click();
}

export async function runSteps(steps: readonly Step[]): Promise<void> {
  for (const step of steps) {
    if ("pause" in step) await sleep(step.pause);
    else if ("wait" in step) await until(() => document.querySelector(step.wait), step.wait);
    else if ("press" in step) click(await until(() => control(step.press), step.press));
    else if ("click" in step) click(await until(() => document.querySelector<HTMLElement>(step.click), step.click));
    else if ("tap" in step) {
      const el = await until(() => document.querySelector<HTMLElement>(step.tap), step.tap);
      window.getSelection()?.removeAllRanges();
      click(el, true);
    } else if ("hover" in step) {
      const el = await until(() => document.querySelector<HTMLElement>(step.hover), step.hover);
      const box = el.getBoundingClientRect();
      el.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 }));
    } else {
      const init = { key: step.key, ctrlKey: !!step.meta, shiftKey: !!step.shift, bubbles: true, cancelable: true };
      (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", init));
    }
    await sleep(60);
  }
}
