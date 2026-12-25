import { useCallback, useState } from "react";
import { onboardingNeeded } from "../state/controller";

export interface OnboardingGate {
  /** The settings are not read yet: neither the Welcome screen nor the Library may show, whichever is wrong would flash. */
  deciding: boolean;
  open: boolean;
  /** Reopens the Welcome screen (Hướng dẫn cài đặt in Settings). */
  show(): void;
  /** Closes it (Skip or done); it does not show again automatically during this app session. */
  close(): void;
}

/** The Welcome screen shows once at startup when no model was ever set up (`onboardingNeeded`). */
export function useOnboarding(state: Parameters<typeof onboardingNeeded>[0]): OnboardingGate {
  const [open, setOpen] = useState<boolean | null>(null);
  const need = onboardingNeeded(state);
  // set while rendering, not in an effect: an effect would let one frame of the Library through
  if (open === null && need !== null) setOpen(need);
  const show = useCallback(() => setOpen(true), []);
  const close = useCallback(() => setOpen(false), []);
  return { deciding: open === null && need === null, open: open ?? need ?? false, show, close };
}
