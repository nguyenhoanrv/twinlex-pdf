// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { holdRenderingWhileFlinging, isFlinging } from "./render-throttle";

describe("nhận biết đang vuốt nhanh", () => {
  const H = 800; // pane height: flinging is faster than 3 * 800 = 2400 px/s

  it("đọc chậm, dừng lại, hay chỉ một mẫu: không tính là vuốt nhanh", () => {
    expect(
      isFlinging(
        [
          { t: 0, top: 0 },
          { t: 100, top: 150 },
        ],
        100,
        H,
      ),
    ).toBe(false); // 1500 px/s
    expect(
      isFlinging(
        [
          { t: 0, top: 0 },
          { t: 50, top: 400 },
        ],
        200,
        H,
      ),
    ).toBe(false); // stopped 150 ms ago
    expect(isFlinging([{ t: 0, top: 0 }], 10, H)).toBe(false);
  });

  it("nhanh hơn 3 màn hình mỗi giây, cuộn lên hay xuống: là vuốt nhanh", () => {
    expect(
      isFlinging(
        [
          { t: 0, top: 0 },
          { t: 100, top: 500 },
        ],
        120,
        H,
      ),
    ).toBe(true); // 5000 px/s
    expect(
      isFlinging(
        [
          { t: 0, top: 9000 },
          { t: 100, top: 8500 },
        ],
        120,
        H,
      ),
    ).toBe(true);
  });
});

describe("tạm ngừng vẽ trang khi đang vuốt nhanh", () => {
  let now = 0;
  let container: HTMLDivElement;
  let render: ReturnType<typeof vi.fn<(v?: unknown) => void>>;
  let queue: { renderHighestPriority(v?: unknown): void };
  let stop: () => void;
  const scrollTo = (top: number, at: number) => {
    now = at;
    container.scrollTop = top;
    container.dispatchEvent(new Event("scroll"));
  };

  beforeEach(() => {
    vi.useFakeTimers();
    now = 0;
    container = document.createElement("div");
    Object.defineProperty(container, "clientHeight", { value: 800 });
    let top = 0;
    Object.defineProperty(container, "scrollTop", { get: () => top, set: (v: number) => (top = v) });
    render = vi.fn<(v?: unknown) => void>();
    queue = { renderHighestPriority: render };
    stop = holdRenderingWhileFlinging(container, queue, () => now);
  });

  afterEach(() => {
    stop();
    vi.useRealTimers();
  });

  it("tốc độ đọc: vẽ ngay như cũ", () => {
    scrollTo(0, 0);
    scrollTo(100, 100);
    queue.renderHighestPriority("visible");
    expect(render).toHaveBeenCalledWith("visible");
  });

  it("đang vuốt nhanh: chưa vẽ; khi dừng thì vẽ", () => {
    scrollTo(0, 0);
    scrollTo(600, 100);
    queue.renderHighestPriority("visible");
    expect(render).not.toHaveBeenCalled();
    now = 300; // no scroll since t = 100: stopped
    vi.advanceTimersByTime(120);
    expect(render).toHaveBeenCalledTimes(1);
  });

  it("gỡ ra thì trả lại hàm vẽ gốc", () => {
    stop();
    expect(queue.renderHighestPriority).toBe(render);
  });
});
