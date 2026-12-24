import { CircleAlert, X } from "lucide-react";
import { useMemo } from "react";
import { Button } from "@/components/ui/button";
import { Drawer, DrawerContent, DrawerDescription, DrawerFooter, DrawerHeader, DrawerTitle } from "@/components/ui/drawer";
import { Popover, PopoverContent, PopoverDescription, PopoverHeader, PopoverTitle } from "@/components/ui/popover";
import type { RejectedClick } from "../pdf/overlay";
import type { OverrideEntry, OverridesStore } from "../state/edits";
import { toasts as appToasts, type ToastId, type Toasts } from "../state/toasts";

/**
 * "Bỏ chỗ sửa" (drop edit) for a rejected paragraph: drops the edit and shows a toast with Undo. Undo restores exactly the old entry,
 * unless the core has started rebuilding or translating this document (`locked`: the core read the edits when it started, restoring
 * now would diverge from the PDF being built), in which case it reports that undo is not possible.
 * The toast carries `scope` (the translation folder): changing documents closes it, so Undo no longer touches the old document's store.
 */
export function discardOverride(
  store: Pick<OverridesStore, "get" | "restore" | "reinstate">,
  id: string,
  locked: () => boolean,
  scope: string | null,
  toasts: Toasts = appToasts,
): ToastId | null {
  const entry: OverrideEntry | null = store.get(id);
  if (!entry || !store.restore(id)) return null;
  return toasts.show("Đã bỏ chỗ sửa", {
    scope,
    description: "Đoạn này giữ bản máy dịch.",
    undo: () => !locked() && store.reinstate(entry),
  });
}

interface Props {
  target: RejectedClick;
  /** The core's rejection reason. */
  reason: string;
  /** The user's edited text; null when the edit entry is gone. */
  attempt: string | null;
  /** Reason editing is not possible right now (the core is running on this document); null when editing is allowed. */
  locked: string | null;
  /** Window ≤560px: the card becomes a bottom drawer. */
  compact: boolean;
  onFix(): void;
  onDiscard(): void;
  onClose(): void;
}

const META = "Trang đang hiện bản máy dịch. Sửa lại cho đúng rồi dựng lại, hoặc bỏ chỗ sửa này.";

function Body({ reason, attempt }: Pick<Props, "reason" | "attempt">) {
  return (
    <>
      <p className="text-sm leading-relaxed">{reason}</p>
      {attempt !== null && (
        <div className="rounded-md bg-muted px-3 py-2">
          <p className="text-xs font-medium text-muted-foreground">Bản bạn đã sửa</p>
          <p className="text-sm break-words whitespace-pre-wrap">{attempt}</p>
        </div>
      )}
    </>
  );
}

function Actions({ locked, onFix, onDiscard }: Pick<Props, "locked" | "onFix" | "onDiscard">) {
  return (
    <div className="flex justify-end gap-2">
      <Button variant="ghost" size="sm" onClick={onDiscard} disabled={locked !== null} title={locked ?? undefined}>
        Bỏ chỗ sửa
      </Button>
      <Button size="sm" onClick={onFix} disabled={locked !== null} title={locked ?? undefined}>
        Sửa lại
      </Button>
    </div>
  );
}

/**
 * Card for a rejected paragraph, opened by clicking the "Bị từ chối" label on the page: reason, edited text, "Sửa lại" (edit again)
 * and "Bỏ chỗ sửa" (drop edit).
 */
export function RejectedCard({ target, reason, attempt, locked, compact, onFix, onDiscard, onClose }: Props) {
  const { top, bottom, left, right } = target.anchor;
  const anchor = useMemo(
    () => ({ getBoundingClientRect: () => new DOMRect(left, top, right - left, bottom - top) }),
    [top, bottom, left, right],
  );
  const title = (
    <span className="inline-flex items-center gap-2">
      <CircleAlert className="size-4 text-destructive" />
      Chỗ sửa bị từ chối
    </span>
  );
  if (compact)
    return (
      <Drawer open onOpenChange={(open) => open || onClose()}>
        <DrawerContent className="pt-ui">
          <DrawerHeader>
            <DrawerTitle>{title}</DrawerTitle>
            <DrawerDescription>{META}</DrawerDescription>
          </DrawerHeader>
          <div className="flex flex-col gap-3 px-4">
            <Body reason={reason} attempt={attempt} />
          </div>
          <DrawerFooter>
            <Actions locked={locked} onFix={onFix} onDiscard={onDiscard} />
          </DrawerFooter>
        </DrawerContent>
      </Drawer>
    );
  return (
    <Popover open modal={false} onOpenChange={(open) => open || onClose()}>
      <PopoverContent
        anchor={anchor}
        side="bottom"
        align="start"
        sideOffset={6}
        collisionPadding={{ top: 56, left: 8, right: 8, bottom: 8 }}
        className="pt-ui w-80"
        role="dialog"
        aria-label="Chỗ sửa bị từ chối"
      >
        <PopoverHeader className="flex-row items-start justify-between">
          <PopoverTitle>{title}</PopoverTitle>
          <Button variant="ghost" size="icon-sm" aria-label="Đóng" onClick={onClose}>
            <X />
          </Button>
        </PopoverHeader>
        <Body reason={reason} attempt={attempt} />
        <PopoverDescription className="text-xs">{META}</PopoverDescription>
        <Actions locked={locked} onFix={onFix} onDiscard={onDiscard} />
      </PopoverContent>
    </Popover>
  );
}
