// Runs inside the page (serialized by both drivers), so it must not use anything from outside its own body. Returns a list of problems.
export function layoutProblems() {
  const problems = [];
  const root = document.documentElement;
  const shown = (el) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";
  const label = (el) => {
    const name = (el.getAttribute("aria-label") || el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 40);
    return `<${el.tagName.toLowerCase()}${el.dataset.slot ? ` ${el.dataset.slot}` : ""}> "${name}"`;
  };
  /** True when an ancestor can scroll the element into view, or clips it on purpose (a truncated box). */
  const reachable = (el) => {
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      const s = getComputedStyle(p);
      if (/(auto|scroll)/.test(`${s.overflowX} ${s.overflowY}`)) return true;
    }
    return false;
  };

  if (root.scrollWidth > window.innerWidth + 1) problems.push(`trang tràn ngang: ${root.scrollWidth} > ${window.innerWidth}`);

  for (const dialog of document.querySelectorAll("[role=dialog], [role=alertdialog]")) {
    if (!shown(dialog)) continue;
    // A centred dialog that is taller than the window loses its top: nothing can scroll it back.
    const frame = dialog.getBoundingClientRect();
    if (frame.top < -1 || frame.bottom > window.innerHeight + 1)
      problems.push(`hộp thoại cao hơn cửa sổ (${Math.round(frame.top)}..${Math.round(frame.bottom)}): ${label(dialog)}`);
    for (const body of dialog.querySelectorAll("[data-slot=dialog-body]")) {
      const s = getComputedStyle(body);
      if (body.scrollHeight > body.clientHeight + 1 && !/(auto|scroll)/.test(s.overflowY))
        problems.push(`thân hộp thoại thấp hơn nội dung mà không cuộn được: ${label(body)}`);
      // A body only needs to scroll once the dialog has grown to the window. One that scrolls in a short dialog was squeezed (WebKitGTK does
      // that to a `flex-1` body, down to its padding).
      if (body.scrollHeight > body.clientHeight + 1 && dialog.offsetHeight < window.innerHeight - 48)
        problems.push(
          `thân hộp thoại bị bóp: ${body.clientHeight}/${body.scrollHeight}px trong hộp cao ${dialog.offsetHeight}px: ${label(body)}`,
        );
    }
    for (const el of dialog.querySelectorAll("[data-slot=dialog-footer], [data-slot=dialog-footer] button, [data-slot=dialog-close]")) {
      if (!shown(el)) continue;
      const r = el.getBoundingClientRect();
      if (r.bottom > window.innerHeight + 1 || r.right > window.innerWidth + 1 || r.top < -1 || r.left < -1)
        problems.push(`chân hộp thoại hoặc nút nằm ngoài cửa sổ: ${label(el)}`);
    }
  }

  for (const el of document.querySelectorAll("button, [data-slot=badge], [data-slot=label], [role=tab]")) {
    if (!shown(el) || el.closest("[data-slot=sheet], .textLayer")) continue;
    for (const part of [el, ...el.querySelectorAll("span, small, b")]) {
      const s = getComputedStyle(part);
      if (!part.textContent.trim() || s.display === "inline" || part.clientWidth <= 1) continue;
      const cut = part.scrollWidth > part.clientWidth + 1 && s.overflowX !== "visible";
      if (cut && s.textOverflow !== "ellipsis" && !s.webkitLineClamp.match(/\d/) && !/(auto|scroll)/.test(s.overflowX))
        problems.push(`chữ bị cắt không có "...": ${label(part)}`);
    }
  }

  const controls = [...document.querySelectorAll("button, input, select, textarea")].filter((el) => {
    if (!shown(el) || el.closest("[aria-hidden=true], [inert], .textLayer, [data-overlap-ok], [data-sonner-toaster]")) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2 || getComputedStyle(el).opacity === "0") return false;
    // Only what is really on top at its own center: a dialog covering the page is not an overlap.
    const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return !!top && (el === top || el.contains(top));
  });
  for (let i = 0; i < controls.length; i++) {
    const a = controls[i];
    const ra = a.getBoundingClientRect();
    if ((ra.right > window.innerWidth + 1 || ra.left < -1) && !reachable(a)) problems.push(`control ngoài cửa sổ: ${label(a)}`);
    for (let j = i + 1; j < controls.length; j++) {
      const b = controls[j];
      if (a.contains(b) || b.contains(a)) continue;
      const rb = b.getBoundingClientRect();
      const x = Math.min(ra.right, rb.right) - Math.max(ra.left, rb.left);
      const y = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
      if (x > 4 && y > 4) problems.push(`hai control đè nhau: ${label(a)} và ${label(b)}`);
    }
  }
  // Highlights and hover boxes are placed from the paragraph map, selections from the PDF.js text layer. The text layer positions its
  // lines with the font the engine falls back to, so the two can drift apart on another system: allow 0.4 of a line at the top and bottom.
  const TOLERANCE = 0.4;
  for (const layer of document.querySelectorAll(".page .textLayer")) {
    const frame = layer.getBoundingClientRect();
    const page = Number(layer.closest(".page").dataset.pageNumber);
    if (!frame.height || !shown(layer) || layer.closest("[inert]")) continue;
    const spans = [...layer.querySelectorAll("span")].filter((s) => s.textContent.trim()).map((s) => s.getBoundingClientRect());
    // an image-only page has no text to compare
    if (!spans.length) continue;
    for (const paragraph of window.__paragraphs ?? []) {
      if (paragraph.page !== page) continue;
      const [x0, y0, x1, y1] = paragraph.src_box;
      const box = {
        left: frame.left + x0 * frame.width,
        top: frame.top + y0 * frame.height,
        right: frame.left + x1 * frame.width,
        bottom: frame.top + y1 * frame.height,
      };
      const inside = spans.filter((r) => {
        const x = r.x + r.width / 2;
        const y = r.y + r.height / 2;
        return x > box.left && x < box.right && y > box.top && y < box.bottom;
      });
      if (!inside.length) {
        problems.push(`không có chữ nào trong ô đoạn ${paragraph.id}`);
        continue;
      }
      const line = inside.map((r) => r.height).sort((a, b) => a - b)[inside.length >> 1];
      const top = Math.min(...inside.map((r) => r.top)) - box.top;
      const bottom = Math.max(...inside.map((r) => r.bottom)) - box.bottom;
      if (Math.abs(top) > TOLERANCE * line || Math.abs(bottom) > TOLERANCE * line)
        problems.push(`lớp chữ lệch ô đoạn ${paragraph.id}: trên ${(top / line).toFixed(2)}, dưới ${(bottom / line).toFixed(2)} dòng`);
    }
  }
  return [...new Set(problems)];
}
