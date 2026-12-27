import { Fragment } from "react";
import { DialogBody, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Dialog } from "@/components/ui/dialog";
import { Kbd, KbdGroup } from "@/components/ui/kbd";
import { platformKeys } from "@/lib/platform";

type Combo = readonly string[];
type Row = readonly [label: string, ...combos: Combo[]];

/** Cheat sheet: only the keys the app actually handles (`shortcuts.ts`). */
const GROUPS: readonly (readonly [title: string, rows: readonly Row[]])[] = [
  [
    "Chung",
    [
      ["Mở PDF", ["⌘", "O"]],
      ["Tìm nhanh", ["⌘", "K"]],
      ["Cài đặt", ["⌘", ","]],
      ["Bảng phím tắt", ["⌘", "/"], ["?"]],
    ],
  ],
  [
    "Khi đọc",
    [
      ["Trang sau", ["→"], ["Space"], ["PageDown"]],
      ["Trang trước", ["←"], ["⇧", "Space"], ["PageUp"]],
      ["Lưu bản dịch", ["⌘", "S"]],
      ["Chế độ tập trung", ["F"]],
      ["Thoát tập trung, đóng thanh nổi, về hai khung", ["Esc"]],
      ["Chỉ xem bản gốc (bấm lại để về hai khung)", ["⇧", "⌘", "1"]],
      ["Chỉ xem bản dịch (bấm lại để về hai khung)", ["⇧", "⌘", "2"]],
      ["Về hai khung", ["⇧", "⌘", "0"]],
      ["Ẩn hoặc hiện thanh bên", ["⌘", "\\"]],
      ["Tìm trong tài liệu", ["⌘", "F"]],
      ["Kết quả tìm sau, trước", ["⌘", "G"], ["⇧", "⌘", "G"]],
      ["Phóng to, thu nhỏ, vừa khung", ["⌘", "+"], ["⌘", "−"], ["⌘", "0"]],
    ],
  ],
  [
    "Sau khi bôi chọn",
    [
      ["Highlight bằng màu gần nhất", ["H"]],
      ["Thêm ghi chú", ["N"]],
      ["Giải thích", ["E"]],
    ],
  ],
];

export function ShortcutsDialog({ open, onClose }: { open: boolean; onClose(): void }) {
  return (
    <Dialog open={open} onOpenChange={(next) => next || onClose()}>
      <DialogFrame className="sm:max-w-lg">
        <DialogTop title="Phím tắt" description={`Phím không có ${platformKeys(["⌘"])[0]} không chạy khi đang gõ trong ô nhập.`} />
        <DialogBody>
          {GROUPS.map(([title, rows]) => (
            <section key={title} className="flex flex-col gap-2" aria-label={title}>
              <h3 className="text-[13px] font-medium text-muted-foreground">{title}</h3>
              <dl className="flex flex-col gap-1.5">
                {rows.map(([label, ...combos]) => (
                  <div key={label} className="flex items-center justify-between gap-4">
                    <dt>{label}</dt>
                    <dd className="flex flex-wrap items-center justify-end gap-1.5">
                      {combos.map((combo, i) => (
                        <Fragment key={combo.join("+")}>
                          {i > 0 && <span className="text-xs text-muted-foreground">hoặc</span>}
                          <KbdGroup>
                            {platformKeys(combo).map((k) => (
                              <Kbd key={k}>{k}</Kbd>
                            ))}
                          </KbdGroup>
                        </Fragment>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </DialogBody>
      </DialogFrame>
    </Dialog>
  );
}
