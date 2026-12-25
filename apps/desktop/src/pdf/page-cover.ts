/**
 * A still picture of the pages visible in `container`, laid over the pane while it swaps to a new document: PDF.js empties the pane first and
 * draws the new pages afterwards, which showed a blank pane. Returns the function that removes it, or null when nothing is drawn yet.
 */
export function coverPages(container: HTMLElement): (() => void) | null {
  const frame = container.parentElement;
  const viewer = container.querySelector<HTMLElement>(".pdfViewer");
  if (!frame || !viewer) return null;
  const view = container.getBoundingClientRect();
  const cover = document.createElement("div");
  cover.className = "pdfViewer pt-cover";
  cover.setAttribute("aria-hidden", "true");
  for (const page of viewer.querySelectorAll<HTMLElement>(":scope > .page[data-pt-ready]")) {
    const at = page.getBoundingClientRect();
    if (at.bottom <= view.top || at.top >= view.bottom) continue;
    const copy = page.cloneNode(true) as HTMLElement;
    for (const layer of copy.querySelectorAll(".textLayer, .annotationLayer, .annotationEditorLayer")) layer.remove();
    // a cloned canvas is empty
    const pixels = page.querySelectorAll("canvas");
    copy.querySelectorAll("canvas").forEach((canvas, i) => {
      canvas.getContext("2d")?.drawImage(pixels[i]!, 0, 0);
    });
    Object.assign(copy.style, {
      position: "absolute",
      margin: "0",
      left: `${at.left - view.left}px`,
      top: `${at.top - view.top}px`,
      width: `${page.clientWidth}px`,
      height: `${page.clientHeight}px`,
    });
    cover.append(copy);
  }
  if (!cover.childElementCount) return null;
  frame.append(cover);
  return () => cover.remove();
}
