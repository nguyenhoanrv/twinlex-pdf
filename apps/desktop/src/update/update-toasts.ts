import { toast } from "sonner";
import type { UpdateActions, UpdateNews } from "./use-app-update";

/** One toast for the whole update flow: a newer message replaces the older one. */
const ID = "app-update";

export function showUpdateNews(news: UpdateNews, actions: UpdateActions): void {
  switch (news.kind) {
    case "available":
      toast(`Có bản mới ${news.version}`, { id: ID, duration: 10_000, action: { label: "Xem", onClick: actions.openDialog } });
      return;
    case "ready":
      toast(`Đã tải xong bản ${news.version}`, {
        id: ID,
        description: "Khởi động lại app để dùng bản mới.",
        duration: Number.POSITIVE_INFINITY,
        action: { label: "Khởi động lại", onClick: () => void actions.restart() },
      });
      return;
    case "failed":
      toast.error("Tải bản cập nhật không thành công", {
        id: ID,
        description: news.message,
        duration: Number.POSITIVE_INFINITY,
        action: { label: "Xem", onClick: actions.openDialog },
      });
      return;
    case "updated":
      toast.success(`Đã cập nhật lên ${news.version}`, {
        id: ID,
        duration: 15_000,
        action: { label: "Có gì mới", onClick: actions.openWhatsNew },
      });
      return;
    case "incomplete":
      toast.error(`Chưa cập nhật được lên ${news.version}`, {
        id: ID,
        description: "App vẫn là bản cũ, dữ liệu không đổi.",
        duration: Number.POSITIVE_INFINITY,
        action: { label: "Thử lại", onClick: () => void actions.check({ dialog: true }) },
      });
  }
}
