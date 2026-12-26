import { describe, expect, it } from "vitest";
import { pairThread } from "./pair-geometry";

const views = { src: { top: 100, bottom: 700, left: 0, right: 500 }, dst: { top: 100, bottom: 700, left: 510, right: 1000 } };
const origin = { x: 0, y: 50 };

describe("pairThread", () => {
  it("nối mép trong của hai đoạn, ở giữa phần đang thấy, theo tọa độ của mặt vẽ", () => {
    const got = pairThread(
      { src: { top: 200, bottom: 300, left: 40, right: 460 }, dst: { top: 220, bottom: 340, left: 550, right: 960 } },
      views,
      origin,
    );
    expect(got?.a).toEqual({ x: 460, y: 200 });
    expect(got?.b).toEqual({ x: 550, y: 230 });
    expect(got?.d).toBe("M460 200C505 200 505 230 550 230");
  });

  it("đoạn nằm một phần ngoài khung thì lấy giữa phần còn thấy, và không vượt mép khung", () => {
    const got = pairThread(
      { src: { top: 40, bottom: 140, left: 40, right: 640 }, dst: { top: 660, bottom: 760, left: 480, right: 900 } },
      views,
      origin,
    );
    expect(got?.a).toEqual({ x: 500, y: 70 });
    expect(got?.b).toEqual({ x: 510, y: 630 });
  });

  it("một đoạn khuất hẳn hoặc không có trang thì không vẽ", () => {
    const seen = { top: 200, bottom: 300, left: 40, right: 460 };
    expect(pairThread({ src: seen, dst: { top: 800, bottom: 900, left: 550, right: 960 } }, views, origin)).toBeNull();
    expect(pairThread({ src: seen, dst: null }, views, origin)).toBeNull();
    expect(pairThread({ src: { ...seen, bottom: 102, top: 20 }, dst: seen }, views, origin)).toBeNull();
  });
});
