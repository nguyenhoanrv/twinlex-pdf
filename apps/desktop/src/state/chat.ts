// Chat in the sidebar: one thread per document, stored in `<out>/chat.json`.
// The assistant-ui runtime of the open document (reader/sidebar/chat-runtime.tsx) owns the messages on screen; `ChatStore` only reads and
// writes the file, bound to a single `outDir`, and the runtime reaches it through the history adapter below. Disposing the store on a
// document change makes every late write a no-op, so history is never written into another document by mistake.
import {
  type ExportedMessageRepository,
  type ExportedMessageRepositoryItem,
  fromThreadMessageLike,
  type ThreadHistoryAdapter,
  type ThreadMessage,
} from "@assistant-ui/react";
import { z } from "zod";
import type { ChatMessage, Side } from "../translate/assist";
import { type ChatCitation, type ChatEntry, type ChatFile, type ChatScope, emptySidecar, loadChat, saveChat } from "../translate/sidecar";
import { keepNewestWithin, type ListSnapshot, SidecarList } from "./sidecar-list";

/** Number of most recent messages sent to the LLM (the core side cuts at the same number). */
export const MAX_SENT = 20;
/** Maximum length of one outgoing message (the core cuts at 8000 characters). */
export const MAX_MESSAGE_CHARS = 8000;
/** Maximum length of the attached selection (the core cuts at 4000). */
export const MAX_SELECTION = 4000;
/** Maximum number of messages kept in chat.json; older messages are dropped on write. */
export const MAX_KEPT = 1000;
/** Default question of the first turn when "Hỏi tiếp" is pressed in the Explain card (matches the question the core uses for Explain). */
export const EXPLAIN_QUESTION = "Giải thích phần tôi đang chọn.";

export interface ChatIO {
  load(outDir: string): Promise<ChatFile>;
  save(outDir: string, chat: ChatFile): Promise<void>;
}

/** Context attached to the input box: the selection (quote card) and the paragraph containing it. */
export interface ChatContext {
  quote: string;
  paragraphId?: string;
  side?: Side;
}

let seq = 0;
const newEntryId = (): string => `c${Date.now().toString(36)}${(seq++).toString(36)}`;

const positive = z.number().int().min(1).max(4294967295);
const unit = z.number().min(0).max(1);
type CitationBox = NonNullable<ChatCitation["box"]>;
/** The excerpt's box on the original page, in the frame of the paragraph map's `src_box`. */
const boxSchema = z
  .tuple([unit, unit, unit, unit])
  .refine(([x0, y0, x1, y1]) => x0 <= x1 && y0 <= y1)
  .transform((b): CitationBox => [b[0], b[1], b[2], b[3]]);

/** One citation of an answer; a citation that cannot point anywhere is dropped, unknown keys (a stored excerpt) are not kept. */
const citationSchema = z.object({
  n: positive,
  page: positive,
  paragraph_id: z.string().min(1).optional().catch(undefined),
  translated: z.boolean(),
  box: boxSchema.optional().catch(undefined),
} satisfies Record<keyof ChatCitation, z.ZodType>);

/** A citation in the key order Rust writes (`n, page, paragraph_id, translated, box`), optional keys only when set. */
const citationFrom = ({ n, page, paragraph_id, translated, box }: z.output<typeof citationSchema>): ChatCitation => ({
  n,
  page,
  ...(paragraph_id ? { paragraph_id } : {}),
  translated,
  ...(box ? { box } : {}),
});

/** The citations of an answer: the valid ones, in the order written on disk; never throws. */
const citationsSchema = z
  .unknown()
  .optional()
  .transform((raw): ChatCitation[] => {
    if (!Array.isArray(raw)) return [];
    const out: ChatCitation[] = [];
    for (const item of raw) {
      const parsed = citationSchema.safeParse(item);
      if (parsed.success) out.push(citationFrom(parsed.data));
    }
    return out;
  });

// ---------- the core's whole-book search (`search_book`, run by the core, shown as a tool call) ----------

/** Name of the core-side tool of a whole-book question (assist.py `SEARCH_TOOL`). */
export const SEARCH_TOOL = "search_book";

/** One excerpt the core found: where it is (a citation) and a short extract for the search card. */
export interface BookPassage extends ChatCitation {
  excerpt?: string;
}

/** The `search_book` result: the excerpts numbered from 1 as the answer cites them, pages that could not be searched, a weak match. */
export interface BookSearch {
  passages: BookPassage[];
  skippedPages: number;
  belowThreshold: boolean;
}

const searchSchema = z.object({
  passages: z.array(z.unknown()),
  skipped_pages: z.number().int().min(0).catch(0),
  below_threshold: z.boolean().catch(false),
});

/** The `search_book` result (the tool result content, as a JSON string or already parsed), or null when it is not one; never throws. */
export function bookSearchOf(result: unknown): BookSearch | null {
  let raw = result;
  if (typeof raw === "string") {
    try {
      raw = JSON.parse(raw);
    } catch {
      return null;
    }
  }
  const parsed = searchSchema.safeParse(raw);
  if (!parsed.success) return null;
  const passages: BookPassage[] = [];
  for (const item of parsed.data.passages) {
    const citation = citationSchema.safeParse(item);
    if (!citation.success) continue;
    const excerpt = (item as { excerpt?: unknown }).excerpt;
    passages.push({ ...citationFrom(citation.data), ...(typeof excerpt === "string" && excerpt ? { excerpt } : {}) });
  }
  return { passages, skippedPages: parsed.data.skipped_pages, belowThreshold: parsed.data.below_threshold };
}

/** The citation table of a search (the excerpts without their extract). */
export const citationsOf = (search: BookSearch): ChatCitation[] => search.passages.map(({ excerpt: _, ...c }) => citationFrom(c));

/** The `search_book` result carried by a runtime message's tool-call part (a whole-book answer while it is on screen), or null. */
export function messageSearch(content: ThreadMessage["content"]): BookSearch | null {
  for (const part of content) {
    if (part.type === "tool-call" && part.toolName === SEARCH_TOOL && part.result !== undefined) return bookSearchOf(part.result);
  }
  return null;
}

/** Whether a runtime message is a whole-book answer (it has the search tool call, finished or not). */
export const isBookAnswer = (content: ThreadMessage["content"]): boolean =>
  content.some((p) => p.type === "tool-call" && p.toolName === SEARCH_TOOL);

/**
 * Data-salvage rules for each field of a message in chat.json (the shape is the `ChatEntry` type generated from the schema; `satisfies` forces every
 * field to have a rule). `role` and `content` decide whether the message is kept or dropped; any other field with the wrong type falls back to its default.
 */
const chatEntrySchema = z.object({
  id: z
    .string()
    .min(1)
    .catch(() => newEntryId()),
  role: z.enum(["user", "assistant"] as const satisfies readonly ChatEntry["role"][]),
  content: z.string(),
  paragraph_id: z.string().min(1).optional().catch(undefined),
  quote: z.string().min(1).optional().catch(undefined),
  scope: z
    .enum(["passage", "book"] as const satisfies readonly ChatScope[])
    .optional()
    .catch(undefined),
  citations: citationsSchema,
  created_at: z.string().catch(() => new Date(0).toISOString()),
} satisfies Record<keyof ChatEntry, z.ZodType>);

/** One message rebuilt in the key order Rust writes (`id, role, content, paragraph_id, quote, scope, citations, created_at`), optional keys only when set. */
function entryFrom(e: z.output<typeof chatEntrySchema>): ChatEntry {
  return {
    id: e.id,
    role: e.role,
    content: e.content,
    ...(e.paragraph_id ? { paragraph_id: e.paragraph_id } : {}),
    ...(e.quote ? { quote: e.quote } : {}),
    ...(e.scope ? { scope: e.scope } : {}),
    ...(e.citations.length ? { citations: e.citations } : {}),
    created_at: e.created_at,
  };
}

/** Validate chat.json read from disk (version 1 or 2: the version is not checked, version 2 only added optional fields). Never throws. */
export function sanitizeChat(raw: unknown): ChatEntry[] {
  const list = raw && typeof raw === "object" && Array.isArray((raw as ChatFile).messages) ? (raw as ChatFile).messages : [];
  const out: ChatEntry[] = [];
  for (const m of list as unknown[]) {
    const parsed = chatEntrySchema.safeParse(m);
    if (parsed.success) out.push(entryFrom(parsed.data));
  }
  return out.slice(-MAX_KEPT);
}

/** What the LLM history needs of a message. */
export type LlmEntry = Pick<ChatEntry, "role" | "content" | "quote" | "citations">;

/**
 * An earlier answer's `[n]` markers point into excerpts the LLM no longer sees: they become `[tr.N]` (page N) from the answer's citation table,
 * so the next turn cannot confuse them with the numbers of new excerpts. Markers without a citation are left as they are.
 */
export function pageMarkers(content: string, citations: readonly ChatCitation[] | undefined): string {
  if (!citations?.length) return content;
  const pages = new Map(citations.map((c) => [c.n, c.page]));
  return content.replace(citationMarkers(), (marker, inner: string) => {
    const cited = markerNumbers(inner).map((n) => pages.get(n));
    return cited.every((p) => p !== undefined) ? `[${cited.map((p) => `tr.${p}`).join(", ")}]` : marker;
  });
}

/** A citation marker of an answer: `[3]`, or several numbers in one pair of brackets (`[1, 4]`). A new global regex on every call. */
export const citationMarkers = (): RegExp => /\[(\d{1,4}(?:\s*,\s*\d{1,4})*)\]/g;

/** The numbers inside one marker (the text between the brackets). */
export const markerNumbers = (inner: string): number[] => inner.split(",").map((s) => Number(s.trim()));

/** LLM content of a message: a user message with a quote has the quote prepended (older turns keep their context). */
export function messageForLlm(e: LlmEntry): ChatMessage {
  const content =
    e.role === "user" && e.quote
      ? `Trích đoạn: "${e.quote.slice(0, MAX_SELECTION)}"\n\n${e.content}`
      : e.role === "assistant"
        ? pageMarkers(e.content, e.citations)
        : e.content;
  return { role: e.role, content: content.slice(0, MAX_MESSAGE_CHARS) };
}

/** The 20 most recent messages (empty ones dropped), starting with a user message if the cut falls in the middle of a question–answer pair. */
export function llmMessages(entries: readonly LlmEntry[], limit = MAX_SENT): ChatMessage[] {
  let recent = entries.filter((e) => e.content.trim()).slice(-limit);
  while (recent.length > 1 && recent[0].role === "assistant") recent = recent.slice(1);
  return recent.map(messageForLlm);
}

/** A message's quote card is only shown when it differs from the user message right before it (the same quote is not repeated). */
export function showQuote(entries: readonly Pick<ChatEntry, "role" | "quote" | "paragraph_id">[], index: number): boolean {
  const e = entries[index];
  if (e.role !== "user" || !e.quote) return false;
  for (let i = index - 1; i >= 0; i--) {
    if (entries[i].role === "user") return entries[i].quote !== e.quote || entries[i].paragraph_id !== e.paragraph_id;
  }
  return true;
}

/** chat.json of one document: read once, then appended to or cleared by the runtime of that document. Nothing else lives here. */
export class ChatStore extends SidecarList<ChatEntry> {
  constructor(outDir: string, onError: (message: string) => void, io: ChatIO = { load: loadChat, save: saveChat }) {
    super(
      {
        outDir,
        label: "lịch sử chat (chat.json)",
        load: async (dir) => (await io.load(dir)) ?? emptySidecar.chat(),
        // Oldest messages are dropped on write: at most `MAX_KEPT` messages and no more than the size Rust accepts (answers have no length limit).
        save: (dir, messages) => io.save(dir, { version: 2, messages: keepNewestWithin(messages.slice(-MAX_KEPT)) }),
        sanitize: sanitizeChat,
        onError,
      },
      { status: "loading", items: [], error: null },
    );
  }

  /** Resolves once the file has been read (or found broken). */
  whenLoaded(): Promise<ListSnapshot<ChatEntry>> {
    if (this.snap.status !== "loading") return Promise.resolve(this.snap);
    return new Promise((resolve) => {
      const off = this.subscribe(() => {
        if (this.snap.status === "loading") return;
        off();
        resolve(this.snap);
      });
    });
  }

  /** Adds a finished message. False when it cannot be stored (document closed, or the file is broken and must not be overwritten). */
  append(entry: ChatEntry): boolean {
    return this.apply((items) => [...items, entry]);
  }

  /** Empties the history (confirmation already asked in the UI). */
  clear(): boolean {
    return this.apply((items) => (items.length ? [] : items));
  }
}

// ---------- runtime messages <-> chat.json ----------

/** What the app keeps in a runtime message's `metadata.custom` (AG-UI carries it as the message's `metadata`). */
export interface ChatMessageMeta {
  quote?: string;
  paragraph_id?: string;
  scope?: ChatScope;
  citations?: ChatCitation[];
}

const metaSchema = chatEntrySchema.pick({ quote: true, paragraph_id: true, scope: true, citations: true });

/** The app's metadata of a runtime message (or of an AG-UI message), checked field by field; never throws. */
export function chatMeta(custom: unknown): ChatMessageMeta {
  const parsed = metaSchema.safeParse(custom && typeof custom === "object" ? custom : {});
  if (!parsed.success) return {};
  const { quote, paragraph_id, scope, citations } = parsed.data;
  return {
    ...(quote ? { quote } : {}),
    ...(paragraph_id ? { paragraph_id } : {}),
    ...(scope ? { scope } : {}),
    ...(citations.length ? { citations } : {}),
  };
}

const textOf = (message: Pick<ThreadMessage, "content">): string =>
  message.content
    .filter((p): p is Extract<ThreadMessage["content"][number], { type: "text" }> => p.type === "text")
    .map((p) => p.text)
    .join("\n\n");

/** A stored message as a runtime message (finished; the app's fields in `metadata.custom`). */
export function threadMessageOf(e: ChatEntry): ThreadMessage {
  const created = new Date(e.created_at);
  const meta = chatMeta(e);
  return fromThreadMessageLike(
    {
      id: e.id,
      role: e.role,
      content: [{ type: "text", text: e.content }],
      createdAt: Number.isNaN(created.getTime()) ? new Date(0) : created,
      ...(Object.keys(meta).length ? { metadata: { custom: { ...meta } } } : {}),
    },
    e.id,
    { type: "complete", reason: "unknown" },
  );
}

/**
 * The chat.json entry of a runtime message, or null when it is not kept: an answer that failed (error, process stopped, timeout) or has no
 * text. An answer stopped by the user (`cancelled`) keeps what had arrived.
 */
export function entryOf(message: ThreadMessage): ChatEntry | null {
  if (message.role !== "user" && message.role !== "assistant") return null;
  const content = textOf(message);
  if (message.role === "assistant") {
    const status = message.status;
    const kept = status?.type === "complete" || (status?.type === "incomplete" && status.reason === "cancelled");
    if (!kept || !content.trim()) return null;
  }
  const meta = chatMeta(message.metadata.custom);
  const created = message.createdAt instanceof Date && !Number.isNaN(message.createdAt.getTime()) ? message.createdAt : new Date();
  // A whole-book answer on screen carries its search as a tool call; a reloaded one carries the stored table in its metadata.
  const search = message.role === "assistant" ? messageSearch(message.content) : null;
  const book = message.role === "assistant" && isBookAnswer(message.content);
  return entryFrom({
    id: message.id,
    role: message.role,
    content,
    paragraph_id: message.role === "user" ? meta.paragraph_id : undefined,
    quote: message.role === "user" ? meta.quote : undefined,
    scope: message.role === "assistant" ? (book ? "book" : meta.scope) : undefined,
    citations: message.role === "assistant" ? (search ? citationsOf(search) : (meta.citations ?? [])) : [],
    created_at: created.toISOString(),
  });
}

export interface ChatHistory extends ThreadHistoryAdapter {
  /** History was cleared: messages created before now (the answer being cancelled) are no longer written. */
  markCleared(): void;
}

/**
 * The runtime's history for one document. `load` waits until chat.json has been read; a broken file loads as empty (the input box stays locked
 * and nothing is written). `append` gets each user message when sent and each answer once it settles.
 */
export function chatHistory(store: ChatStore): ChatHistory {
  let clearedAt = Number.NEGATIVE_INFINITY;
  return {
    async load(): Promise<ExportedMessageRepository> {
      const snap = await store.whenLoaded();
      let parentId: string | null = null;
      const messages: ExportedMessageRepositoryItem[] = [];
      for (const e of snap.status === "ready" ? snap.items : []) {
        messages.push({ parentId, message: threadMessageOf(e) });
        parentId = e.id;
      }
      return { headId: parentId, messages };
    },
    async append({ message }: ExportedMessageRepositoryItem): Promise<void> {
      if (message.createdAt.getTime() <= clearedAt) return;
      const entry = entryOf(message);
      if (entry) store.append(entry);
    },
    markCleared() {
      clearedAt = Date.now();
    },
  };
}
