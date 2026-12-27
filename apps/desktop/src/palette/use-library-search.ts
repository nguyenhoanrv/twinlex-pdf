import { useEffect, useState } from "react";
import { type SearchHit, searchLibrary } from "../translate/library-api";

/** Shorter queries match too much to be useful. */
export const MIN_QUERY = 3;
const WAIT_MS = 150;
const LIMIT = 6;

/** Paragraphs of the library containing `query`, for the latest query only. */
export function useLibrarySearch(query: string, search = searchLibrary): SearchHit[] {
  const [found, setFound] = useState<{ query: string; hits: SearchHit[] }>({ query: "", hits: [] });
  const asked = query.trim();
  useEffect(() => {
    if (asked.length < MIN_QUERY) return;
    let latest = true;
    const timer = setTimeout(() => {
      search(asked, LIMIT)
        .then((hits) => latest && setFound({ query: asked, hits }))
        .catch((error) => console.warn("Không tìm được trong thư viện:", error));
    }, WAIT_MS);
    return () => {
      latest = false;
      clearTimeout(timer);
    };
  }, [asked, search]);
  return asked.length >= MIN_QUERY && found.query === asked ? found.hits : [];
}
