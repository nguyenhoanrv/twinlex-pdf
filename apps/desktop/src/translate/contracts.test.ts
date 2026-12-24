// The UI readers over the packages/contracts corpus: the types moved to the generated ones, but the handling of broken data
// (repair field by field, drop item by item, never throw) must stay exactly as before. Each corpus-invalid file has its result
// pinned to today's behavior; changing a rescue rule so that any one file differs turns this test red.

import { readdirSync, readFileSync } from "node:fs";
import { EventType } from "@ag-ui/core";
import { EventSchemas } from "@ag-ui/core/schemas";
import { NotesFileJsonSchema } from "@twinlex/contracts/notes";
import { describe, expect, expectTypeOf, it } from "vitest";
import { parseParagraphMap } from "../pdf/parmap";
import { sanitizeChat } from "../state/chat";
import { type OverrideEntry, overridesFile, sanitizeOverrides } from "../state/edits";
import { sanitizeNotes } from "../state/notes";
import { emptyQueue, type JobOptions, type QueueAction, type QueueJob, queueReducer } from "../state/queue";
import { settle } from "../test/fake-assist";
import { type AskTransport, type AssistEvent, ask, type RawAssistEvent } from "./assist";
import type { PassUsage, ProxyStats, RecentEntry, TranslateEvent, TranslateResult } from "./client";
import { type ChatFile, HIGHLIGHT_COLORS, type NotesFile, type OverridesFile, type ParagraphMapFile, type RunRecord } from "./sidecar";

const contracts = new URL("../../../../packages/contracts/", import.meta.url);
const text = (path: string) => readFileSync(new URL(path, contracts), "utf8");
const json = (path: string): unknown => JSON.parse(text(path));
const lines = (path: string): Record<string, unknown>[] =>
  text(path)
    .split("\n")
    .filter((l) => l.trim())
    .map((l) => JSON.parse(l) as Record<string, unknown>);
const files = (dir: string) => readdirSync(new URL(dir, contracts)).filter((f) => /\.jsonl?$/.test(f));

describe("kiểu sinh ra dưới tên cũ", () => {
  it("HIGHLIGHT_COLORS trùng enum HighlightColor của schema", () => {
    const definitions = NotesFileJsonSchema.definitions as Record<string, { enum?: unknown[] }>;
    expect([...HIGHLIGHT_COLORS]).toEqual(definitions.HighlightColor.enum);
  });

  it("các khóa app đã dựa vào vẫn có kiểu như trước", () => {
    expectTypeOf<TranslateResult["run_ids"]>().toEqualTypeOf<string[]>();
    expectTypeOf<TranslateResult["outputs"]>().toEqualTypeOf<string[]>();
    expectTypeOf<TranslateResult["title"]>().toEqualTypeOf<string | null>();
    expectTypeOf<TranslateResult["model"]>().toEqualTypeOf<string | undefined>();
    expectTypeOf<PassUsage["cost_usd"]>().toEqualTypeOf<number | null>();
    expectTypeOf<ProxyStats["requests"]>().toEqualTypeOf<number>();
    expectTypeOf<RecentEntry["total_pages"]>().toEqualTypeOf<number | null>();
    expectTypeOf<RecentEntry["last_page"]>().toEqualTypeOf<number | null>();
    expectTypeOf<RunRecord["model"]>().toEqualTypeOf<string | null>();
    expectTypeOf<RunRecord["pdf"]>().toEqualTypeOf<string>();
    expectTypeOf<NotesFile["version"]>().toEqualTypeOf<2>();
    expectTypeOf<ChatFile["version"]>().toEqualTypeOf<2>();
    expectTypeOf<OverridesFile["version"]>().toEqualTypeOf<1>();
    expectTypeOf<ParagraphMapFile["version"]>().toEqualTypeOf<1>();
    expectTypeOf<Extract<TranslateEvent, { type: "stage" }>["cost_usd"]>().toEqualTypeOf<number | null>();
    expectTypeOf<Extract<TranslateEvent, { type: "done" }>["result"]>().toEqualTypeOf<TranslateResult>();
    expectTypeOf<Extract<AssistEvent, { type: EventType.TEXT_MESSAGE_CONTENT }>["delta"]>().toEqualTypeOf<string>();
    expectTypeOf<Extract<AssistEvent, { type: EventType.RUN_ERROR }>["code"]>().toEqualTypeOf<string | undefined>();
  });
});

/** The three files the app writes: rebuilds exactly the object the app sends to Rust to write (`NotesStore`, `ChatStore`, `OverridesStore`). */
const written = {
  notes: (raw: unknown): NotesFile => ({ version: 2, highlights: sanitizeNotes(raw) }),
  chat: (raw: unknown): ChatFile => ({ version: 2, messages: sanitizeChat(raw) }),
  overrides: (raw: unknown): OverridesFile => overridesFile(sanitizeOverrides(raw)),
};

describe("corpus đúng: đọc rồi ghi lại không đổi gì", () => {
  for (const kind of ["notes", "chat", "overrides"] as const) {
    for (const f of files(`corpus/${kind}`)) {
      it(`${kind}/${f}: cùng khóa, cùng thứ tự khóa, cùng giá trị`, () => {
        const raw = text(`corpus/${kind}/${f}`);
        expect(JSON.stringify(written[kind](JSON.parse(raw)))).toBe(JSON.stringify(JSON.parse(raw)));
      });
    }
  }

  // Bytes of the file: Rust writes compact JSON plus a newline. The only difference is the float form: serde_json writes `0.0`, JSON.stringify writes `0`
  // (notes/current.json has the box [0.0, 0.0, 1.0, 1.0]); the value is the same.
  it.each(["chat/current.json", "chat/empty.json", "overrides/current.json", "overrides/empty.json", "notes/empty.json"])(
    "%s: JSON.stringify của app ra đúng từng byte của file",
    (f) => {
      const raw = text(`corpus/${f}`);
      const kind = f.split("/")[0] as keyof typeof written;
      expect(JSON.stringify(written[kind](JSON.parse(raw))) + "\n").toBe(raw);
    },
  );

  it.each(files("corpus/paragraphs"))(
    "paragraphs/%s: giữ mọi đoạn, chỉ điền mặc định (book_rev 0, layout_label null, dst_boxes rỗng là src_box)",
    (f) => {
      const raw = json(`corpus/paragraphs/${f}`) as Record<string, unknown> & { paragraphs: Record<string, unknown>[] };
      const { generator: _generator, ...rest } = raw;
      expect(parseParagraphMap(raw)).toEqual({
        ...rest,
        book_rev: raw.book_rev ?? 0,
        paragraphs: raw.paragraphs.map((p) => ({
          ...p,
          layout_label: p.layout_label ?? null,
          dst_boxes: (p.dst_boxes as unknown[]).length ? p.dst_boxes : [p.src_box],
        })),
      });
    },
  );
});

const base = {
  notes: () => (json("corpus/notes/current.json") as NotesFile).highlights,
  chat: () => (json("corpus/chat/current.json") as ChatFile).messages,
  overrides: () => sanitizeOverrides(json("corpus/overrides/current.json")),
  paragraphs: () => parseParagraphMap(json("corpus/paragraphs/current.json"))!.paragraphs,
};
const without = <T extends { id: string }>(list: T[], id: string) => list.filter((x) => x.id !== id);
const patch = <T extends { id: string }>(list: T[], id: string, change: Partial<T>) =>
  list.map((x) => (x.id === id ? { ...x, ...change } : x));

/**
 * Today's result of each `readable/` and `corpus-invalid/` file through the UI reader. Each file is `current.json` with one
 * broken spot in its first item (`h1`, `c1`, `p1-02-3f9a1c`, `p1-01-01b808`); the citation files of chat break the cited answer (`c4`).
 */
const expected: Record<string, () => unknown> = {
  // notes: a broken id, side, page or color drops the highlight; another broken field is repaired; unknown keys are ignored; `version` and `offset < -1` are not checked.
  "corpus/notes/readable/one-broken-item.json": () => patch(base.notes(), "h1", { text: "" }),
  "corpus/notes/readable/v1.json": () => [],
  "corpus-invalid/notes/fractional-page.json": () => without(base.notes(), "h1"),
  "corpus-invalid/notes/missing-created-at.json": () => patch(base.notes(), "h1", { created_at: new Date(0).toISOString() }),
  "corpus-invalid/notes/negative-page.json": () => without(base.notes(), "h1"),
  "corpus-invalid/notes/offset-below-minus-one.json": () => patch(base.notes(), "h1", { offset: -2 }),
  "corpus-invalid/notes/three-number-box.json": () => patch(base.notes(), "h1", { rects: [] }),
  "corpus-invalid/notes/unknown-color.json": () => without(base.notes(), "h1"),
  "corpus-invalid/notes/unknown-key.json": () => base.notes(),
  "corpus-invalid/notes/unknown-side.json": () => without(base.notes(), "h1"),
  "corpus-invalid/notes/unknown-top-key.json": () => base.notes(),
  "corpus-invalid/notes/version-string.json": () => base.notes(),
  // chat: a broken role or content drops the message; a citation without a page is dropped; an unknown scope is left out; unknown keys
  // (an excerpt stored in a citation included) are not kept; `version` is not checked.
  "corpus-invalid/chat/citation-with-excerpt.json": () => base.chat(),
  "corpus-invalid/chat/citation-without-page.json": () =>
    patch(base.chat(), "c4", {
      citations: base
        .chat()
        .find((m) => m.id === "c4")!
        .citations!.slice(0, 1),
    }),
  "corpus-invalid/chat/unknown-scope.json": () =>
    base.chat().map((m) => (m.id === "c4" ? Object.fromEntries(Object.entries(m).filter(([k]) => k !== "scope")) : m)),
  "corpus/chat/readable/one-broken-item.json": () => without(base.chat(), "c1"),
  "corpus-invalid/chat/missing-content.json": () => without(base.chat(), "c1"),
  "corpus-invalid/chat/negative-version.json": () => base.chat(),
  "corpus-invalid/chat/unknown-key.json": () => base.chat(),
  "corpus-invalid/chat/unknown-role.json": () => without(base.chat(), "c1"),
  // overrides: a missing `translation` drops the item, a missing `src_text` becomes ""; `items` being an array leaves no items; `version` is not checked.
  "corpus/overrides/readable/one-broken-item.json": () => without(base.overrides(), "p1-02-3f9a1c"),
  "corpus-invalid/overrides/items-array.json": () => [],
  "corpus-invalid/overrides/missing-src-text.json": () => patch<OverrideEntry>(base.overrides(), "p1-02-3f9a1c", { src_text: "" }),
  "corpus-invalid/overrides/unknown-key.json": () => base.overrides(),
  "corpus-invalid/overrides/version-string.json": () => base.overrides(),
  // paragraphs: a paragraph with a wrong page or box is dropped, an unknown `kind` is read as body; a `version` other than 1 or a non-array `paragraphs` makes the whole file null.
  "corpus/paragraphs/readable/one-broken-record.json": () => without(base.paragraphs(), "p1-01-01b808"),
  "corpus-invalid/paragraphs/page-zero.json": () => without(base.paragraphs(), "p1-01-01b808"),
  "corpus-invalid/paragraphs/paragraphs-object.json": () => null,
  "corpus-invalid/paragraphs/unknown-kind.json": () => base.paragraphs(),
  "corpus-invalid/paragraphs/version-string.json": () => null,
};

const readers: Record<string, (raw: unknown) => unknown> = {
  notes: sanitizeNotes,
  chat: sanitizeChat,
  overrides: sanitizeOverrides,
  paragraphs: (raw) => parseParagraphMap(raw)?.paragraphs ?? null,
};

describe("corpus readable/ và corpus-invalid/: xử lý đúng như hiện nay, không ném lỗi", () => {
  const all = Object.keys(readers).flatMap((kind) =>
    [`corpus/${kind}/readable`, `corpus-invalid/${kind}`].flatMap((dir) => files(dir).map((f) => [kind, `${dir}/${f}`] as const)),
  );

  it("mọi file đều có kết quả được chốt", () => {
    expect(all.map(([, path]) => path).sort()).toEqual(Object.keys(expected).sort());
  });

  it.each(all)("%s: %s", (kind, path) => {
    expect(readers[kind](json(path))).toEqual(expected[path]());
  });

  it('highlight có `text` sai kiểu được sửa thành "", các highlight khác giữ nguyên từng byte', () => {
    const repaired = sanitizeNotes(json("corpus/notes/readable/one-broken-item.json"));
    const good = base.notes();
    expect(repaired[0]).toEqual({ ...good[0], text: "" });
    expect(JSON.stringify(repaired.slice(1))).toBe(JSON.stringify(good.slice(1)));
  });

  it("một override hỏng không làm mất các override khác", () => {
    const kept = sanitizeOverrides(json("corpus/overrides/readable/one-broken-item.json"));
    expect(kept.map((o) => o.id)).toEqual(["p2-01-77ab02"]);
    expect(JSON.stringify(overridesFile(kept).items)).toBe(
      JSON.stringify({ "p2-01-77ab02": (json("corpus/overrides/current.json") as OverridesFile).items["p2-01-77ab02"] }),
    );
  });
});

// ---------- The --progress-json stream ----------

const options: JobOptions = { model: null, noReview: false, ignoreCache: false };
const startJob: QueueAction[] = [
  { type: "add", id: "j", pdf: "/data/papers/sparse-routing.pdf", outDir: "/data/papers/sparse-routing-vi", options },
  { type: "starting", id: "j", now: 1 },
  { type: "started", id: "j" },
];
const runEvents = (events: unknown[]): QueueJob => {
  const actions = events.map((event, i): QueueAction => ({ type: "event", id: "j", event: event as TranslateEvent, now: 10 + i }));
  return [...startJob, ...actions].reduce(queueReducer, emptyQueue).jobs[0];
};
const withUnknownKeys = (e: Record<string, unknown>) => ({ ...e, extra: { nested: [1, 2] }, schema_version: 9 });

describe("luồng --progress-json: khóa lạ không làm phiên dịch sập", () => {
  it.each(files("corpus/progress-event"))("progress-event/%s: cùng trạng thái job có hay không có khóa lạ", (f) => {
    const events = lines(`corpus/progress-event/${f}`);
    const plain = runEvents(events);
    const extra = runEvents(events.map(withUnknownKeys));
    expect(extra).toEqual(plain);
    expect(plain.outcome).not.toBeNull();
  });

  it("khóa lạ trong result của `done` được giữ nguyên trong kết quả của job", () => {
    const done = lines("corpus/progress-event/current.jsonl").find((e) => e.type === "done")!;
    const job = runEvents([{ ...done, result: { ...(done.result as object), future_key: [1] } }]);
    expect(job.outcome).toEqual({ kind: "done", result: { ...(done.result as object), future_key: [1] } });
  });

  it("corpus-invalid/progress-event: xử lý như hiện nay", () => {
    const one = (f: string) => runEvents(lines(`corpus-invalid/progress-event/${f}`));
    const idle = runEvents([]);
    // unknown event types are ignored
    expect(one("unknown-type.jsonl")).toEqual(idle);
    // an unknown stage and a missing `percent` are not checked: the received value is taken as is
    expect(one("unknown-stage.jsonl")).toMatchObject({ stage: "render", percent: 0, costUsd: 0 });
    expect(one("missing-percent.jsonl")).toMatchObject({ stage: "glossary", percent: undefined, costUsd: 0.00045 });
    // a `done` without `status` is still accepted as the result
    expect(one("done-without-status.jsonl").outcome).toMatchObject({ kind: "done", result: { input: "/data/papers/sparse-routing.pdf" } });
  });
});

// ---------- The assist protocol ----------

/** Fake transport: replays the given stdout lines, replacing their `id` with the question's id. */
function replay(events: Record<string, unknown>[]): AskTransport {
  let emit: (e: RawAssistEvent) => void = () => {};
  return {
    listen: async (fn) => {
      emit = fn;
      return () => (emit = () => {});
    },
    ask: async (id) => {
      // The raw corpus line, possibly malformed: exactly what Rust forwards verbatim.
      for (const e of events) emit(("id" in e ? { ...e, id } : e) as unknown as RawAssistEvent);
    },
    cancel: async () => {},
  };
}

async function collect(events: Record<string, unknown>[]): Promise<AssistEvent[]> {
  const handle = ask({ mode: "explain", model: "", outDir: "/data/papers/sparse-routing-vi", selection: "sparse routing" }, replay(events));
  const seen: AssistEvent[] = [];
  for await (const e of handle.events) seen.push(e);
  await settle();
  return seen;
}

const types = (events: AssistEvent[]) => events.map((e) => e.type);
const run = (events: Record<string, unknown>[], id: string) => events.filter((e) => e.id === id);

describe("giao thức assist: sự kiện AG-UI trong phong bì {id, event}", () => {
  const all = files("corpus/assist-event").flatMap((f) => lines(`corpus/assist-event/${f}`));

  it("mọi sự kiện của câu hỏi trong corpus qua @ag-ui/core", () => {
    const events = all.filter((e) => "event" in e);
    expect(events.length).toBeGreaterThan(5);
    for (const e of events) expect(EventSchemas.safeParse(e.event).success, JSON.stringify(e)).toBe(true);
  });

  it("phiên nhận đủ chữ và RUN_FINISHED khi phong bì và sự kiện có khóa lạ", async () => {
    const answer = [all.find((e) => e.type === "ready")!, ...run(all, "q1")]; // ready, then the whole run of q1
    const plain = await collect(answer);
    const extra = await collect(
      answer.map((e) => withUnknownKeys("event" in e ? { ...e, event: withUnknownKeys(e.event as Record<string, unknown>) } : e)),
    );
    const expected = [
      EventType.RUN_STARTED,
      EventType.TEXT_MESSAGE_START,
      EventType.TEXT_MESSAGE_CONTENT,
      EventType.TEXT_MESSAGE_CONTENT,
      EventType.TEXT_MESSAGE_END,
      EventType.RUN_FINISHED,
    ];
    expect(types(plain)).toEqual(expected);
    expect(types(extra)).toEqual(expected);
    expect(extra.map((e) => ("delta" in e ? e.delta : null))).toEqual(plain.map((e) => ("delta" in e ? e.delta : null)));
  });

  it("lỗi phiên (không id) bị bỏ qua; RUN_ERROR của câu hỏi (cancelled, interrupted, lỗi) kết thúc phiên", async () => {
    const general = all.filter((e) => e.type === "error" && !("id" in e));
    expect(general).toHaveLength(1);
    expect(await collect([...general, ...run(all, "q4")])).toEqual([
      { type: EventType.RUN_ERROR, message: "Đã dừng theo yêu cầu", code: "cancelled" },
    ]);
    expect(await collect(run(all, "q5"))).toMatchObject([{ type: EventType.RUN_ERROR, code: "interrupted" }]);
    expect(types(await collect([...run(all, "q3"), ...run(all, "q1")]))).toEqual([EventType.RUN_ERROR]);
  });

  it("corpus-invalid/assist-event: thiếu id thì bỏ qua, sai giao thức thì kết thúc bằng RUN_ERROR protocol", async () => {
    const one = (f: string) => lines(`corpus-invalid/assist-event/${f}`);
    const finish = run(all, "q2"); // RUN_FINISHED with an unknown price
    // an event without an id belongs to no question: dropped, the session goes on to RUN_FINISHED
    expect(types(await collect([...one("event-without-id.jsonl"), ...finish]))).toEqual([EventType.RUN_FINISHED]);
    // a line of the old protocol, or an event without `type`: a protocol error that ends the question instead of hanging it
    for (const f of ["old-delta.jsonl", "event-without-type.jsonl"]) {
      expect(await collect([...one(f), ...finish])).toMatchObject([{ type: EventType.RUN_ERROR, code: "protocol" }]);
    }
  });
});
