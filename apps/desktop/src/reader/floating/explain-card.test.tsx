// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { delta, fakeAssist, finished, runError, settle } from "../../test/fake-assist";
import type { ParagraphRecord } from "../../translate/sidecar";
import { clipQuote, ExplainCard } from "./explain-card";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const paragraph = { id: "p1-04", page: 1 } as ParagraphRecord;
const target = {
  text: "We introduce a new language representation model called BERT",
  side: "src" as const,
  paragraph,
  anchor: { top: 300, bottom: 320, left: 100, right: 400 },
};
const usage = { prompt_tokens: 1, completion_tokens: 1, cost_usd: 0.0042 };

function setup(over: Partial<Parameters<typeof ExplainCard>[0]> = {}) {
  const a = fakeAssist();
  const props = {
    target,
    outDir: "/d",
    model: "openai/gpt",
    assistDown: null,
    onClose: vi.fn(),
    onSaveNote: vi.fn(async () => true),
    onFollowUp: vi.fn(),
    ask: a.askFn,
    ...over,
  };
  const view = render(<ExplainCard key="k1" {...props} />);
  return { a, props, view };
}

const flush = () => act(() => settle());
const stream = async (a: ReturnType<typeof fakeAssist>, ...events: Parameters<ReturnType<typeof fakeAssist>["emit"]>[0][]) =>
  act(async () => {
    for (const e of events) a.emit(e);
    await settle();
  });

describe("ExplainCard", () => {
  it("gửi một request giải thích với phần đã chọn, đoạn và bên", async () => {
    const { a } = setup();
    await flush();
    expect(a.requests).toHaveLength(1);
    expect(a.requests[0].request).toEqual({
      mode: "explain",
      scope: "passage",
      model: "openai/gpt",
      outDir: "/d",
      selection: target.text,
      paragraphId: "p1-04",
      side: "src",
    });
    expect(screen.getByRole("dialog", { name: "Giải thích" }).closest(".pt-ui")).not.toBeNull();
  });

  it("không có bản đồ đoạn thì không gửi paragraphId", async () => {
    const { a } = setup({ target: { ...target, paragraph: null, side: null } });
    await flush();
    expect(a.requests[0].request).toEqual({ mode: "explain", scope: "passage", model: "openai/gpt", outDir: "/d", selection: target.text });
  });

  it("chờ, chạy ra dần, xong thì có dòng model và chi phí lần hỏi cùng ba thao tác", async () => {
    const { a, props } = setup();
    await flush();
    expect(screen.getByRole("status", { name: "Đang chờ trả lời" })).toBeTruthy();
    expect(screen.getByText("Đang hỏi openai/gpt…")).toBeTruthy();
    await stream(a, delta("BERT là "));
    expect(screen.queryByRole("status", { name: "Đang chờ trả lời" })).toBeNull();
    expect(screen.getByText("BERT là")).toBeTruthy();
    expect(screen.queryByText("Lưu thành ghi chú")).toBeNull();
    await stream(a, delta("mô hình."), finished(usage));
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
    expect(screen.getByText("openai/gpt · 0,004 USD")).toBeTruthy();
    fireEvent.click(screen.getByText("Hỏi tiếp"));
    expect(props.onFollowUp).toHaveBeenCalledWith("BERT là mô hình.");
    expect(screen.getByText("Sao chép")).toBeTruthy();
    fireEvent.click(screen.getByText("Lưu thành ghi chú"));
    await flush();
    expect(props.onSaveNote).toHaveBeenCalledWith("BERT là mô hình.");
    expect(screen.getByText("Đã lưu")).toBeTruthy();
  });

  it("model trống vẫn gửi (lõi dùng model của file env); giá chưa biết thì ghi chưa rõ giá", async () => {
    const { a } = setup({ model: "  " });
    await flush();
    expect(a.requests[0].request.model).toBe("");
    await stream(a, delta("x"), finished({ ...usage, cost_usd: null }));
    expect(screen.getByText("model trong file cấu hình · chưa rõ giá")).toBeTruthy();
  });

  it("lưu hỏng thì nút thành Thử lưu lại và lưu lại được", async () => {
    const onSaveNote = vi.fn(async () => false);
    const { a } = setup({ onSaveNote });
    await flush();
    await stream(a, delta("đáp"), finished(usage));
    fireEvent.click(screen.getByText("Lưu thành ghi chú"));
    await flush();
    onSaveNote.mockResolvedValueOnce(true);
    fireEvent.click(screen.getByText("Thử lưu lại"));
    await flush();
    expect(onSaveNote).toHaveBeenCalledTimes(2);
    expect(screen.getByText("Đã lưu")).toBeTruthy();
  });

  it("trả lời xong thì focus nút lưu mà không cuộn (không mất phần đầu câu trả lời)", async () => {
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    const { a } = setup();
    await flush();
    await stream(a, delta("đáp"), finished(usage));
    const save = screen.getByText("Lưu thành ghi chú").closest("button")!;
    expect(document.activeElement).toBe(save);
    expect(focus.mock.contexts).toContain(save);
    expect(focus.mock.calls[focus.mock.contexts.indexOf(save)][0]).toEqual({ preventScroll: true });
  });

  it("giữ hướng mở cố định khi câu trả lời dài thêm", async () => {
    const { a } = setup();
    await flush();
    const popup = screen.getByRole("dialog", { name: "Giải thích" });
    const side = popup.getAttribute("data-side");
    expect(side === "top" || side === "bottom").toBe(true);
    for (let i = 0; i < 5; i++) await stream(a, delta("dòng rất dài của câu trả lời. ".repeat(40)));
    await stream(a, finished(usage));
    expect(screen.getByRole("dialog", { name: "Giải thích" }).getAttribute("data-side")).toBe(side);
  });

  it("Stop gửi hủy và giữ phần đã có", async () => {
    const { a } = setup();
    await flush();
    await stream(a, delta("một phần"));
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await flush();
    expect(a.cancels).toEqual([a.requests[0].id]);
    expect(screen.getByText("Đã dừng.")).toBeTruthy();
    expect(screen.getByText("một phần")).toBeTruthy();
    expect(screen.getByText("Lưu thành ghi chú")).toBeTruthy();
  });

  it("trợ lý chết giữa chừng thì báo lỗi thay vì chờ mãi", async () => {
    const { a } = setup();
    await flush();
    await stream(a, runError("tiến trình trợ lý đã thoát", "interrupted"));
    expect(screen.getByRole("alert").textContent).toBe("tiến trình trợ lý đã thoát");
    expect(screen.queryByRole("status", { name: "Đang chờ trả lời" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  });

  it("Rust báo tiến trình trợ lý hỏng thì thành lỗi và hủy request", async () => {
    const { a, view, props } = setup();
    await flush();
    view.rerender(<ExplainCard key="k1" {...props} assistDown="Trợ lý đã dừng." />);
    await flush();
    expect(screen.getByRole("alert").textContent).toBe("Trợ lý đã dừng.");
    expect(a.cancels).toHaveLength(1);
  });

  it("mở thẻ mới hủy request cũ; đóng cũng hủy", async () => {
    const { a, props, view } = setup();
    await flush();
    view.rerender(<ExplainCard key="k2" {...props} />);
    await flush();
    expect(a.requests).toHaveLength(2);
    expect(a.cancels).toEqual([a.requests[0].id]);
    // late events from the old request do not leak into the new card
    await act(async () => {
      a.emit(delta("của thẻ cũ"), 0);
      await settle();
    });
    expect(screen.queryByText("của thẻ cũ")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(props.onClose).toHaveBeenCalled();
    view.unmount();
    await flush();
    expect(a.cancels).toEqual([a.requests[0].id, a.requests[1].id]);
    expect(a.listeners()).toBe(0);
  });

  it("bấm Giải thích nhiều lần liền chỉ để request cuối còn sống", async () => {
    const { a, props, view } = setup();
    for (const k of ["k2", "k3", "k4"]) view.rerender(<ExplainCard key={k} {...props} />);
    await flush();
    expect(a.requests).toHaveLength(4);
    expect(new Set(a.cancels)).toEqual(new Set(a.requests.slice(0, 3).map((r) => r.id)));
  });

  it("Esc đóng thẻ; bấm ra ngoài khi đang trả lời thì không", async () => {
    const { props } = setup();
    await flush();
    fireEvent.pointerDown(document.body);
    fireEvent.mouseDown(document.body);
    expect(props.onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Giải thích" })).toBeTruthy();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(props.onClose).toHaveBeenCalledTimes(1);
  });

  it("đoạn trích dài có Xem thêm và Thu gọn; đoạn ngắn thì không", () => {
    const long = { ...target, text: "x ".repeat(200) };
    const { view, props } = setup({ target: long });
    const more = screen.getByRole("button", { name: "Xem thêm" });
    expect(more.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(more);
    expect(screen.getByRole("button", { name: "Thu gọn" }).getAttribute("aria-expanded")).toBe("true");
    view.rerender(<ExplainCard key="k2" {...props} target={target} />);
    expect(screen.queryByRole("button", { name: "Xem thêm" })).toBeNull();
  });

  it("hiện câu trả lời của model an toàn (không HTML, không ảnh, không link)", async () => {
    const { a } = setup();
    await flush();
    await stream(
      a,
      delta('<img src=x onerror="window.__pwned=1"> ![](http://x/y.png) [x](javascript:alert(1)) <script>window.__pwned=2</script>'),
      finished(usage),
    );
    const body = screen.getByRole("dialog", { name: "Giải thích" });
    expect(body.querySelector("img, script, a, iframe")).toBeNull();
    expect(body.textContent).toContain("<img src=x onerror=");
    expect(body.textContent).toContain("<script>");
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });

  it("cắt phần đã chọn rất dài đúng bằng phần được gửi", () => {
    expect(clipQuote("x".repeat(5000)).length).toBe(4000 + " […]".length);
    expect(clipQuote("ngắn")).toBe("ngắn");
  });

  it("cửa sổ ≤560px: thẻ là ngăn kéo từ đáy", async () => {
    vi.spyOn(window, "matchMedia").mockImplementation(
      (query: string) =>
        ({
          matches: true,
          media: query,
          addEventListener: () => undefined,
          removeEventListener: () => undefined,
        }) as unknown as MediaQueryList,
    );
    setup();
    await flush();
    expect(document.querySelector('[data-slot="drawer-popup"]')).not.toBeNull();
    expect(screen.getByRole("button", { name: "Đóng" }).closest(".pt-ui")).not.toBeNull();
  });
});
