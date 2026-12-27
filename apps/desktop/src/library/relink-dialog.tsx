import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { baseName } from "../translate/client";

/** Asked when the chosen file has no translation next to it: the document would go back to "not translated". */
export function RelinkDialog({ file, onConfirm, onClose }: { file: string | null; onConfirm(): void; onClose(): void }) {
  return (
    <Dialog open={file !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogFrame>
        <DialogTop title="Không thấy bản dịch cạnh file này" />
        <DialogBody>
          <p>
            Cạnh <b className="break-all">{file && baseName(file)}</b> không có thư mục bản dịch. Thêm như bài chưa dịch? Trang đang đọc và
            ngày thêm vẫn được giữ; bản dịch ở chỗ cũ (nếu còn) không bị xóa.
          </p>
        </DialogBody>
        <DialogBottom>
          <Button variant="outline" onClick={onClose}>
            Hủy
          </Button>
          <Button onClick={onConfirm}>Thêm như bài chưa dịch</Button>
        </DialogBottom>
      </DialogFrame>
    </Dialog>
  );
}
