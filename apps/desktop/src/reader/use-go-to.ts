// Open a document at a given paragraph (Notebook, search results): the reader has to open the files and load the paragraph map first.
import { useCallback, useEffect, useState } from "react";
import type { Reader } from "../pdf/reader";

export interface GoTarget {
  pdf: string;
  page: number;
  /** Empty when only the page is known. */
  paragraphId: string;
}

const TICK_MS = 200;
/** After this many ticks without the paragraph map, settle for the page. */
const GIVE_UP = 30;

export function useGoTo(reader: Reader | null, docPath: string | null, openPdf: (pdf: string) => void): (target: GoTarget) => void {
  const [target, setTarget] = useState<GoTarget | null>(null);

  useEffect(() => {
    if (!target || !reader || docPath !== target.pdf) return;
    let tries = 0;
    // two ticks in a row with the pages open: opening may still be jumping to the page read last
    let ready = 0;
    const timer = setInterval(() => {
      tries++;
      ready = reader.getSnapshot().pages > 0 ? ready + 1 : 0;
      if (ready < 2) {
        if (tries > GIVE_UP * 2) setTarget(null);
        return;
      }
      const found = !!target.paragraphId && !!reader.right.doc && reader.overlay.revealParagraph(target.paragraphId);
      if (!found && target.paragraphId && tries < GIVE_UP) return;
      if (!found) reader.goToPage(target.page);
      setTarget(null);
    }, TICK_MS);
    return () => clearInterval(timer);
  }, [target, reader, docPath]);

  return useCallback(
    (next: GoTarget) => {
      setTarget(next);
      openPdf(next.pdf);
    },
    [openPdf],
  );
}
