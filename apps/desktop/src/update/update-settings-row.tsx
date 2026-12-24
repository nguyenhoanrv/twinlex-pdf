import { Button } from "@/components/ui/button";
import { useAppUpdateContext } from "./update-context";
import { UNSUPPORTED_MESSAGE } from "./use-app-update";

/** Settings block: current version and the manual "Kiểm tra cập nhật" button, which also says "already latest" and failures. */
export function UpdateSettingsRow() {
  const update = useAppUpdateContext();
  if (!update) return null;
  const { state } = update;
  const checking = state.kind === "checking";
  const result =
    state.kind === "upToDate"
      ? "Đã là bản mới nhất."
      : state.kind === "unsupported"
        ? UNSUPPORTED_MESSAGE
        : state.kind === "error"
          ? state.message
          : state.kind === "available"
            ? `Có bản mới ${state.version}.`
            : null;
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5">
      <div className="grid min-w-0 flex-1 basis-48">
        <b className="font-medium">Phiên bản {update.currentVersion ?? "…"}</b>
        {result && (
          <span role="status" className={state.kind === "error" ? "text-xs text-destructive" : "text-xs text-muted-foreground"}>
            {result}
          </span>
        )}
      </div>
      {state.kind === "available" && (
        <Button type="button" variant="outline" size="sm" onClick={update.openDialog}>
          Xem
        </Button>
      )}
      <Button type="button" variant="outline" size="sm" disabled={checking} onClick={() => void update.check()}>
        {checking ? "Đang kiểm tra…" : "Kiểm tra cập nhật"}
      </Button>
    </div>
  );
}
