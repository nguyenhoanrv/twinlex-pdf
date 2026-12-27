import { cn } from "cn";
import { ArrowLeft, Download, Languages, Maximize, SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { keyHint } from "@/lib/platform";
import type { Solo } from "../reader/split-view";
import { ViewMode } from "../reader/view-mode";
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
  onToggleFocus(): void;
  onTranslate(): void;
  onSettings(): void;
  /** Single pane (windows ≤760px): Gốc/Dịch buttons choose the visible pane. */
  narrow: boolean;
  pane: NarrowPane;
  onPane(pane: NarrowPane): void;
  solo: Solo;
  onSolo(solo: Solo): void;
  /** Saves a copy of the translation; null while there is none. */
  onSave: (() => void) | null;
  status: ReactNode;
  /** macOS window buttons sit at the left end of this bar. */
  windowButtons?: boolean;
}

const BAR = "pt-ui flex h-13 shrink-0 items-center gap-2 bg-sidebar px-2 text-sidebar-foreground";

function SettingsButton({ onSettings }: { onSettings(): void }) {
  return (
    <Button variant="ghost" size="icon" onClick={onSettings} aria-label="Cài đặt" title={`Cài đặt (${keyHint(["⌘", ","])})`}>
      <SlidersHorizontal />
    </Button>
  );
}

/**
 * Reader title bar. Left: back to Library, sidebar, document name (subline hidden at ≤1180px, the whole name hidden at ≤900px).
 * Center: Gốc / Dịch in single pane. Right: status, Translate (icon-only at
 * ≤760px), Focus (hidden at ≤560px), Settings.
 */
export function ReaderTitleBar(props: ReaderProps) {
  const state = useAppState();
  const { doc, translation, core } = state;
  if (!doc) return null;
  const recent = state.recents.find((r) => r.pdf === doc.path);
  const { main, sub } = docTitle(doc.path, translation?.result.title ?? recent?.title, translation?.result.title_vi ?? recent?.title_vi);
  const running = docJob(state) !== null;
  const translateBlocked = running ? "Đang dịch hoặc dựng lại tài liệu này" : core.status !== "ok" ? "Chưa tìm thấy lõi dịch" : null;
  // a narrow window shows one pane: without a translation there is nothing to switch to
  const showModes = !props.narrow || !!translation;

  return (
    <header data-tauri-drag-region={props.windowButtons || undefined} className={cn(BAR, props.windowButtons && "pl-20")}>
      <div data-tauri-drag-region={props.windowButtons || undefined} className="flex min-w-0 flex-1 items-center gap-1">
        <Button variant="ghost" size="icon" onClick={props.onLibrary} aria-label="Về Thư viện" title="Về Thư viện">
          <ArrowLeft />
        </Button>
        <div className="ml-1 flex min-w-0 flex-col leading-tight max-[900px]:hidden" title={doc.path}>
          <strong className="truncate font-heading text-base font-semibold">{main}</strong>
          {sub && <span className="truncate text-[13px] text-muted-foreground max-[1180px]:hidden">{sub}</span>}
        </div>
      </div>

      <div data-tauri-drag-region={props.windowButtons || undefined} className="flex flex-1 items-center justify-end gap-1">
        {props.status}
        {showModes && <ViewMode narrow={props.narrow} pane={props.pane} onPane={props.onPane} solo={props.solo} onSolo={props.onSolo} />}
        {props.onSave && (
          <Button
            variant="ghost"
            size="icon"
            onClick={props.onSave}
            aria-label="Lưu bản dịch"
            title={`Lưu bản dịch (${keyHint(["⌘", "S"])})`}
            className="max-[560px]:hidden"
          >
            <Download />
          </Button>
        )}
        <Button
          variant="outline"
          onClick={props.onTranslate}
          disabled={translateBlocked !== null}
          title={translateBlocked ?? undefined}
          aria-label="Dịch"
        >
          <Languages className="min-[761px]:hidden" />
          <span className="max-[760px]:hidden">Dịch…</span>
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={props.onToggleFocus}
          aria-label="Chế độ tập trung"
          title="Chế độ tập trung (F)"
          className="max-[560px]:hidden"
        >
          <Maximize />
        </Button>
        <UpdateButton />
        <SettingsButton onSettings={props.onSettings} />
      </div>
    </header>
  );
}
