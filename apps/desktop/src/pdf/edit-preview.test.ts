// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { drawPreviews, FORMULA, paperAndInk, placeholderText, previewText } from "./edit-preview";

describe("chữ xem trước của đoạn đã sửa", () => {
  const now = {
    dst_raw: "BERT{v1}(Ens.{v2}TriviaQA) <style id='3'>86.2 92.2</style>",
    dst_text: "BERTLARGE (Ens. + TriviaQA) 86.2 92.2",
  };

  it("bỏ thẻ kiểu chữ, thay công thức bằng ký tự đang in trên trang", () => {
    expect([...placeholderText(now.dst_raw, now.dst_text)]).toEqual([
      ["{v1}", "LARGE"],
      ["{v2}", "+"],
    ]);
    expect(previewText("Mô hình BERT{v1} cộng{v2}\n<style id='3'>86.2 92.2</style>", now)).toBe("Mô hình BERTLARGE cộng+ 86.2 92.2");
  });

  it("không dò được công thức thì ghi rõ là công thức, không đoán", () => {
    expect(previewText("Với {v1} bất kỳ", { dst_raw: "Cho {v1} là số", dst_text: "chữ khác hẳn" })).toBe(`Với ${FORMULA} bất kỳ`);
    expect(placeholderText("{v1}{v2} là số", "xy là số").size).toBe(0);
    expect(placeholderText("{v1}", "x + y").get("{v1}")).toBe("x + y");
  });
});

describe("màu của ô xem trước", () => {
  const pixels = (...runs: [number, number[]][]) => runs.flatMap(([n, rgb]) => Array.from({ length: n }, () => [...rgb, 255]).flat());
  it("nền là màu nhiều nhất, chữ là màu xa nền nhất", () => {
    expect(paperAndInk(pixels([90, [20, 40, 90]], [10, [255, 255, 255]]))).toEqual({ paper: "rgb(20, 40, 90)", ink: "rgb(255, 255, 255)" });
  });
  it("vùng không có chữ thì chọn đen hoặc trắng cho đọc được", () => {
    expect(paperAndInk(pixels([50, [255, 255, 255]])).ink).toBe("rgb(0, 0, 0)");
    expect(paperAndInk(pixels([50, [10, 10, 10]])).ink).toBe("rgb(255, 255, 255)");
  });
});

it("vẽ lên trang, không vẽ lại khi không đổi, hết thì gỡ lớp", () => {
  const page = document.createElement("div");
  const one = [{ box: [0.1, 0.2, 0.5, 0.3] as [number, number, number, number], text: "mới", current: "cũ" }];
  drawPreviews(page, one);
  const el = page.querySelector<HTMLElement>(".pt-previews > div")!;
  expect(el.textContent).toBe("mới");
  expect(el.style.left).toBe("10%");
  drawPreviews(page, [...one]);
  expect(page.querySelector(".pt-previews > div")).toBe(el);
  drawPreviews(page, []);
  expect(page.querySelector(".pt-previews")).toBeNull();
});
