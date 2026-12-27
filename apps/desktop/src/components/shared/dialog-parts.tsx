// The one layout every dialog uses: a header that stays, a body that scrolls, a footer that stays. The dialog is as tall as its content,
// up to the window. The body must be `flex-auto min-h-0`, never `flex-1`: with `flex-1` WebKitGTK squeezes it to nothing.
import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";

export function DialogFrame({ className, ...props }: ComponentProps<typeof DialogContent>) {
  return (
    <DialogContent
      className={cn("flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-[540px]", className)}
      {...props}
    />
  );
}

/** Title of the dialog, with the cover of the document it is about. */
export function DialogTop({
  title,
  description,
  media,
  className,
}: {
  title: ReactNode;
  description?: ReactNode;
  media?: ReactNode;
  className?: string;
}) {
  return (
    <DialogHeader className={cn("flex-none flex-row items-center gap-4 p-6 pr-12 pb-4", className)}>
      {media && <div className="w-12 flex-none">{media}</div>}
      <div className="grid min-w-0 gap-1">
        <DialogTitle>{title}</DialogTitle>
        {description && <DialogDescription>{description}</DialogDescription>}
      </div>
    </DialogHeader>
  );
}

export function DialogBody({ className, ...props }: ComponentProps<"div">) {
  return (
    <div
      data-slot="dialog-body"
      className={cn("grid min-h-0 flex-auto content-start gap-5 overflow-y-auto px-6 pt-1 pb-6 *:min-w-0", className)}
      {...props}
    />
  );
}

export function DialogBottom({ className, ...props }: ComponentProps<"div">) {
  return (
    <div
      data-slot="dialog-footer"
      className={cn("flex flex-none flex-wrap items-center justify-end gap-2 border-t px-6 py-4", className)}
      {...props}
    />
  );
}
