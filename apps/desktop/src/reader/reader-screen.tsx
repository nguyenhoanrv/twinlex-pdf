import { useEffect, useMemo, useRef, useState } from "react";
import type { RejectedClick } from "../pdf/overlay";
import type { LogSnapshot } from "../shell/log-dialog";
import type { Reader } from "../pdf/reader";
import type { Controller } from "../state/controller";
import { editsLocked } from "../state/store";
import { PageBar } from "../shell/page-bar";
import type { NarrowPane } from "../shell/title-bar";
import { openExported } from "../translate/client";
import { EDITS_LOCKED as LOCKED } from "../dialogs/edit-dialogs";
import { pointAnchor } from "./floating/anchor";
import { FocusExit } from "./focus-exit";
import { ExplainCard } from "./floating/explain-card";
import { NoteCard } from "./floating/note-card";
import { SelectionBar } from "./floating/selection-bar";
import type { useReading } from "./use-reading";
import { Panes } from "./panes";
import type { Solo } from "./split-view";
import type { ChatThread } from "./sidebar/chat-runtime";
import { Sidebar } from "./sidebar/sidebar";
import { discardOverride, RejectedCard } from "./rejected-card";

/** Below this window width the rejected-paragraph card becomes a bottom drawer (the 560 px breakpoint listed in shell/app-shell.tsx). */
const COMPACT_QUERY = "(max-width: 559.98px)";

interface Props {
  controller: Controller;
  reader: Reader | null;
  onReader(reader: Reader | null): void;
  reading: ReturnType<typeof useReading>;
  /** Chat thread of the open translation (null while none is mounted). */
  chat: ChatThread | null;
  /** Focus mode: hide the sidebar, show the exit button. */
  focus: boolean;
  onExitFocus(): void;
  narrow: boolean;
  pane: NarrowPane;
  onPane(pane: NarrowPane): void;
  /** Show one side alone in a wide window (null: two panes). */
  solo: Solo;
  onSolo(solo: Solo): void;
  /** Opens the Translate dialog (translation pane with no translation yet). */
  onTranslate(): void;
  /** Opens the Translate dialog on the chapter of `page`. */
  onTranslatePage(page: number): void;
  onOpenSettings(): void;
  onShowLog(snapshot: LogSnapshot | null): void;
  /** Opens the dialog listing the changes made by the review pass (Translation tab). */
  onOpenReview(): void;
}

/** Reader screen below the title bar: sidebar, two panes, floating page bar, and the floating bars on selection or paragraph click. */
export function ReaderScreen({ controller, reader, onReader, reading, chat, focus, onExitFocus, narrow, pane, onPane, solo, onSolo, onTranslate, onTranslatePage, onOpenSettings, onShowLog, onOpenReview }: Props) {
  const { state } = controller;
  const latest = useRef(state);
  latest.current = state;
  // The "Bị từ chối" (rejected) label on the page: opens the reason card (a drawer at ≤560px).
  const [rejectedAt, setRejectedAt] = useState<(RejectedClick & { compact: boolean }) | null>(null);
  useEffect(() => {
    if (!reader) return;
    return reader.overlay.onRejectedClick((click) => setRejectedAt({ ...click, compact: typeof window.matchMedia === "function" && window.matchMedia(COMPACT_QUERY).matches }));
  }, [reader]);
  const rejectedReason = rejectedAt ? (reading.rejected.get(rejectedAt.id) ?? null) : null;
  // the paragraph is no longer rejected (edit dropped, rebuild finished) or the document changed: close the card
  useEffect(() => {
    if (rejectedAt && rejectedReason === null) setRejectedAt(null);
  }, [rejectedAt, rejectedReason]);
  const [area, setArea] = useState<HTMLDivElement | null>(null);
  const locked = editsLocked(state);
  const editTarget = reading.editTarget;
  const overridesBroken = reading.overrides.status === "broken" ? (reading.overrides.error ?? "Không đọc được overrides.json.") : null;
  const canSync = state.view === "split" && !!state.translation?.mono && !narrow;
  const { composing, explain } = reading;
  const sidebarEdited = useMemo(() => [...reading.pending.edited, ...reading.pending.restored], [reading.pending]);
  const composedHighlight = reading.composingHighlight;
  const highlightActions = composedHighlight ? reading.highlightActions(composedHighlight) : null;

  return (
    <>
      <div className="relative flex min-h-0 flex-1">
        <Sidebar
          reader={reader}
          notes={controller.notes}
          chat={chat}
          glossary={controller.userGlossary}
          rejected={reading.rejected}
          edited={sidebarEdited}
          pagesSide={(narrow ? pane : solo) === "dst" ? "right" : "left"}
          hidden={focus}
          onExport={controller.exportNotes}
          onOpenExported={openExported}
          onTranslate={onTranslate}
          onTranslatePage={onTranslatePage}
          onRetry={controller.retryJob}
          onEditNote={(id) => reading.openHighlight(id)}
          onOpenReview={onOpenReview}
        />
        {/* overflow-clip: the page bar hides itself by sliding below the bottom of this area; without clipping it makes the whole window taller */}
        <div ref={setArea} className="relative min-w-0 flex-1 overflow-clip bg-desk" data-reader-area>
          <Panes
            onReader={onReader}
            narrow={narrow}
            pane={pane}
            onPane={onPane}
            solo={solo}
            onSolo={onSolo}
            focus={focus}
            onReportPage={controller.reportPage}
            onTranslate={onTranslate}
            onRetry={controller.retryJob}
            onOpenSettings={onOpenSettings}
            onShowLog={(job) => onShowLog(job.error ? { tail: job.error.tail, logPath: job.error.logPath } : null)}
          />
          <PageBar reader={reader} area={area} canSync={canSync} />
          {focus && <FocusExit area={area} onExit={onExitFocus} />}
        </div>
      </div>
      {reading.selection && reading.outDir && (
        <SelectionBar
          anchor={reading.selection.anchor}
          selection={{
            highlightBlocked: reading.highlightBlocked,
            lastColor: reading.lastColor,
            onHighlight: reading.toolbar.highlight,
            onNote: reading.toolbar.note,
            onExplain: reading.toolbar.explain,
            onAsk: reading.toolbar.ask,
          }}
          edit={reading.selectionEditable ? { blocked: locked ? LOCKED : (overridesBroken ?? reading.selectionEditBlocked), onEdit: reading.toolbar.edit } : undefined}
        />
      )}
      {!reading.selection && editTarget && (
        <SelectionBar anchor={pointAnchor(editTarget.x, editTarget.y)} edit={{ blocked: locked ? LOCKED : overridesBroken, onEdit: () => reading.openEditor(editTarget.id) }} />
      )}
      {composing?.kind === "selection" && (
        <NoteCard key="new" anchor={composing.anchor} quote={composing.selection.text} color={composing.color} onSave={reading.saveComposed} onClose={reading.closeComposer} />
      )}
      {composing?.kind === "highlight" && composedHighlight && highlightActions && (
        <NoteCard
          key={composedHighlight.id}
          anchor={composing.anchor}
          quote={composedHighlight.text}
          color={composedHighlight.color}
          initial={composedHighlight.note ?? ""}
          onColor={highlightActions.color}
          onSave={reading.saveComposed}
          onClose={reading.closeComposer}
          tools={{
            onCopy: highlightActions.copy,
            onExplain: highlightActions.explain,
            onAsk: highlightActions.ask,
            edit: highlightActions.edit ? { blocked: locked ? LOCKED : overridesBroken, onEdit: highlightActions.edit } : undefined,
            onOpenNotes: highlightActions.openNotes,
            onRemove: highlightActions.remove,
          }}
        />
      )}
      {rejectedAt && rejectedReason !== null && (
        <RejectedCard
          key={rejectedAt.id}
          target={rejectedAt}
          reason={rejectedReason}
          attempt={reading.overrides.items.find((o) => o.id === rejectedAt.id)?.translation ?? null}
          locked={locked ? LOCKED : overridesBroken}
          compact={rejectedAt.compact}
          onClose={() => setRejectedAt(null)}
          onFix={() => {
            setRejectedAt(null);
            reading.openEditor(rejectedAt.id);
          }}
          onDiscard={() => {
            setRejectedAt(null);
            if (controller.overrides) discardOverride(controller.overrides, rejectedAt.id, () => editsLocked(latest.current), state.translation?.result.out_dir ?? null);
          }}
        />
      )}
      {explain && reading.outDir && (
        <ExplainCard
          key={explain.key}
          target={explain.target}
          outDir={reading.outDir}
          model={state.settings.model}
          assistDown={reading.assistDown}
          onClose={reading.closeExplain}
          onSaveNote={(text) => reading.saveExplain(explain, text)}
          onFollowUp={(text) => reading.followUp(explain, text)}
        />
      )}
    </>
  );
}
