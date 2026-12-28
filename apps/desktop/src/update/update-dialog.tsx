import { useState } from "react";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { ExternalLink } from "../dialogs/external-link";
import { SafeMarkdown } from "../reader/safe-markdown";
import { megabytes, percentOf, RELEASES_URL, splitNotes, UNSUPPORTED_TEXT } from "./update-text";
import type { AppUpdate, UpdateState } from "./use-app-update";

function titleOf(state: UpdateState): string {
  switch (state.kind) {
    case "available":
      return `Có bản mới ${state.version}`;
    case "downloading":
      return `Đang tải bản ${state.version}`;
    case "ready":
      return `Bản ${state.version} đã sẵn sàng`;
    case "installing":
      return `Đang cài bản ${state.version}`;
    case "upToDate":
      return "Đã là bản mới nhất";
    case "error":
      return state.step === "check" ? "Không kiểm tra được cập nhật" : "Không cập nhật được";
    case "unsupported":
      return "Không tự cập nhật được";
    default:
      return "Đang kiểm tra cập nhật…";
  }
}

function descriptionOf({ state, currentVersion, busy }: AppUpdate): string {
  switch (state.kind) {
    case "available":
      return [
        currentVersion && `Bạn đang dùng ${currentVersion}.`,
        state.date && `Phát hành ${state.date.slice(0, 10).split("-").reverse().join("/")}.`,
        state.size && `Cần tải ${megabytes(state.size)}.`,
      ]
        .filter(Boolean)
        .join(" ");
    case "downloading":
      return "Bạn cứ đóng hộp thoại và dùng app bình thường. Tải xong app sẽ báo.";
    case "ready":
      if (busy) return "App đang dịch. Dịch xong app sẽ nhắc bạn khởi động lại.";
      return state.needsPassword
        ? "Máy sẽ hỏi mật khẩu quản trị để cài. Cài xong app đóng rồi mở lại đúng tài liệu bạn đang đọc."
        : "App sẽ đóng, cài bản mới rồi mở lại đúng tài liệu bạn đang đọc.";
    case "installing":
      return state.needsPassword
        ? "Hãy nhập mật khẩu quản trị vào hộp máy đang hỏi. Cài xong app tự mở lại."
        : "App sẽ tự mở lại, có thể mất vài phút.";
    case "upToDate":
      return currentVersion ? `Bạn đang dùng bản ${currentVersion}.` : "";
    case "error":
      return state.message;
    case "unsupported":
      return UNSUPPORTED_TEXT[state.reason];
    default:
      return "";
  }
}

/** The short part of the release notes; "Xem đầy đủ" shows the rest. */
function Notes({ text }: { text: string }) {
  const [all, setAll] = useState(false);
  const { short, more } = splitNotes(text);
  return (
    <div className="grid justify-items-start gap-2">
      <div className="max-h-[45vh] w-full overflow-y-auto rounded-lg border p-3 text-sm">
        <SafeMarkdown text={all && more ? `${short}\n\n${more}` : short} />
      </div>
      {more && (
        <Button type="button" variant="link" size="sm" className="h-auto p-0" onClick={() => setAll((v) => !v)}>
          {all ? "Thu gọn" : "Xem đầy đủ"}
        </Button>
      )}
    </div>
  );
}

function Actions({ update }: { update: AppUpdate }) {
  const { state, busy } = update;
  const close = (label: string) => (
    <Button type="button" variant="outline" onClick={update.closeDialog}>
      {label}
    </Button>
  );
  switch (state.kind) {
    case "available":
      return (
        <>
          {close("Để sau")}
          <Button type="button" onClick={() => void update.download()}>
            Tải bản mới
          </Button>
        </>
      );
    case "downloading":
      return close("Đóng, tải tiếp ở nền");
    case "ready":
      return (
        <>
          {close("Để sau")}
          <Button type="button" disabled={busy} onClick={() => void update.restart()}>
            Khởi động lại để cập nhật
          </Button>
        </>
      );
    case "installing":
      return null;
    case "error":
      return (
        <>
          {close("Đóng")}
          <Button type="button" onClick={() => void update.retry()}>
            Thử lại
          </Button>
        </>
      );
    default:
      return close("Đóng");
  }
}

/** Every step of an update. It can be closed at any time (the download goes on) except while installing. */
export function UpdateDialog({ update }: { update: AppUpdate }) {
  const { state } = update;
  const locked = state.kind === "installing";
  const percent = state.kind === "downloading" ? percentOf(state.downloaded, state.total) : null;
  return (
    <Dialog open={update.dialogOpen && state.kind !== "idle"} onOpenChange={(next) => !next && !locked && update.closeDialog()}>
      <DialogFrame showCloseButton={!locked}>
        <DialogTop title={titleOf(state)} description={descriptionOf(update)} />
        <DialogBody>
          {(state.kind === "available" || state.kind === "ready") && state.notes && <Notes text={state.notes} />}
          {state.kind === "downloading" && (
            <Progress value={percent} aria-label="Tiến độ tải bản cập nhật">
              <span className="text-sm tabular-nums text-muted-foreground">
                {state.total ? `${megabytes(state.downloaded)} / ${megabytes(state.total)} · ${percent}%` : megabytes(state.downloaded)}
              </span>
            </Progress>
          )}
          {(state.kind === "installing" || state.kind === "checking") && <Progress value={null} aria-label={titleOf(state)} />}
          {(state.kind === "error" || state.kind === "unsupported") && (
            <div className="grid justify-items-start gap-2">
              <ExternalLink url={RELEASES_URL}>Tải thủ công ở trang Releases</ExternalLink>
              {state.kind === "error" && (
                <details className="w-full text-xs text-muted-foreground">
                  <summary>Chi tiết lỗi</summary>
                  <p className="mt-1 break-all select-text">{state.detail}</p>
                </details>
              )}
            </div>
          )}
        </DialogBody>
        {!locked && (
          <DialogBottom>
            <Actions update={update} />
          </DialogBottom>
        )}
      </DialogFrame>
    </Dialog>
  );
}

/** "Có gì mới": the notes of the version just installed, opened from the toast at the first start. */
export function WhatsNewDialog({ update }: { update: AppUpdate }) {
  const { whatsNew } = update;
  return (
    <Dialog open={!!whatsNew?.open} onOpenChange={(next) => !next && update.closeWhatsNew()}>
      <DialogFrame>
        <DialogTop title={`Có gì mới trong bản ${whatsNew?.version ?? ""}`} />
        <DialogBody>{whatsNew && <Notes text={whatsNew.notes} />}</DialogBody>
        <DialogBottom>
          <Button type="button" onClick={update.closeWhatsNew}>
            Đóng
          </Button>
        </DialogBottom>
      </DialogFrame>
    </Dialog>
  );
}
