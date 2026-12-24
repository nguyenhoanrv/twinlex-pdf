// Explicit renderers of a whole-book answer's steps in the Ask AI thread: the core's `search_book` tool call (searching, then which pages
// were read) and the progress of the book index while it is built (`ACTIVITY_SNAPSHOT` `book_index`, shown as a data part), with Stop.
// Nothing here renders text from the tool result as markup: page numbers and counts only.
import { type DataMessagePartProps, type ToolCallMessagePartProps, useAui, useAuiState } from "@assistant-ui/react";
import { BookOpen } from "lucide-react";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { Progress, ProgressLabel, ProgressValue } from "@/components/ui/progress";
import { Spinner } from "@/components/ui/spinner";
import { bookSearchOf } from "../../state/chat";

/** Name the assistant-ui AG-UI runtime gives the data part of an `ACTIVITY_SNAPSHOT` with activity type `book_index`. */
export const INDEX_ACTIVITY_PART = "agui-activity/book_index";

const MAX_LISTED_PAGES = 8;

/** "tr. 3, 12, 51" (distinct pages in order of first citation, at most MAX_LISTED_PAGES, then "…"). */
export function pageList(pages: readonly number[]): string {
  const distinct = [...new Set(pages)];
  const shown = distinct.slice(0, MAX_LISTED_PAGES).join(", ");
  return `tr. ${shown}${distinct.length > MAX_LISTED_PAGES ? ", …" : ""}`;
}

/** The search card: "Đang tìm trong sách…" while the core searches, then what it read. */
export function BookSearchCard({ result }: ToolCallMessagePartProps) {
  const search = result === undefined ? null : bookSearchOf(result);
  if (result === undefined)
    return (
      <div className="flex items-center gap-2 rounded-md border px-2.5 py-1.5 text-sm text-muted-foreground">
        <Spinner aria-hidden />
        <span>Đang tìm trong sách…</span>
      </div>
    );
  if (!search) return null;
  const pages = search.passages.map((p) => p.page);
  return (
    <div className="flex flex-col gap-0.5 rounded-md border px-2.5 py-1.5 text-sm text-muted-foreground">
      <div className="flex items-center gap-2">
        <BookOpen className="size-4 shrink-0" aria-hidden />
        <span>{search.passages.length ? `Đã đọc ${search.passages.length} đoạn ở ${pageList(pages)}` : "Không có đoạn nào để đọc"}</span>
      </div>
      {search.skippedPages > 0 && <span className="text-xs">{search.skippedPages} trang chưa tìm được (scan chưa dịch)</span>}
    </div>
  );
}

const progressSchema = z.object({
  stage: z.enum(["start", "download", "index", "done"]).catch("start"),
  done: z.number().min(0).catch(0),
  total: z.number().min(0).catch(0),
});

const MB = 1024 * 1024;

/** Label and percentage of one progress snapshot (percentage null while unknown). */
export function progressText(raw: unknown): { label: string; percent: number | null } | null {
  const parsed = progressSchema.safeParse(raw);
  if (!parsed.success || parsed.data.stage === "done") return null;
  const { stage, done, total } = parsed.data;
  const percent = total > 0 ? Math.min(100, Math.round((done / total) * 100)) : null;
  if (stage === "download")
    return { label: `Đang tải model tìm kiếm (${Math.round(done / MB)}/${Math.round(total / MB)} MB, chỉ lần đầu)`, percent };
  if (stage === "index") return { label: `Đang lập chỉ mục sách (${done}/${total} đoạn, chỉ lần đầu)`, percent };
  return { label: "Đang chuẩn bị chỉ mục sách…", percent: null };
}

/** Progress of the book index while it is built, with Stop (stops the question and the build). Gone once the answer is no longer running
 *  (stopped or failed mid-build: the last snapshot is not "done"). */
export function IndexProgressCard({ data }: DataMessagePartProps) {
  const aui = useAui();
  const running = useAuiState((s) => s.message.status?.type === "running");
  const text = progressText(data);
  if (!text || !running) return null;
  return (
    <div className="flex flex-col gap-1.5 rounded-md border px-2.5 py-2">
      <Progress value={text.percent} className="gap-1.5">
        <ProgressLabel className="text-xs font-normal text-muted-foreground">{text.label}</ProgressLabel>
        {text.percent !== null && <ProgressValue className="text-xs" />}
      </Progress>
      <div>
        <Button variant="outline" size="xs" onClick={() => aui.thread().cancelRun()}>
          Hủy
        </Button>
      </div>
    </div>
  );
}
