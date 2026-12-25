import { ArrowLeft, ChartColumn, Languages, Maximize2, PanelLeft, Plus, SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { keyHint } from "@/lib/platform";
import { docJob, useAppState } from "../state/store";
import { baseName } from "../translate/client";
import { UpdateButton } from "../update/update-button";

/** The pane being viewed when the window only fits one pane. */
export type NarrowPane = "src" | "dst";

/** Two-line document name: the Vietnamese title (or original title, or file name) and a subline with the original title or file name. */
export function docTitle(
  path: string,
  title: string | null | undefined,
  titleVi: string | null | undefined,
): { main: string; sub: string | null } {
  const file = baseName(path);
  const main = titleVi?.trim() || title?.trim() || file;
  const sub = titleVi?.trim() && title?.trim() ? title.trim() : main === file ? null : file;
  return { main, sub };
}

/** Translate button label by translation state: none, partial, or the whole book. */

interface ReaderProps {
  onLibrary(): void;
  onToggleSidebar(): void;
  onToggleFocus(): void;
  onTranslate(): void;
  onSettings(): void;
  /** Single pane (windows ≤760px): Gốc/Dịch buttons choose the visible pane. */
  narrow: boolean;
  pane: NarrowPane;
  onPane(pane: NarrowPane): void;
  status: ReactNode;
}

const BAR = "pt-ui flex h-16 shrink-0 items-center gap-2 bg-background px-3 shadow-[0_1px_0_var(--border)]";

function SettingsButton({ onSettings }: { onSettings(): void }) {
  return (
    <Button variant="ghost" size="icon" onClick={onSettings} aria-label="Cài đặt" title={`Cài đặt (${keyHint(["⌘", ","])})`}>
      <SlidersHorizontal />
    </Button>
  );
}

/** Title bar of Library and Stats: brand, Open PDF (icon-only in windows ≤560px), Stats, Settings; buttons without a handler are hidden. */
export function LibraryTitleBar({ onOpen, onStats, onSettings }: { onOpen?(): void; onStats?(): void; onSettings(): void }) {
  return (
    <header className={BAR}>
      <div className="flex min-w-0 flex-1 items-center gap-2 font-medium">
        <span
          className="flex size-7 items-center justify-center rounded-md bg-primary font-mono text-xs text-primary-foreground"
          aria-hidden
        >
          VI
        </span>
        Twinlex PDF
      </div>
      {onOpen && (
        <Button onClick={onOpen} title={`Mở PDF (${keyHint(["⌘", "O"])})`} aria-label="Mở PDF">
          <Plus />
          <span className="max-[560px]:hidden">Mở PDF</span>
        </Button>
      )}
      {onStats && (
        <Button variant="ghost" size="icon" onClick={onStats} aria-label="Thống kê" title="Thống kê: chi phí theo tháng, so sánh model">
          <ChartColumn />
        </Button>
      )}
      <UpdateButton />
      <SettingsButton onSettings={onSettings} />
    </header>
  );
}

/**
 * Reader title bar. Left: back to Library, sidebar, document name (subline hidden at ≤1180px, the whole name hidden at ≤900px).
 * Center: Gốc / Dịch in single pane. Right: status, Focus (hidden at
 * ≤560px), Translate (icon-only at ≤760px), Settings.
 */
export function ReaderTitleBar(props: ReaderProps) {
  const state = useAppState();
  const { doc, translation, sidebar, core } = state;
  if (!doc) return null;
  const recent = state.recents.find((r) => r.pdf === doc.path);
  const { main, sub } = docTitle(doc.path, translation?.result.title ?? recent?.title, translation?.result.title_vi ?? recent?.title_vi);
  const running = docJob(state) !== null;
  const translateBlocked = running ? "Đang dịch hoặc dựng lại tài liệu này" : core.status !== "ok" ? "Chưa tìm thấy lõi dịch" : null;
  const showPanes = props.narrow && !!translation;

  return (
    <header className={BAR}>
      <div className="flex min-w-0 flex-1 items-center gap-1">
        <Button variant="ghost" size="icon" onClick={props.onLibrary} aria-label="Về Thư viện" title="Về Thư viện">
          <ArrowLeft />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={props.onToggleSidebar}
          aria-pressed={sidebar.open}
          aria-label="Thanh bên"
          title={`Thanh bên (${keyHint(["⌘", "\\"])})`}
        >
          <PanelLeft />
        </Button>
        <div className="ml-1 flex min-w-0 flex-col leading-tight max-[900px]:hidden" title={doc.path}>
          <strong className="truncate text-sm font-medium">{main}</strong>
          {sub && <span className="truncate text-[13px] text-muted-foreground max-[1180px]:hidden">{sub}</span>}
        </div>
      </div>

      {showPanes && (
        <ToggleGroup
          value={[props.pane]}
          onValueChange={(v: string[]) => v[0] && props.onPane(v[0] as NarrowPane)}
          variant="outline"
          spacing={0}
          aria-label="Khung đang xem"
        >
          <ToggleGroupItem value="src">Gốc</ToggleGroupItem>
          <ToggleGroupItem value="dst">Dịch</ToggleGroupItem>
        </ToggleGroup>
      )}

      <div className="flex flex-1 items-center justify-end gap-1">
        {props.status}
        <Button
          variant="ghost"
          size="icon"
          onClick={props.onToggleFocus}
          aria-label="Chế độ tập trung"
          title="Chế độ tập trung (F)"
          className="max-[560px]:hidden"
        >
          <Maximize2 />
        </Button>
        <Button
          variant="outline"
          onClick={props.onTranslate}
          disabled={translateBlocked !== null}
          title={translateBlocked ?? undefined}
          aria-label="Dịch"
        >
          <Languages />
          <span className="max-[760px]:hidden">Dịch</span>
        </Button>
        <UpdateButton />
        <SettingsButton onSettings={props.onSettings} />
      </div>
    </header>
  );
}
