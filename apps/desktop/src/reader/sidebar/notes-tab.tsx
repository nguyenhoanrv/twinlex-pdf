import { zodResolver } from "@hookform/resolvers/zod";
import { cn } from "cn";
import { Download, ExternalLink, Pencil, Trash2 } from "lucide-react";
import { useMemo, useState, useSyncExternalStore } from "react";
import { Controller, useForm } from "react-hook-form";
import { z } from "zod";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, FieldDescription } from "@/components/ui/field";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { Reader } from "../../pdf/reader";
import { type NotesStore, sortHighlights } from "../../state/notes";
import { useAppState } from "../../state/store";
import { toasts } from "../../state/toasts";
import type { ExportReport } from "../../translate/client";
import type { Highlight, HighlightColor } from "../../translate/sidecar";
import { HIGHLIGHT_META, meaningOf } from "../floating/highlight-colors";
import { SafeMarkdown } from "../safe-markdown";
import { PanelBody, PanelHead, PanelNote } from "./panel";
import { VirtualList } from "./virtual-list";

const EMPTY = { status: "loading" as const, items: [] as Highlight[], error: null };
const none = () => () => undefined;

export const useNotes = (store: NotesStore | null) => useSyncExternalStore(store?.subscribe ?? none, store?.getSnapshot ?? (() => EMPTY));

const SWATCH: Record<HighlightColor, string> = Object.fromEntries(HIGHLIGHT_META.map((m) => [m.color, m.swatch])) as Record<
  HighlightColor,
  string
>;

type ColorFilter = "all" | HighlightColor;

/** Highlights passing the color filter and "only items with notes", sorted by page. */
export function filterNotes(list: readonly Highlight[], color: ColorFilter, withNote: boolean): Highlight[] {
  return sortHighlights(list).filter((h) => (color === "all" || h.color === color) && (!withNote || !!h.note?.trim()));
}

interface NotesTabProps {
  store: NotesStore | null;
  reader: Reader | null;
  /** Opens the floating Note card of a highlight for editing (color, note). */
  onEditNote(id: string): void;
  onExport?(side: "src" | "dst"): Promise<ExportReport | null>;
  onOpenExported?(path: string): Promise<void>;
}

/** Notes tab: highlights by page, filtered by color and "has note"; click to go to the paragraph, edit opens the note card, delete has Undo; PDF export. */
export function NotesTab({ store, reader, onEditNote, onExport, onOpenExported }: NotesTabProps) {
  const snap = useNotes(store);
  const { translation } = useAppState();
  const [color, setColor] = useState<ColorFilter>("all");
  const [withNote, setWithNote] = useState(false);
  const [exporting, setExporting] = useState(false);
  const list = useMemo(() => filterNotes(snap.items, color, withNote), [snap.items, color, withNote]);
  const count = (c: HighlightColor) => snap.items.filter((h) => h.color === c).length;
  const scope = translation?.result.out_dir ?? null;

  const head = (
    <PanelHead title="Ghi chú">
      {onExport && store && snap.items.length > 0 && !exporting && (
        <Button variant="ghost" size="sm" onClick={() => setExporting(true)} title="Xuất highlight thành chú thích PDF để mở bằng Preview">
          <Download />
          Xuất PDF
        </Button>
      )}
    </PanelHead>
  );
  if (!store || snap.status !== "ready")
    return (
      <>
        {head}
        <PanelBody>
          <PanelNote className={snap.status === "broken" ? "text-destructive" : undefined}>
            {!store ? "Dịch tài liệu để highlight và ghi chú." : snap.status === "loading" ? "Đang đọc…" : snap.error}
          </PanelNote>
        </PanelBody>
      </>
    );

  const remove = (h: Highlight) => {
    const index = store.items.findIndex((x) => x.id === h.id);
    store.remove(h.id);
    toasts.deleted("highlight", () => store.reinstate(h, index), scope);
  };
  const go = (h: Highlight) => {
    if (!reader?.overlay.revealHighlight(h)) reader?.goToPage(h.page);
  };

  return (
    <>
      {head}
      <PanelBody>
        {exporting && onExport && <ExportNotes onExport={onExport} onOpenExported={onOpenExported} onClose={() => setExporting(false)} />}
        {snap.items.length === 0 ? (
          <PanelNote>Chưa có highlight. Bôi chọn một đoạn trong bài rồi chọn một màu highlight.</PanelNote>
        ) : (
          <>
            <ToggleGroup
              size="sm"
              spacing={1}
              className="flex-wrap"
              aria-label="Lọc theo màu"
              value={[color]}
              onValueChange={(v: string[]) => setColor((v[0] as ColorFilter | undefined) ?? "all")}
            >
              <ToggleGroupItem value="all" className="rounded-full text-xs">
                Tất cả · {snap.items.length}
              </ToggleGroupItem>
              {HIGHLIGHT_META.map((m) => (
                <ToggleGroupItem
                  key={m.color}
                  value={m.color}
                  className="rounded-full text-xs"
                  aria-label={`${m.meaning} · ${count(m.color)}`}
                >
                  <i className={cn("size-2 rounded-full ring-1 ring-foreground/20", m.swatch)} aria-hidden />
                  {m.meaning} · {count(m.color)}
                </ToggleGroupItem>
              ))}
            </ToggleGroup>
            <div className="mt-3 flex items-center justify-between gap-2">
              <Label htmlFor="notes-with-note" className="text-sm font-normal text-muted-foreground">
                Chỉ hiện mục có ghi chú
              </Label>
              <Switch id="notes-with-note" checked={withNote} onCheckedChange={setWithNote} />
            </div>
            {list.length === 0 ? (
              <PanelNote className="mt-3">Không có mục nào khớp bộ lọc.</PanelNote>
            ) : (
              <div className="mt-3">
                <VirtualList items={list} keyOf={(h) => h.id} label="Highlight và ghi chú" estimate={150} gap={8}>
                  {(h) => <NoteItem h={h} onGo={() => go(h)} onEdit={() => onEditNote(h.id)} onDelete={() => remove(h)} />}
                </VirtualList>
              </div>
            )}
          </>
        )}
      </PanelBody>
    </>
  );
}

function NoteItem({ h, onGo, onEdit, onDelete }: { h: Highlight; onGo(): void; onEdit(): void; onDelete(): void }) {
  const note = h.note?.trim();
  return (
    <div className="flex flex-col gap-2 rounded-lg bg-background p-3 shadow-sm">
      <span className="flex flex-wrap items-center gap-2 text-xs font-semibold text-muted-foreground">
        <span className="inline-flex items-center gap-1.5">
          <i className={cn("size-2 rounded-full ring-1 ring-foreground/20", SWATCH[h.color])} aria-hidden />
          {meaningOf(h.color)}
        </span>
        {h.needs_review && (
          <Badge variant="secondary" title="Bản dịch đã đổi và không còn tìm thấy chữ này; highlight đã chuyển thành cả đoạn.">
            Đã mở rộng thành cả đoạn
          </Badge>
        )}
      </span>
      <button type="button" className="text-left font-serif text-base leading-normal" onClick={onGo} title="Tới đoạn này">
        <span className={cn("line-clamp-3 box-decoration-clone px-0.5", SWATCH[h.color])}>{h.text || "(không có chữ)"}</span>
      </button>
      {note && (
        <div className="text-sm text-muted-foreground">
          <SafeMarkdown text={note} />
        </div>
      )}
      <div className="flex flex-wrap items-center justify-between gap-x-2 text-xs text-muted-foreground">
        <span className="whitespace-nowrap">
          Trang {h.page} · {h.side === "src" ? "bản gốc" : "bản dịch"}
        </span>
        <span className="flex items-center gap-0.5">
          <Button variant="ghost" size="sm" onClick={onGo}>
            Tới đoạn
          </Button>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={onEdit}
            aria-label={`Sửa ghi chú trang ${h.page}`}
            title={note ? "Sửa ghi chú" : "Thêm ghi chú"}
          >
            <Pencil />
          </Button>
          <Button variant="ghost" size="icon-sm" onClick={onDelete} aria-label={`Xóa highlight trang ${h.page}`} title="Xóa highlight">
            <Trash2 />
          </Button>
        </span>
      </div>
    </div>
  );
}

type ExportState = { kind: "idle" } | { kind: "busy" } | { kind: "done"; report: ExportReport } | { kind: "error"; message: string };

const exportSchema = z.object({ side: z.enum(["src", "dst"]) });

/**
 * "Xuất PDF" (export PDF): pick a side (original or translation), then a save location via the macOS dialog; the core writes a
 * PDF with highlights and notes as annotations. Shows the annotation count, skipped highlights with reasons, and a button to
 * open the file in Preview.
 */
export function ExportNotes({
  onExport,
  onOpenExported,
  onClose,
}: {
  onExport(side: "src" | "dst"): Promise<ExportReport | null>;
  onOpenExported?(path: string): Promise<void>;
  onClose(): void;
}) {
  const { translation } = useAppState();
  const [st, setSt] = useState<ExportState>({ kind: "idle" });
  const { control, handleSubmit } = useForm({ resolver: zodResolver(exportSchema), defaultValues: { side: "src" as const } });
  const hasMono = !!translation;
  const run = handleSubmit(async ({ side }) => {
    setSt({ kind: "busy" });
    try {
      const report = await onExport(side);
      setSt(report ? { kind: "done", report } : { kind: "idle" });
    } catch (error) {
      setSt({ kind: "error", message: error instanceof Error ? error.message : String(error) });
    }
  });
  return (
    <form className="mb-3 flex flex-col gap-2 rounded-lg bg-background p-3 shadow-sm" role="group" aria-label="Xuất ghi chú" onSubmit={run}>
      <Controller
        name="side"
        control={control}
        render={({ field }) => (
          <Field>
            <RadioGroup className="flex w-auto gap-4" aria-label="Xuất lên bản nào" value={field.value} onValueChange={field.onChange}>
              <div className="flex items-center gap-1.5">
                <RadioGroupItem id="export-side-src" value="src" />
                <Label htmlFor="export-side-src">Bản gốc</Label>
              </div>
              <div className="flex items-center gap-1.5" title={hasMono ? undefined : "Bản dịch này không có PDF chỉ tiếng Việt"}>
                <RadioGroupItem id="export-side-dst" value="dst" disabled={!hasMono} />
                <Label htmlFor="export-side-dst">Bản dịch</Label>
              </div>
            </RadioGroup>
            <FieldDescription>Highlight làm ở bên kia được xuất thành highlight cả đoạn tương ứng.</FieldDescription>
          </Field>
        )}
      />
      <div className="flex gap-2">
        <Button type="submit" size="sm" disabled={st.kind === "busy"}>
          {st.kind === "busy" ? "Đang xuất…" : "Chọn nơi lưu…"}
        </Button>
        <Button type="button" variant="outline" size="sm" onClick={onClose}>
          Đóng
        </Button>
      </div>
      {st.kind === "error" && (
        <Alert variant="destructive" role="alert">
          <AlertDescription>{st.message}</AlertDescription>
        </Alert>
      )}
      {st.kind === "done" && (
        <Alert role="status">
          <AlertDescription className="flex flex-col gap-1">
            <p>
              Đã xuất {st.report.annotations} chú thích
              {st.report.skipped.length > 0 ? `, bỏ qua ${st.report.skipped.length}` : ""}.
            </p>
            {st.report.skipped.length > 0 && (
              <ul className="list-disc pl-4 text-xs">
                {st.report.skipped.slice(0, 10).map((s) => (
                  <li key={s.id}>{s.reason}</li>
                ))}
              </ul>
            )}
            {onOpenExported && (
              <div>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() =>
                    void onOpenExported(st.report.out_path).catch((error) =>
                      setSt({ kind: "error", message: error instanceof Error ? error.message : String(error) }),
                    )
                  }
                >
                  <ExternalLink />
                  Mở trong Preview
                </Button>
              </div>
            )}
          </AlertDescription>
        </Alert>
      )}
    </form>
  );
}
