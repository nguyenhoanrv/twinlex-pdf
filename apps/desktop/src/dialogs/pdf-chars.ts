// Character count of each page of a PDF that is not open (the Library's batch Translate dialog): read the file, open it with pdf.js, then count with the same counter as the open
// document (`countPage`). Files that are too large are not read, like the Library's covers.
import { readFile, stat } from "@tauri-apps/plugin-fs";
import { GlobalWorkerOptions, getDocument } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { MAX_COVER_BYTES } from "../library/doc-cover";
import { PDFJS_ASSETS } from "../pdf/pdfjs-assets";
import { type Detection, detectPages, NO_COUNTS, type ScriptCounts } from "../translate/source-lang";
import { COUNT_CONCURRENCY, countPageText } from "./use-book-plan";

export interface PdfChars {
  numPages: number;
  /** Character count of page `i + 1`. */
  chars: number[];
  /** Source language guessed from the text just read (same rules as the core); `lang` is null when there is not enough text (scans: the core detects it during OCR). */
  detected: Detection;
}

export type CountPdf = (pdf: string) => Promise<PdfChars>;

export const countPdfChars: CountPdf = async (pdf) => {
  const info = await stat(pdf);
  if (info.size > MAX_COVER_BYTES) throw new Error(`File lớn hơn ${Math.round(MAX_COVER_BYTES / 1024 / 1024)} MB, không đọc để ước tính.`);
  if (!GlobalWorkerOptions.workerSrc) GlobalWorkerOptions.workerSrc = workerUrl;
  const task = getDocument({ data: await readFile(pdf), ...PDFJS_ASSETS });
  try {
    const doc = await task.promise;
    const chars = new Array<number>(doc.numPages).fill(0);
    const scripts = new Array<ScriptCounts>(doc.numPages).fill(NO_COUNTS);
    let next = 1;
    const worker = async () => {
      while (next <= doc.numPages) {
        const page = next++;
        // page with no readable text: counted as an image page
        const counted = await countPageText(doc, page).catch(() => null);
        chars[page - 1] = counted?.chars ?? 0;
        scripts[page - 1] = counted?.script ?? NO_COUNTS;
      }
    };
    await Promise.all(Array.from({ length: Math.min(COUNT_CONCURRENCY, doc.numPages) }, worker));
    return { numPages: doc.numPages, chars, detected: detectPages(chars.map((n, i) => ({ chars: n, script: scripts[i]! }))) };
  } finally {
    await task.destroy();
  }
};
