import { fromThreadMessageLike } from "@assistant-ui/react";
import { describe, expect, it, vi } from "vitest";
import type { ChatEntry, ChatFile } from "../translate/sidecar";
import {
  bookSearchOf,
  type ChatIO,
  ChatStore,
  chatHistory,
  chatMeta,
  citationsOf,
  entryOf,
  llmMessages,
  MAX_SENT,
  pageMarkers,
  sanitizeChat,
  showQuote,
  threadMessageOf,
} from "./chat";
import { jsonBytes, keepNewestWithin, MAX_SAVE_BYTES } from "./sidecar-list";

function memoryIO(initial: Record<string, ChatFile> = {}) {
  const files: Record<string, ChatFile> = { ...initial };
  let fail: string | null = null;
  const io: ChatIO = {
    load: async (dir) => files[dir] ?? { version: 2, messages: [] },
    save: async (dir, chat) => {
      if (fail) throw new Error(fail);
      files[dir] = JSON.parse(JSON.stringify(chat));
    },
  };
  return { io, files, failSaves: (m: string | null) => (fail = m) };
}

const entry = (role: ChatEntry["role"], content: string, extra: Partial<ChatEntry> = {}): ChatEntry => ({
  id: `${role}-${content}`,
  role,
  content,
  created_at: "2026-11-21T00:00:00.000Z",
  ...extra,
});

async function ready(dir = "/d", disk = memoryIO()) {
  const errors: string[] = [];
  const store = new ChatStore(dir, (m) => errors.push(m), disk.io);
  await store.load();
  return { store, disk, errors };
}

describe("llmMessages", () => {
  it("chỉ gửi 20 tin gần nhất, bắt đầu bằng câu hỏi", () => {
    const list: ChatEntry[] = [];
    for (let i = 0; i < 15; i++) list.push(entry("user", `q${i}`), entry("assistant", `a${i}`));
    const sent = llmMessages(list);
    expect(sent.length).toBeLessThanOrEqual(MAX_SENT);
    expect(sent[0].role).toBe("user");
    expect(sent[sent.length - 1]).toEqual({ role: "assistant", content: "a14" });
    // the cut falls on an answer: the orphan answer at the start is dropped
    expect(llmMessages(list.slice(0, -1), 4).map((m) => m.content)).toEqual(["q13", "a13", "q14"]);
  });

  it("ghép trích đoạn vào câu hỏi, bỏ tin rỗng, cắt độ dài từng tin", () => {
    expect(
      llmMessages([entry("user", "nghĩa là gì?", { quote: "attention" }), entry("assistant", "  "), entry("user", "còn gì nữa")]),
    ).toEqual([
      { role: "user", content: 'Trích đoạn: "attention"\n\nnghĩa là gì?' },
      { role: "user", content: "còn gì nữa" },
    ]);
    expect(llmMessages([entry("user", "x".repeat(20000))])[0].content.length).toBe(8000);
  });

  it("câu trả lời cũ: [n] thành [tr.N] theo bảng trích dẫn", () => {
    const cited = entry("assistant", "Chương 4 [1], xem thêm [2] và [3].", {
      citations: [
        { n: 1, page: 12, translated: true },
        { n: 2, page: 51, translated: false },
      ],
    });
    expect(llmMessages([entry("user", "hỏi"), cited])[1].content).toBe("Chương 4 [tr.12], xem thêm [tr.51] và [3].");
    // a question keeps its brackets as typed
    expect(llmMessages([entry("user", "mục [1] là gì?", { citations: [{ n: 1, page: 3, translated: true }] })])[0].content).toBe(
      "mục [1] là gì?",
    );
  });
});

describe("pageMarkers", () => {
  it("không có trích dẫn thì giữ nguyên", () => {
    expect(pageMarkers("a [1]", undefined)).toBe("a [1]");
    expect(pageMarkers("a [1]", [])).toBe("a [1]");
    expect(pageMarkers("a [1][1]", [{ n: 1, page: 7, translated: true }])).toBe("a [tr.7][tr.7]");
  });

  it("một cặp ngoặc nhiều số: đổi hết khi số nào cũng có trích dẫn, không thì giữ nguyên", () => {
    const cites = [
      { n: 1, page: 7, translated: true },
      { n: 4, page: 51, translated: false },
    ];
    expect(pageMarkers("a [1, 4] b [1,4]", cites)).toBe("a [tr.7, tr.51] b [tr.7, tr.51]");
    expect(pageMarkers("a [1, 9]", cites)).toBe("a [1, 9]");
  });
});

describe("bookSearchOf", () => {
  it("đọc kết quả search_book (chuỗi JSON hoặc đã parse), bỏ đoạn hỏng, giữ khung hợp lệ", () => {
    const raw = {
      passages: [
        { n: 1, page: 3, translated: true, paragraph_id: "p3", box: [0.1, 0.2, 0.9, 0.3], excerpt: "x" },
        { n: 2, page: 51, translated: false, box: [0.9, 0.2, 0.1, 0.3] }, // reversed box: dropped, citation kept
        { n: 3, page: 4, translated: false, box: [0, 0, 1.5, 1] }, // outside the page
        { n: 0, page: 1, translated: true },
        "junk",
      ],
      skipped_pages: 2,
      below_threshold: true,
    };
    const search = bookSearchOf(JSON.stringify(raw));
    expect(search).toEqual(bookSearchOf(raw));
    expect(search).toEqual({
      passages: [
        { n: 1, page: 3, paragraph_id: "p3", translated: true, box: [0.1, 0.2, 0.9, 0.3], excerpt: "x" },
        { n: 2, page: 51, translated: false },
        { n: 3, page: 4, translated: false },
      ],
      skippedPages: 2,
      belowThreshold: true,
    });
    expect(citationsOf(search!)[0]).toEqual({ n: 1, page: 3, paragraph_id: "p3", translated: true, box: [0.1, 0.2, 0.9, 0.3] });
    expect(bookSearchOf("{not json")).toBeNull();
    expect(bookSearchOf({ hits: [] })).toBeNull();
    expect(bookSearchOf(undefined)).toBeNull();
  });
});

describe("showQuote", () => {
  it("chỉ hiện thẻ trích dẫn khi nó đổi so với câu hỏi trước", () => {
    const list = [
      entry("user", "a", { quote: "Q", paragraph_id: "p" }),
      entry("assistant", "b"),
      entry("user", "c", { quote: "Q", paragraph_id: "p" }),
      entry("user", "d", { quote: "R" }),
    ];
    expect(list.map((_, i) => showQuote(list, i))).toEqual([true, false, false, true]);
  });
});

describe("sanitizeChat", () => {
  it("bỏ tin hỏng; trường sai kiểu về mặc định", () => {
    const list = sanitizeChat({
      version: 1,
      messages: [
        { role: "system", content: "x" },
        { role: "user", content: 5 },
        { role: "assistant", content: "ok", paragraph_id: 3, scope: "web" },
        null,
      ],
    });
    expect(list).toHaveLength(1);
    expect(list[0]).toMatchObject({ role: "assistant", content: "ok" });
    expect(list[0]).not.toHaveProperty("paragraph_id");
    expect(list[0]).not.toHaveProperty("scope");
  });

  it("v2: giữ scope và các trích dẫn hợp lệ theo thứ tự trên đĩa, bỏ trích dẫn hỏng và khóa lạ", () => {
    const [m] = sanitizeChat({
      version: 2,
      messages: [
        {
          id: "c4",
          role: "assistant",
          content: "x [1] [2]",
          scope: "book",
          citations: [
            { n: 2, page: 51, translated: false },
            { n: 0, page: 3, translated: true },
            { n: 1, page: 12, paragraph_id: "p12", translated: true, excerpt: "đoạn" },
            { n: 3, translated: true },
            "x",
          ],
          created_at: "t",
        },
      ],
    });
    expect(m).toEqual({
      id: "c4",
      role: "assistant",
      content: "x [1] [2]",
      scope: "book",
      citations: [
        { n: 2, page: 51, translated: false },
        { n: 1, page: 12, paragraph_id: "p12", translated: true },
      ],
      created_at: "t",
    });
    expect(Object.keys(m)).toEqual(["id", "role", "content", "scope", "citations", "created_at"]);
    expect(sanitizeChat({ messages: [{ role: "assistant", content: "y", citations: "nope" }] })[0]).not.toHaveProperty("citations");
  });
});

describe("chatMeta", () => {
  it("chỉ lấy các trường của app, kiểm từng trường", () => {
    expect(
      chatMeta({ quote: "q", paragraph_id: "p", scope: "passage", citations: [{ n: 1, page: 2, translated: true }], other: 1 }),
    ).toEqual({
      quote: "q",
      paragraph_id: "p",
      scope: "passage",
      citations: [{ n: 1, page: 2, translated: true }],
    });
    expect(chatMeta({ quote: 5, scope: "x" })).toEqual({});
    expect(chatMeta(null)).toEqual({});
    expect(chatMeta("q")).toEqual({});
  });
});

describe("threadMessageOf / entryOf", () => {
  it("đi một vòng chat.json → runtime → chat.json không đổi", () => {
    const stored = [
      entry("user", "hỏi", { paragraph_id: "p1", quote: "attention" }),
      entry("assistant", "đáp [1]", { scope: "book", citations: [{ n: 1, page: 12, paragraph_id: "p12", translated: true }] }),
    ];
    expect(stored.map((e) => entryOf(threadMessageOf(e)))).toEqual(stored);
  });

  it("câu trả lời lỗi hoặc rỗng không được giữ; câu dừng giữa chừng thì giữ", () => {
    const answer = (status: Parameters<typeof fromThreadMessageLike>[2], text = "một nửa") =>
      fromThreadMessageLike(
        { id: "a", role: "assistant", content: [{ type: "text", text }], createdAt: new Date("2026-12-01T00:00:00Z") },
        "a",
        status,
      );
    expect(entryOf(answer({ type: "incomplete", reason: "cancelled" }))).toMatchObject({ role: "assistant", content: "một nửa" });
    expect(entryOf(answer({ type: "incomplete", reason: "error", error: "x" }))).toBeNull();
    expect(entryOf(answer({ type: "running" }))).toBeNull();
    expect(entryOf(answer({ type: "complete", reason: "stop" }, " "))).toBeNull();
  });

  it("câu hỏi không mang scope/citations, câu trả lời không mang quote", () => {
    const q = fromThreadMessageLike(
      {
        id: "u",
        role: "user",
        content: "hỏi",
        metadata: { custom: { quote: "q", scope: "book", citations: [{ n: 1, page: 1, translated: true }] } },
      },
      "u",
      { type: "complete", reason: "unknown" },
    );
    expect(entryOf(q)).toMatchObject({ quote: "q" });
    expect(entryOf(q)).not.toHaveProperty("scope");
    const a = fromThreadMessageLike(
      { id: "a", role: "assistant", content: "đáp", metadata: { custom: { quote: "q", paragraph_id: "p" } } },
      "a",
      { type: "complete", reason: "stop" },
    );
    expect(entryOf(a)).not.toHaveProperty("quote");
    expect(entryOf(a)).not.toHaveProperty("paragraph_id");
  });
});

describe("ChatStore", () => {
  it("ghi thêm tin đã xong vào chat.json bản 2; mở lại tài liệu thì còn lịch sử", async () => {
    const disk = memoryIO();
    const { store } = await ready("/d", disk);
    expect(store.append(entry("user", "hỏi 1"))).toBe(true);
    store.dispose();
    await store.flush();
    expect(disk.files["/d"]).toEqual({ version: 2, messages: [entry("user", "hỏi 1")] });
    const again = await ready("/d", disk);
    expect(again.store.items.map((m) => m.content)).toEqual(["hỏi 1"]);
  });

  it("đóng tài liệu: không ghi gì thêm, kể cả tin đến muộn", async () => {
    const disk = memoryIO();
    const { store } = await ready("/a", disk);
    store.dispose();
    expect(store.append(entry("user", "muộn"))).toBe(false);
    await store.flush();
    expect(disk.files["/a"]).toBeUndefined();
  });

  it("whenLoaded chờ đọc xong; file hỏng thì không ghi đè", async () => {
    let fail!: (e: Error) => void;
    const saves: ChatFile[] = [];
    const store = new ChatStore("/d", () => undefined, {
      load: () => new Promise((_, reject) => (fail = reject)),
      save: async (_, c) => void saves.push(c),
    });
    const loading = store.load();
    const loaded = store.whenLoaded();
    expect(store.getSnapshot().status).toBe("loading");
    fail(new Error("hỏng"));
    await loading;
    expect((await loaded).status).toBe("broken");
    expect(store.append(entry("user", "x"))).toBe(false);
    expect(store.clear()).toBe(false);
    await store.flush();
    expect(saves).toEqual([]);
  });

  it("xóa lịch sử", async () => {
    const disk = memoryIO({ "/d": { version: 2, messages: [entry("user", "a"), entry("assistant", "b")] } });
    const { store } = await ready("/d", disk);
    expect(store.clear()).toBe(true);
    await store.flush();
    expect(disk.files["/d"].messages).toEqual([]);
  });

  it("chỉ giữ các tin mới nhất vừa cỡ Rust nhận", async () => {
    const items = Array.from({ length: 10 }, (_, i) => ({ i, text: "x".repeat(100) }));
    const one = jsonBytes(items[0]) + 1;
    expect(keepNewestWithin(items, 2 + one * 3).map((x) => x.i)).toEqual([7, 8, 9]);
    expect(keepNewestWithin(items)).toBe(items); // fits: the array is not copied
    // Long answers (no limit): the chat.json written stays under the limit and keeps the newest message.
    const huge = "ữ".repeat(1_000_000); // 3 MB of UTF-8 per answer
    const messages: ChatEntry[] = Array.from({ length: 4 }, (_, i) => ({ id: `m${i}`, role: "assistant", content: huge, created_at: "t" }));
    const disk = memoryIO({ "/d": { version: 2, messages } });
    const { store } = await ready("/d", disk);
    store.append(entry("user", "mới"));
    await store.flush();
    const saved = disk.files["/d"].messages;
    expect(jsonBytes(saved)).toBeLessThanOrEqual(MAX_SAVE_BYTES);
    expect(saved[saved.length - 1]?.content).toBe("mới");
    expect(saved.length).toBeLessThan(messages.length + 1);
  });

  it("báo lỗi ghi file một lần", async () => {
    const disk = memoryIO();
    disk.failSaves("disk full");
    const { store, errors } = await ready("/d", disk);
    vi.useFakeTimers();
    try {
      store.append(entry("user", "q"));
      const done = store.flush();
      await vi.runAllTimersAsync(); // the retries are spaced out
      await done;
    } finally {
      vi.useRealTimers();
    }
    expect(errors.filter((e) => e.includes("chat.json") && e.includes("disk full"))).toHaveLength(1);
  });
});

describe("chatHistory", () => {
  it("nạp lịch sử thành một nhánh nối tiếp; file hỏng nạp rỗng", async () => {
    const disk = memoryIO({ "/d": { version: 2, messages: [entry("user", "a"), entry("assistant", "b")] } });
    const store = new ChatStore("/d", () => undefined, disk.io);
    const loading = chatHistory(store).load();
    await store.load();
    const repo = await loading;
    expect(repo.headId).toBe("assistant-b");
    expect(repo.messages.map((m) => [m.parentId, m.message.id])).toEqual([
      [null, "user-a"],
      ["user-a", "assistant-b"],
    ]);

    const broken = new ChatStore("/d", () => undefined, { load: () => Promise.reject(new Error("x")), save: async () => undefined });
    await broken.load();
    expect(await chatHistory(broken).load()).toEqual({ headId: null, messages: [] });
  });

  it("sau khi xóa lịch sử, câu đang trả lời dở (tạo trước lúc xóa) không được ghi", async () => {
    const disk = memoryIO();
    const { store } = await ready("/d", disk);
    const history = chatHistory(store);
    const old = threadMessageOf(entry("assistant", "cũ", { created_at: new Date(Date.now() - 1000).toISOString() }));
    history.markCleared();
    await history.append({ parentId: null, message: old });
    await history.append({
      parentId: null,
      message: threadMessageOf(entry("user", "mới", { created_at: new Date(Date.now() + 1000).toISOString() })),
    });
    await store.flush();
    expect(disk.files["/d"].messages.map((m) => m.content)).toEqual(["mới"]);
  });
});
