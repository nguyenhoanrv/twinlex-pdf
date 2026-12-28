// Fills the paragraph card from the reading state: the paragraph's text as it is now, its terms, highlight, hand edit and rejection.
import { useMemo } from "react";
import { EDITS_LOCKED as LOCKED } from "../dialogs/edit-dialogs";
import { termsIn } from "../dialogs/rebuild-plan";
import { previewText } from "../pdf/edit-preview";
import { cleanText } from "../pdf/text-locate";
import { ExplainBody } from "./floating/explain-card";
import { ParagraphCard } from "./floating/paragraph-card";
import { useBaseGlossary } from "./use-base-glossary";
import type { ParagraphOpen, useReading } from "./use-reading";

interface Props {
  open: ParagraphOpen;
  reading: ReturnType<typeof useReading>;
  /** The glossary CSV the core wrote for this translation. */
  glossaryPath: string | null;
  model: string;
  /** The core is running on this document: edits cannot change. */
  locked: boolean;
  onDiscard(id: string): void;
}

export function ParagraphCardHost({ open, reading, glossaryPath, model, locked, onDiscard }: Props) {
  const base = useBaseGlossary(glossaryPath);
  const { paragraph, anchor } = open.selection;
  const { id } = paragraph;
  const terms = useMemo(() => termsIn(paragraph.src_text, base ?? [], reading.terms), [paragraph, base, reading.terms]);
  const overridesBroken = reading.overrides.status === "broken" ? (reading.overrides.error ?? "Không đọc được overrides.json.") : null;
  const blocked = locked ? LOCKED : overridesBroken;
  const waiting = reading.previews.get(id);
  const override = reading.overrides.items.find((o) => o.id === id);
  const reason = reading.rejected.get(id);
  const mark = reading.marks.get(id);
  const explain = open.mode === "explain" ? open.explain : null;

  return (
    <ParagraphCard
      key={open.key}
      anchor={anchor}
      page={paragraph.page}
      mode={open.mode}
      translation={waiting !== undefined ? previewText(waiting, paragraph) : cleanText(paragraph.dst_text)}
      original={cleanText(paragraph.src_text)}
      terms={terms}
      highlight={reading.cardHighlight}
      highlightBlocked={reading.highlightBlocked}
      edited={
        mark === "edited"
          ? "Bạn đã sửa tay đoạn này. Dựng lại để ghi vào file PDF."
          : override && reason === undefined
            ? "Bạn đã sửa tay đoạn này."
            : null
      }
      rejected={
        reason === undefined
          ? null
          : {
              reason,
              attempt: override?.translation ?? null,
              blocked,
              onFix: () => reading.openEditor(id),
              onDiscard: () => onDiscard(id),
            }
      }
      edit={reading.canEdit ? { blocked, onEdit: () => reading.openEditor(id) } : undefined}
      actions={reading.cardActions}
      onKey={reading.cardKey}
      onClose={reading.closeCard}
      explanation={
        explain &&
        reading.outDir && (
          <ExplainBody
            key={explain.key}
            target={explain.target}
            outDir={reading.outDir}
            model={model}
            assistDown={reading.assistDown}
            onSaveNote={(text) => reading.saveExplain(explain, text)}
            onFollowUp={(text) => reading.followUpFromCard(explain, text)}
          />
        )
      }
    />
  );
}
