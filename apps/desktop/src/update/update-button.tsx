import { CircleAlert, Download, RotateCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useAppUpdateContext } from "./update-context";
import { percentOf } from "./update-text";
import type { UpdateState } from "./use-app-update";

function view(state: UpdateState): { text: string; short?: string; title: string; icon: typeof Download } | null {
  switch (state.kind) {
    case "available":
      return { text: "Có bản mới", title: `Có bản mới ${state.version}. Bấm để xem`, icon: Download };
    case "downloading": {
      const percent = percentOf(state.downloaded, state.total);
      const short = percent === null ? "…" : `${percent}%`;
      return { text: `Đang tải ${short}`, short, title: `Đang tải bản ${state.version}. Bấm để xem`, icon: Download };
    }
    case "ready":
      return { text: "Khởi động lại để cập nhật", title: `Bản ${state.version} đã tải xong. Bấm để khởi động lại`, icon: RotateCw };
    case "error":
      return state.step === "check" ? null : { text: "Cập nhật lỗi", title: "Cập nhật chưa xong. Bấm để xem", icon: CircleAlert };
    default:
      return null;
  }
}

/** Sidebar and reader bar button of a waiting update; renders nothing when there is none. Only the icon (and the percentage) in windows ≤900px. */
export function UpdateButton({ className }: { className?: string }) {
  const update = useAppUpdateContext();
  const shown = update && view(update.state);
  if (!shown) return null;
  const Icon = shown.icon;
  return (
    <Button variant="outline" className={className} onClick={update.openDialog} aria-label={shown.title} title={shown.title}>
      <Icon />
      <span className="tabular-nums max-[1024px]:hidden">{shown.text}</span>
      {shown.short && <span className="hidden tabular-nums max-[1024px]:inline">{shown.short}</span>}
    </Button>
  );
}
