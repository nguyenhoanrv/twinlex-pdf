// Citations of a whole-book answer: `[n]` drawn as `[tr.51]` buttons (through SafeMarkdown's opt-in plugin), which jump to the cited
// paragraph on both panes, or to the page when there is no paragraph to show; and, under the answer, the cited pages that are not
// translated yet with "Dịch chương này", which opens the existing Translate dialog (cost estimate included) on that page.
import { createContext, useContext } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { Reader } from "../../pdf/reader";
import type { ChatCitation } from "../../translate/sidecar";

export interface CitationActions {
  reader: Reader | null;
  /** Opens the Translate dialog on the chapter of `page` (the shell's `openTranslate(page)`). */
  translatePage(page: number): void;
}

export const CitationActionsContext = createContext<CitationActions>({ reader: null, translatePage: () => undefined });

/** The paragraph a citation points to now: its own paragraph if the map still has it; otherwise, once the page has been translated since
 *  the answer, the paragraph its excerpt box overlaps most (as the core joins them). */
export function paragraphOf(reader: Reader | null, c: ChatCitation): string | null {
  const map = reader?.overlay.getMap();
  if (!map) return null;
  if (c.paragraph_id && map.byId(c.paragraph_id)) return c.paragraph_id;
  return c.box ? (map.overlapping(c.page, c.box)?.id ?? null) : null;
}

/** Whether the cited page is translated now (when the answer was given, or since). */
export const translatedNow = (reader: Reader | null, c: ChatCitation): boolean =>
  c.translated || (reader?.overlay.getMap()?.onPage(c.page).length ?? 0) > 0;

/** Jump to a citation: highlight its paragraph on both panes; when that is not possible (no paragraph, single pane), go to the page. */
export function jumpTo(reader: Reader | null, c: ChatCitation): void {
  if (!reader) return;
  const id = paragraphOf(reader, c);
  if (id && reader.overlay.revealParagraph(id)) return;
  reader.goToPage(c.page);
  reader.overlay.flashPage(c.page);
}

export function CitationButton({ citation }: { citation: ChatCitation }) {
  const { reader } = useContext(CitationActionsContext);
  const translated = translatedNow(reader, citation);
  return (
    <button
      type="button"
      className="mx-0.5 inline-flex items-baseline gap-1 rounded px-0.5 font-sans text-sm text-primary not-italic hover:underline"
      onClick={() => jumpTo(reader, citation)}
      title={translated ? `Nhảy tới đoạn ở trang ${citation.page}` : `Trang ${citation.page} chưa dịch: nhảy tới trang ở bản gốc`}
    >
      [tr.{citation.page}]{!translated && <span className="text-xs text-muted-foreground">chưa dịch</span>}
    </button>
  );
}

/** Cited pages that are not translated yet, each with "Dịch chương này". */
export function UntranslatedCitations({ citations }: { citations: readonly ChatCitation[] }) {
  const { reader, translatePage } = useContext(CitationActionsContext);
  const pages = [...new Set(citations.filter((c) => !translatedNow(reader, c)).map((c) => c.page))];
  if (!pages.length) return null;
  return (
    <div className="flex flex-col gap-1" role="group" aria-label="Trang được trích chưa dịch">
      {pages.map((page) => (
        <div key={page} className="flex items-center gap-2 text-xs">
          <Badge variant="outline">tr. {page} · chưa dịch</Badge>
          <Button variant="outline" size="xs" onClick={() => translatePage(page)}>
            Dịch chương này
          </Button>
        </div>
      ))}
    </div>
  );
}
