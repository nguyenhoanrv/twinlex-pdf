import { useEffect, useState } from "react";
import type { AppState } from "../state/store";

/**
 * Reopens the document that was open before an update. It waits for the library list, which holds the page to resume at; a document no longer in
 * the list stays closed, and nothing is reopened when the user has already opened something else.
 */
export function useResumeDoc({ doc, recents }: Pick<AppState, "doc" | "recents">, openPdf: (path: string) => void): (path: string) => void {
  const [path, setPath] = useState<string | null>(null);
  useEffect(() => {
    if (!path) return;
    if (!doc && !recents.some((r) => r.pdf === path)) return;
    setPath(null);
    if (!doc) openPdf(path);
  }, [path, doc, recents, openPdf]);
  return setPath;
}
