import { readTextFile } from "@tauri-apps/plugin-fs";
import { useEffect, useState } from "react";
import { type GlossaryRow, parseGlossary } from "../pdf/glossary-csv";

/** The glossary the core wrote for a translation; null while it is being read (or with no path), empty when it cannot be read. */
export function useBaseGlossary(path: string | null): GlossaryRow[] | null {
  const [rows, setRows] = useState<{ path: string; rows: GlossaryRow[] } | null>(null);
  useEffect(() => {
    if (!path) return;
    let current = true;
    readTextFile(path)
      .then((text) => current && setRows({ path, rows: parseGlossary(text) }))
      .catch((error) => {
        console.warn("Không đọc được bảng thuật ngữ:", error);
        if (current) setRows({ path, rows: [] });
      });
    return () => {
      current = false;
    };
  }, [path]);
  return path && rows?.path === path ? rows.rows : null;
}
