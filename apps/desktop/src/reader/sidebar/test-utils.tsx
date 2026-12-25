import type { ReactNode } from "react";
import { vi } from "vitest";
import type { Reader } from "../../pdf/reader";
import { type Action, type AppState, DispatchContext, initialState, StateContext } from "../../state/store";
import type { TranslateResult } from "../../translate/client";
import { PANEL_BODY } from "./panel";

/** happy-dom lays nothing out: gives the scrolling area of a tab and the rows of a `VirtualList` a height, so that the list shows rows. */
export function giveTabsHeight(): void {
  const height = (name: "clientHeight" | "offsetHeight", attribute: string, px: number) =>
    Object.defineProperty(HTMLElement.prototype, name, {
      configurable: true,
      get(this: HTMLElement) {
        return this.hasAttribute(attribute) ? px : 0;
      },
    });
  height("clientHeight", PANEL_BODY, 700);
  height("offsetHeight", "data-index", 100);
}

export function withState(node: ReactNode, state: Partial<AppState> = {}, dispatch: (a: Action) => void = () => undefined) {
  return (
    <StateContext.Provider value={{ ...initialState, ...state }}>
      <DispatchContext.Provider value={dispatch}>{node}</DispatchContext.Provider>
    </StateContext.Provider>
  );
}

export const fakeReader = () =>
  ({
    goToPage: vi.fn(),
    overlay: { revealHighlight: vi.fn(() => true), revealParagraph: vi.fn(() => true), getMap: () => null, flashPage: vi.fn() },
  }) as unknown as Reader & {
    goToPage: ReturnType<typeof vi.fn>;
    overlay: { revealHighlight: ReturnType<typeof vi.fn>; revealParagraph: ReturnType<typeof vi.fn>; flashPage: ReturnType<typeof vi.fn> };
  };

export const translationOf = (over: Partial<TranslateResult> = {}) => ({
  mono: "/a/b-vi/b.vi.mono.pdf",
  date: "2026-11-24T10:00:00+07:00",
  result: {
    status: "ok" as const,
    finished_at: "2026-11-24T10:00:00+07:00",
    run_id: "r1",
    run_ids: ["r1"],
    title: null,
    title_vi: null,
    input: "/a/b.pdf",
    out_dir: "/a/b-vi",
    outputs: [],
    glossary: "/a/b-vi/b.glossary.csv",
    ...over,
  },
});
