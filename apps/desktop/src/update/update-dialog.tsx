import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { SafeMarkdown } from "../reader/safe-markdown";
import type { AppUpdate } from "./use-app-update";

const mb = (bytes: number) => (bytes / (1024 * 1024)).toFixed(0);

/** New version, its notes, and the Update / Later buttons; during the download a progress bar, locked while installing. */
export function UpdateDialog({ update }: { update: AppUpdate }) {
  const { state } = update;
  const working = state.kind === "downloading" || state.kind === "installing";
  const open = update.dialogOpen && (state.kind === "available" || working || state.kind === "error");
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !working && update.closeDialog()}>
      <DialogContent className="sm:max-w-lg" showCloseButton={!working}>
        <DialogHeader>
          <DialogTitle>
            {state.kind === "error" ? "Cập nhật chưa xong" : `Có bản mới ${"version" in state ? state.version : ""}`}
          </DialogTitle>
          <DialogDescription>
            {state.kind === "available" && (update.currentVersion ? `Bạn đang dùng ${update.currentVersion}. ` : "")}
            {state.kind === "available" && state.date ? `Phát hành ${state.date.slice(0, 10)}.` : null}
            {state.kind === "error" && state.message}
          </DialogDescription>
        </DialogHeader>
        {state.kind === "available" && (
          <>
            {state.notes && (
              <div className="max-h-64 overflow-y-auto rounded-lg border p-3 text-sm">
                <SafeMarkdown text={state.notes} />
              </div>
            )}
            {state.warning && (
              <p role="alert" className="text-sm text-destructive">
                {state.warning}
              </p>
            )}
          </>
        )}
        {state.kind === "downloading" && (
          <Progress value={state.total ? Math.round((state.downloaded / state.total) * 100) : null} aria-label="Tiến độ tải bản cập nhật">
            <span className="text-sm text-muted-foreground">
              Đang tải {mb(state.downloaded)}
              {state.total ? ` / ${mb(state.total)}` : ""} MB…
            </span>
          </Progress>
        )}
        {state.kind === "installing" && <p className="text-sm text-muted-foreground">Đang cài đặt, app sẽ tự mở lại…</p>}
        <DialogFooter>
          {state.kind === "error" ? (
            <Button type="button" variant="outline" onClick={update.closeDialog}>
              Đóng
            </Button>
          ) : (
            <>
              <Button type="button" variant="ghost" disabled={working} onClick={update.closeDialog}>
                Để sau
              </Button>
              <Button type="button" disabled={working} onClick={() => void update.install()}>
                Cập nhật
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
