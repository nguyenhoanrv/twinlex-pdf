import { X } from "lucide-react";
import { type ComponentProps, type ReactNode, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Drawer, DrawerContent, DrawerHeader, DrawerTitle } from "@/components/ui/drawer";
import { Popover, PopoverContent } from "@/components/ui/popover";
import { cn } from "@/lib/utils";
import { type AnchorRect, collisionPadding, EDGE, isCompact, placeCard, topLimit, virtualAnchor } from "./anchor";

/** The part of Base UI's details when it wants to close a popover or drawer (enough to decide and to let Esc propagate). */
interface ChangeDetails {
  reason: string;
  event: Event;
  cancel(): void;
  allowPropagation(): void;
}

/**
 * Shared close decider: Esc closes (when `onEscape` is given), every other reason (outside click, focus loss) is ignored so a
 * streaming answer or typed text is not lost. Base UI listens for Esc on the document and blocks the key by default
 * (preventDefault, stopPropagation), so the global Esc listener on window (clear selection, turn off cross-highlighting, leave
 * Focus) would never see it: let the key propagate. Since it is no longer blocked, the same key press can reach Base UI twice
 * (popup, then document): handle it only once.
 */
function useCloseRule(onEscape?: () => void, outside = false) {
  const handled = useRef<Event | null>(null);
  return (_open: boolean, details: ChangeDetails) => {
    if (outside && details.reason === "outside-press") return onEscape?.();
    if (details.reason !== "escape-key") {
      details.cancel();
      return;
    }
    details.allowPropagation();
    details.cancel();
    if (handled.current === details.event) return;
    handled.current = details.event;
    onEscape?.();
  };
}

type PopupProps = Omit<ComponentProps<typeof PopoverContent>, "anchor" | "children" | "positionerClassName">;

interface FloatingProps extends PopupProps {
  anchor: AnchorRect;
  children: ReactNode;
}

/**
 * Floating bar attached to an area of the page, via a Base UI Popover with a virtual anchor (no trigger), without taking focus
 * (taking focus would clear the page selection). It closes only when the parent stops rendering it; Esc still propagates to the
 * global listener. Both Positioner and Popup carry `pt-ui`, so a mouseup on them is not treated by `overlay.ts` as a new selection.
 */
export function Floating({ anchor, children, className, side = "top", align = "center", sideOffset = 8, ...popup }: FloatingProps) {
  const { top, bottom, left, right } = anchor;
  const virtual = useMemo(() => virtualAnchor({ top, bottom, left, right }), [top, bottom, left, right]);
  const [padding] = useState(() => collisionPadding(topLimit()));
  const onOpenChange = useCloseRule();
  return (
    <Popover open modal={false} onOpenChange={onOpenChange}>
      <PopoverContent
        anchor={virtual}
        side={side}
        align={align}
        sideOffset={sideOffset}
        collisionPadding={padding}
        positionerClassName="pt-ui"
        initialFocus={false}
        finalFocus={false}
        className={cn("pt-ui", className)}
        {...popup}
      >
        {children}
      </PopoverContent>
    </Popover>
  );
}

interface CardProps {
  anchor: AnchorRect;
  /** Dialog name for screen readers. */
  label: string;
  title: ReactNode;
  /** Changing this value recomputes the position (for example when an answer has just finished streaming). */
  layoutKey?: unknown;
  onClose(): void;
  children: ReactNode;
  className?: string;
  /** Estimated card height, used to choose the opening side (px). */
  estimatedHeight?: number;
  /** Take focus on open (the Note card's input); the Explain card does not, to avoid scrolling the page. */
  takeFocus?: boolean;
  /** A click outside closes the card too (only for a card that holds nothing the user would lose). */
  closeOnOutside?: boolean;
  onKeyDown?: ComponentProps<"div">["onKeyDown"];
  "data-status"?: string;
}

/**
 * Floating card (Explain, Note): a popover attached to the anchor, with the opening side fixed once at open time; at window width
 * ≤560px it is a drawer sliding up from the bottom. Closes with ✕ or Esc; clicking outside closes it only with `closeOnOutside`. Every layer carries `pt-ui`.
 */
export function FloatingCard({
  anchor,
  label,
  title,
  layoutKey,
  onClose,
  children,
  className,
  estimatedHeight = 320,
  takeFocus = false,
  closeOnOutside = false,
  onKeyDown,
  ...data
}: CardProps) {
  const [compact] = useState(isCompact);
  const [limit] = useState(topLimit);
  const [placement] = useState(() => placeCard(anchor, estimatedHeight, limit));
  const { top, bottom, left, right } = anchor;
  // a new anchor (same shape) when `layoutKey` changes: Floating UI recomputes the position for the card's current size
  const virtual = useMemo(() => virtualAnchor({ top, bottom, left, right }), [top, bottom, left, right, layoutKey]);
  const onOpenChange = useCloseRule(onClose, closeOnOutside);
  const close = (
    <Button variant="ghost" size="icon-sm" onClick={onClose} aria-label="Đóng" title="Đóng (Esc)">
      <X />
    </Button>
  );

  if (compact)
    return (
      <Drawer open modal={false} onOpenChange={onOpenChange}>
        <DrawerContent className="pt-ui" role="dialog" aria-label={label} onKeyDown={onKeyDown} {...data}>
          <DrawerHeader className="flex-row items-center justify-between text-left">
            <DrawerTitle className="flex items-center gap-2 text-sm">{title}</DrawerTitle>
            {close}
          </DrawerHeader>
          <div className={cn("flex min-h-0 flex-col gap-2.5 overflow-y-auto px-4 pt-2 pb-4", className)}>{children}</div>
        </DrawerContent>
      </Drawer>
    );

  return (
    <Popover open modal={false} onOpenChange={onOpenChange}>
      <PopoverContent
        anchor={virtual}
        side={placement.side}
        align="center"
        sideOffset={EDGE}
        collisionPadding={collisionPadding(limit)}
        collisionAvoidance={{ side: "none", align: "shift" }}
        positionerClassName="pt-ui"
        initialFocus={takeFocus}
        finalFocus={false}
        role="dialog"
        aria-label={label}
        onKeyDown={onKeyDown}
        style={{ maxHeight: placement.maxHeight }}
        className={cn("pt-ui w-[min(380px,calc(100vw-16px))] overflow-y-auto", className)}
        {...data}
      >
        <header className="flex items-center justify-between gap-2">
          <h3 className="flex items-center gap-2 text-sm font-medium">{title}</h3>
          {close}
        </header>
        {children}
      </PopoverContent>
    </Popover>
  );
}
