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
    for (const body of dialog.querySelectorAll("[data-slot=dialog-body]")) {
      const s = getComputedStyle(body);
      if (body.scrollHeight > body.clientHeight + 1 && !/(auto|scroll)/.test(s.overflowY))
        problems.push(`thân hộp thoại thấp hơn nội dung mà không cuộn được: ${label(body)}`);
      if (body.scrollHeight > 0 && body.clientHeight < 24) problems.push(`thân hộp thoại cao gần bằng 0: ${label(body)}`);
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
    if (!shown(el) || el.closest("[aria-hidden=true], [inert], .textLayer, [data-overlap-ok]")) return false;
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
  return [...new Set(problems)];
}
