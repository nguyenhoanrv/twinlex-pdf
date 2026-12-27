// "Lưu bản dịch": a copy of the translated PDF where the user picks. Edits that are not rebuilt yet are not in the file, so say so first.
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { type ReactNode, useState } from "react";
import { DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { revealLabel } from "../palette/commands";
import { toasts } from "../state/toasts";
import { baseName } from "../translate/client";
import { saveTranslationCopy } from "../translate/library-api";

interface Translation {
  mono: string;
  result: { out_dir: string };
}

/** `paper.vi.mono.pdf` is suggested as `paper.vi.pdf`. */
export const suggestedName = (mono: string) => baseName(mono).replace(/\.mono\.pdf$/i, ".pdf");

const reveal = (path: string) => void revealItemInDir(path).catch((error) => console.warn("Không mở được thư mục:", error));

async function pickAndSave({ mono, result }: Translation): Promise<void> {
  try {
    const dest = await saveDialog({ defaultPath: suggestedName(mono), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!dest) return;
    const written = await saveTranslationCopy(result.out_dir, dest);
    toasts.show(`Đã lưu ${baseName(written)}`, { action: { label: revealLabel, onClick: () => reveal(written) } });
  } catch (error) {
    toasts.error("Không lưu được bản dịch", { description: String(error) });
  }
}

export function useSaveCopy(
  translation: Translation | null,
  /** Edits not yet rebuilt into the PDF. */
  pending: number,
  onRebuild: () => void,
): { actions: { save: (() => void) | null; reveal: (() => void) | null }; element: ReactNode } {
  const [asking, setAsking] = useState(false);
  const save = translation && (() => (pending ? setAsking(true) : void pickAndSave(translation)));
  const element = (
    <Dialog open={asking && !!translation} onOpenChange={(next) => !next && setAsking(false)}>
      <DialogFrame>
        <DialogTop
          title={`Còn ${pending} chỗ sửa chưa vào file PDF`}
          description="Bản lưu lấy từ file PDF hiện có. Dựng lại trước thì bản lưu có đủ chỗ sửa."
        />
        <DialogBottom>
          <Button
            variant="outline"
            onClick={() => {
              setAsking(false);
              if (translation) void pickAndSave(translation);
            }}
          >
            Lưu bản hiện có
          </Button>
          <Button
            onClick={() => {
              setAsking(false);
              onRebuild();
            }}
          >
            Xem và dựng lại
          </Button>
        </DialogBottom>
      </DialogFrame>
    </Dialog>
  );
  return { actions: { save, reveal: translation && (() => reveal(translation.mono)) }, element };
}
