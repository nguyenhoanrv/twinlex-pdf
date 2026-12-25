// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";
import { coverPages } from "./page-cover";

afterEach(() => document.body.replaceChildren());

const rect = (top: number, height: number) => () => ({ top, bottom: top + height, left: 0, right: 100, width: 100, height }) as DOMRect;

function pane() {
  document.body.innerHTML = `<div id="frame"><div id="scroll"><div class="pdfViewer">
    <div class="page" data-pt-ready><div class="canvasWrapper"></div><div class="textLayer">chữ</div><div class="pt-previews">mới</div></div>
    <div class="page" data-pt-ready></div><div class="page"></div></div></div></div>`;
  const scroll = document.querySelector<HTMLElement>("#scroll")!;
  scroll.getBoundingClientRect = rect(0, 200);
  [...scroll.querySelectorAll<HTMLElement>(".page")].forEach((el, i) => (el.getBoundingClientRect = rect([-20, 500, 100][i]!, 100)));
  return scroll;
}

it("chép các trang đã vẽ đang nhìn thấy, giữ chữ xem trước, bỏ lớp chữ; gỡ ra thì hết", () => {
  const remove = coverPages(pane());
  const cover = document.querySelector("#frame > .pt-cover")!;
  expect(cover.children).toHaveLength(1);
  expect((cover.children[0] as HTMLElement).style.top).toBe("-20px");
  expect(cover.querySelector(".pt-previews")?.textContent).toBe("mới");
  expect(cover.querySelector(".textLayer")).toBeNull();
  remove?.();
  expect(document.querySelector(".pt-cover")).toBeNull();
});

it("chưa có trang nào được vẽ thì không che gì", () => {
  const scroll = pane();
  for (const el of scroll.querySelectorAll(".page")) el.removeAttribute("data-pt-ready");
  expect(coverPages(scroll)).toBeNull();
});
