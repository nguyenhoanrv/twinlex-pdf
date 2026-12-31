// @vitest-environment happy-dom

import { readFileSync } from "node:fs";
import path from "node:path";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ChatStore, EXPLAIN_QUESTION } from "../../state/chat";
import { delta, type FakeAssist, fakeAssist, finished, runError, runStarted, settle, textEnd, textStart } from "../../test/fake-assist";
import { memoryIO } from "../../test/memory-chat-io";
import { ChatRuntimeHost, type ChatThread } from "./chat-runtime";

afterEach(cleanup);

const usage = { prompt_tokens: 1, completion_tokens: 1, cost_usd: null };

function host(store: ChatStore, a: FakeAssist, onThread: (t: ChatThread | null) => void, assistDown: string | null = null) {
  return <ChatRuntimeHost key={store.outDir} store={store} assistDown={assistDown} onThread={onThread} askFn={a.askFn} />;
}

async function mount(dir = "/d", disk = memoryIO(), a = fakeAssist()) {
  const store = new ChatStore(dir, () => undefined, disk.io);
  let current: ChatThread | null = null;
  const onThread = (t: ChatThread | null) => (current = t);
  const view = render(host(store, a, onThread));
  await act(async () => {
    await store.load();
    await settle();
  });
  return { store, a, disk, view, onThread, thread: () => current! };
}

const run = async (fn: () => void) =>
  act(async () => {
    fn();
    await settle();
  });

/** The core's events of the newest question, with its message id (`<request id>.answer`, one per question like the core). */
const events = (a: FakeAssist, index = a.requests.length - 1) => {
  const id = `${a.requests[index].id}.answer`;
  return { start: [runStarted(), textStart(id)], text: (t: string) => delta(t, id), end: [textEnd(id), finished(usage)] };
};
const emitAll = (a: FakeAssist, list: Parameters<FakeAssist["emit"]>[0][], index?: number) =>
  run(() => list.forEach((e) => a.emit(e, index)));

/** The core's events of one full answer. */
const answer = (a: FakeAssist, ...parts: string[]) => {
  const e = events(a);
  return emitAll(a, [...e.start, ...parts.map((t) => e.text(t)), ...e.end]);
};
/** The start of an answer, still streaming. */
const partial = (a: FakeAssist, text: string) => {
  const e = events(a);
  return emitAll(a, [...e.start, e.text(text)]);
};

const shown = (t: ChatThread) =>
  t.runtime.thread.getState().messages.map((m) => [m.role, m.content.map((p) => (p.type === "text" ? p.text : p.type)).join("")]);
const statusOf = (t: ChatThread, i: number) => t.runtime.thread.getState().messages[i]?.status;
const saved = (disk: ReturnType<typeof memoryIO>, dir = "/d") => disk.files[dir]?.messages.map((m) => [m.role, m.content]);

describe("runtime chat của một sách", () => {
  it("gửi, stream, lưu câu hỏi và câu trả lời vào chat.json phiên bản 2", async () => {
    const { a, disk, store, thread } = await mount();
    await run(() => thread().send("Giải thích giúp", { quote: "self-attention", paragraphId: "p1-04", side: "src" }, " m "));
    expect(a.requests[0].request).toMatchObject({
      mode: "chat",
      model: "m",
      outDir: "/d",
      selection: "self-attention",
      paragraphId: "p1-04",
      side: "src",
    });
    expect(a.requests[0].request.messages).toEqual([{ role: "user", content: 'Trích đoạn: "self-attention"\n\nGiải thích giúp' }]);
    expect(thread().runtime.thread.getState().isRunning).toBe(true);
    await answer(a, "Cơ chế ", "chú ý.");
    await act(() => store.flush());
    expect(shown(thread())).toEqual([
      ["user", "Giải thích giúp"],
      ["assistant", "Cơ chế chú ý."],
    ]);
    expect(thread().runtime.thread.getState().isRunning).toBe(false);
    expect(disk.files["/d"]).toMatchObject({ version: 2 });
    expect(disk.files["/d"].messages.map((m) => [m.role, m.content, m.quote, m.paragraph_id])).toEqual([
      ["user", "Giải thích giúp", "self-attention", "p1-04"],
      ["assistant", "Cơ chế chú ý.", undefined, undefined],
    ]);
    expect(a.listeners()).toBe(0);
  });

  it("Dừng giữa chừng: phần đã nhận vẫn hiện và được lưu", async () => {
    const { a, disk, store, thread } = await mount();
    await run(() => thread().send("hỏi", null, "m"));
    await partial(a, "một nửa");
    await run(() => thread().runtime.thread.cancelRun());
    await act(() => store.flush());
    expect(a.cancels).toEqual([a.requests[0].id]);
    expect(shown(thread())).toEqual([
      ["user", "hỏi"],
      ["assistant", "một nửa"],
    ]);
    expect(statusOf(thread(), 1)).toMatchObject({ type: "incomplete", reason: "cancelled" });
    expect(saved(disk)).toEqual([
      ["user", "hỏi"],
      ["assistant", "một nửa"],
    ]);
    expect(a.listeners()).toBe(0);
  });

  it("lõi xác nhận Dừng trước khi kịp trả chữ nào: câu hỏi kết thúc, không có câu trả lời rỗng trong file", async () => {
    const { disk, store, thread } = await mount();
    await run(() => thread().send("hỏi", null, "m"));
    await run(() => thread().runtime.thread.cancelRun());
    await act(() => store.flush());
    expect(thread().runtime.thread.getState().isRunning).toBe(false);
    expect(saved(disk)).toEqual([["user", "hỏi"]]);
  });

  it("tiến trình dừng giữa chừng (interrupted): báo lỗi, không lưu phần dở; lượt sau vẫn gửi được", async () => {
    const { a, disk, store, thread } = await mount();
    await run(() => thread().send("hỏi", null, "m"));
    await partial(a, "dở dang");
    await emitAll(a, [runError("Trợ lý dừng bất ngờ", "interrupted")]);
    await act(() => store.flush());
    expect(statusOf(thread(), 1)).toMatchObject({ type: "incomplete", reason: "error", error: "Trợ lý dừng bất ngờ" });
    expect(saved(disk)).toEqual([["user", "hỏi"]]);
    await run(() => thread().send("thử lại", null, "m"));
    expect(a.requests).toHaveLength(2);
    // the cut-off answer stays on screen but is not sent back to the model; the question before it is
    expect(a.requests[1].request.messages).toEqual([
      { role: "user", content: "hỏi" },
      { role: "user", content: "thử lại" },
    ]);
    await answer(a, "ổn rồi");
    await act(() => store.flush());
    expect(saved(disk)).toEqual([
      ["user", "hỏi"],
      ["user", "thử lại"],
      ["assistant", "ổn rồi"],
    ]);
  });

  it("trợ lý chết hẳn (assistDown): câu đang trả lời báo lỗi ngay, không lưu", async () => {
    const disk = memoryIO();
    const { a, store, thread, view, onThread } = await mount("/d", disk);
    await run(() => thread().send("hỏi", null, "m"));
    await partial(a, "đang");
    await act(async () => {
      view.rerender(host(store, a, onThread, "Trợ lý đã dừng."));
      await settle();
    });
    await act(() => store.flush());
    expect(statusOf(thread(), 1)).toMatchObject({ type: "incomplete", reason: "error", error: "Trợ lý đã dừng." });
    expect(thread().runtime.thread.getState().isRunning).toBe(false);
    expect(saved(disk)).toEqual([["user", "hỏi"]]);
    await run(() => thread().send("hỏi lại", null, "m"));
    expect(a.requests[1].request.messages?.map((m) => m.content)).toEqual(["hỏi", "hỏi lại"]);
  });

  it("đổi sách giữa lúc trả lời: câu cũ bị hủy, không ghi gì vào chat.json của sách mới", async () => {
    const disk = memoryIO();
    const a = fakeAssist();
    const first = await mount("/a", disk, a);
    await run(() => first.thread().send("hỏi sách A", null, "m"));
    await partial(a, "đang trả lời A");
    // What the controller does on a document change: the old store is closed, a new one is made for the new folder.
    first.store.dispose();
    const second = new ChatStore("/b", () => undefined, disk.io);
    let next: ChatThread | null = null;
    await act(async () => {
      first.view.rerender(host(second, a, (t) => (next = t)));
      await second.load();
      await settle();
    });
    const late = events(a, 0);
    await emitAll(a, [late.text(" tiếp"), ...late.end], 0);
    await act(() => Promise.all([first.store.flush(), second.flush()]));
    expect(a.cancels).toEqual([a.requests[0].id]);
    expect(saved(disk, "/a")).toEqual([["user", "hỏi sách A"]]);
    expect(disk.files["/b"]).toBeUndefined();
    expect(next!.outDir).toBe("/b");
    expect(shown(next!)).toEqual([]);
  });

  it("chat.json hỏng: khóa, không ghi gì, Hỏi tiếp từ thẻ Giải thích bị từ chối", async () => {
    const disk = memoryIO();
    disk.breakLoads("hỏng");
    const { thread } = await mount("/d", disk);
    expect(thread().runtime.thread.getState().isDisabled).toBe(true);
    expect(thread().seedFromExplain({ quote: "BERT" }, "BERT là…")).toBe(false);
    await act(() => settle());
    expect(shown(thread())).toEqual([]);
    expect(disk.writes).toEqual([]);
  });

  it("đang nạp chat.json thì khóa ô nhập", async () => {
    const disk = memoryIO();
    const store = new ChatStore("/d", () => undefined, disk.io);
    let thread: ChatThread | null = null;
    render(host(store, fakeAssist(), (t) => (thread = t)));
    await act(() => settle());
    expect(thread!.runtime.thread.getState().isDisabled).toBe(true);
    await act(async () => {
      await store.load();
      await settle();
    });
    expect(thread!.runtime.thread.getState().isDisabled).toBe(false);
  });

  it("Hỏi tiếp từ thẻ Giải thích: đúng một lượt, không gọi LLM, được lưu và gửi kèm lượt sau", async () => {
    const { a, disk, store, thread } = await mount();
    let ok = false;
    await run(() => (ok = thread().seedFromExplain({ quote: "BERT", paragraphId: "p1-01" }, "BERT là mô hình…")));
    await act(() => store.flush());
    expect(ok).toBe(true);
    expect(a.requests).toHaveLength(0);
    expect(shown(thread())).toEqual([
      ["user", EXPLAIN_QUESTION],
      ["assistant", "BERT là mô hình…"],
    ]);
    expect(disk.files["/d"].messages.map((m) => [m.role, m.content, m.quote, m.paragraph_id])).toEqual([
      ["user", EXPLAIN_QUESTION, "BERT", "p1-01"],
      ["assistant", "BERT là mô hình…", undefined, undefined],
    ]);
    await run(() => thread().send("Còn GPT?", { quote: "BERT", paragraphId: "p1-01" }, "m"));
    expect(a.requests[0].request.messages?.map((m) => m.role)).toEqual(["user", "assistant", "user"]);
  });

  it("Hỏi tiếp khi đang trả lời: câu đang chạy dừng lại (giữ phần đã nhận), rồi mới thêm lượt giải thích", async () => {
    const { a, disk, store, thread } = await mount();
    await run(() => thread().send("hỏi", null, "m"));
    await partial(a, "dở");
    await run(() => thread().seedFromExplain({ quote: "BERT" }, "giải thích"));
    await act(() => store.flush());
    expect(a.cancels).toHaveLength(1);
    expect(saved(disk)).toEqual([
      ["user", "hỏi"],
      ["assistant", "dở"],
      ["user", EXPLAIN_QUESTION],
      ["assistant", "giải thích"],
    ]);
  });

  it("Xóa lịch sử khi đang trả lời: câu đang chạy bị hủy và không được lưu, file trống", async () => {
    const { a, disk, store, thread } = await mount(
      "/d",
      memoryIO({ "/d": { version: 2, messages: [{ id: "1", role: "user", content: "cũ", created_at: "t" }] } }),
    );
    await run(() => thread().send("hỏi", null, "m"));
    await partial(a, "dở");
    await run(() => thread().clear());
    await act(() => store.flush());
    expect(a.cancels).toHaveLength(1);
    expect(shown(thread())).toEqual([]);
    expect(disk.files["/d"].messages).toEqual([]);
    await run(() => thread().send("mới", null, "m"));
    await answer(a, "trả lời mới");
    await act(() => store.flush());
    expect(saved(disk)).toEqual([
      ["user", "mới"],
      ["assistant", "trả lời mới"],
    ]);
    expect(a.requests[1].request.messages).toEqual([{ role: "user", content: "mới" }]);
  });

  it("mở chat.json phiên bản 1: hiện đúng, chỉ đọc thì không ghi lại; lần ghi đầu ra phiên bản 2", async () => {
    const v1 = JSON.parse(
      readFileSync(path.resolve("../../packages/desktop-core/tests/fixtures/sidecar-versions/chat.v1.json"), "utf8"),
    ) as unknown;
    const disk = memoryIO({ "/d": v1 });
    const { a, store, thread } = await mount("/d", disk);
    expect(shown(thread())).toEqual([
      ["user", "Câu hỏi?"],
      ["assistant", "Trả lời"],
    ]);
    await act(() => store.flush());
    expect(disk.writes).toEqual([]);
    await run(() => thread().send("tiếp", null, "m"));
    await answer(a, "ừ");
    await act(() => store.flush());
    expect(disk.files["/d"]).toMatchObject({ version: 2 });
    expect(saved(disk)).toEqual([
      ["user", "Câu hỏi?"],
      ["assistant", "Trả lời"],
      ["user", "tiếp"],
      ["assistant", "ừ"],
    ]);
  });

  it("lịch sử gửi lên chỉ có tin user/assistant, [n] của câu trả lời cũ thành [tr.N] theo bảng trích dẫn", async () => {
    const disk = memoryIO({
      "/d": {
        version: 2,
        messages: [
          { id: "1", role: "user", content: "Chương nào bàn về rate limiter?", created_at: "t" },
          {
            id: "2",
            role: "assistant",
            content: "Chương 4 [1] và trang 51 [2], còn [3] không có.",
            scope: "book",
            citations: [
              { n: 1, page: 12, paragraph_id: "p12-03", translated: true },
              { n: 2, page: 51, translated: false },
            ],
            created_at: "t",
          },
        ],
      },
    });
    const { a, thread } = await mount("/d", disk);
    await run(() => thread().send("Tóm tắt chương 4", null, "m"));
    expect(a.requests[0].request.messages).toEqual([
      { role: "user", content: "Chương nào bàn về rate limiter?" },
      { role: "assistant", content: "Chương 4 [tr.12] và trang 51 [tr.51], còn [3] không có." },
      { role: "user", content: "Tóm tắt chương 4" },
    ]);
  });
});
