import { Button } from "@/components/ui/button";
import { useAppUpdateContext } from "./update-context";
import { percentOf, UNSUPPORTED_TEXT } from "./update-text";
import type { UpdateState } from "./use-app-update";

function resultOf(state: UpdateState): string | null {
  switch (state.kind) {
    case "upToDate":
      return "Đã là bản mới nhất.";
    case "unsupported":
      return UNSUPPORTED_TEXT[state.reason];
    case "error":
      return `${state.step === "check" ? "Không kiểm tra được cập nhật" : "Không cập nhật được"}. ${state.message}`;
    case "available":
      return `Có bản mới ${state.version}.`;
    case "downloading": {
      const percent = percentOf(state.downloaded, state.total);
      return `Đang tải bản ${state.version}${percent === null ? "…" : `: ${percent}%`}`;
    }
    case "ready":
      return `Bản ${state.version} đã tải xong, chờ khởi động lại.`;
    default:
      return null;
  }
}

/** Settings block: current version, the state of an update, and the manual "Kiểm tra cập nhật" button. */
export function UpdateSettingsRow() {
  const update = useAppUpdateContext();
  if (!update) return null;
  const { state } = update;
  const checking = state.kind === "checking";
  const result = resultOf(state);
  // A found or downloaded update has its own dialog; checking again would add nothing.
  const inProgress = state.kind === "downloading" || state.kind === "ready" || state.kind === "installing";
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
      {(inProgress || state.kind === "available" || state.kind === "error") && (
        <Button type="button" variant="outline" size="sm" onClick={update.openDialog}>
          Xem
        </Button>
      )}
      {!inProgress && (
        <Button type="button" variant="outline" size="sm" disabled={checking} onClick={() => void update.check()}>
          {checking ? "Đang kiểm tra…" : "Kiểm tra cập nhật"}
        </Button>
      )}
    </div>
  );
}
