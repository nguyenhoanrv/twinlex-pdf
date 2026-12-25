/**
 * Marks `<html>` with `data-classic-scrollbars` while scrollbars take up layout width (macOS with a mouse attached, Windows). CSS may
 * only hide a pane's scrollbar when it floats over the content: hiding one that takes width widens the pane and shifts the pages.
 * The kind can change while the app runs, so a hidden probe is watched: its content box changes when the scrollbar does.
 */
export function watchScrollbarKind(): void {
  if (typeof ResizeObserver === "undefined") return;
  const probe = document.createElement("div");
  probe.setAttribute("aria-hidden", "true");
  probe.style.cssText = "position:fixed;top:-100px;left:-100px;width:50px;height:50px;overflow:scroll;visibility:hidden";
  const content = probe.appendChild(document.createElement("div"));
  content.style.height = "100%";
  document.body.appendChild(probe);
  new ResizeObserver(() => {
    document.documentElement.toggleAttribute("data-classic-scrollbars", probe.offsetWidth > probe.clientWidth);
  }).observe(content);
}
