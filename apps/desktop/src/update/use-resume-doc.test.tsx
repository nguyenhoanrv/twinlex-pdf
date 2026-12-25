// @vitest-environment happy-dom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { AppState } from "../state/store";
import { useResumeDoc } from "./use-resume-doc";

afterEach(cleanup);

type View = Pick<AppState, "doc" | "recents">;
const listed = [{ pdf: "/s/a.pdf" }] as AppState["recents"];

function setup() {
  const openPdf = vi.fn();
  const hook = renderHook((view: View) => useResumeDoc(view, openPdf), { initialProps: { doc: null, recents: [] } as View });
  act(() => hook.result.current("/s/a.pdf"));
  return { openPdf, rerender: hook.rerender };
}

it("đợi danh sách thư viện (có trang đọc dở) rồi mới mở lại, đúng một lần", () => {
  const { openPdf, rerender } = setup();
  expect(openPdf).not.toHaveBeenCalled();
  rerender({ doc: null, recents: listed });
  rerender({ doc: null, recents: [...listed] });
  expect(openPdf).toHaveBeenCalledTimes(1);
  expect(openPdf).toHaveBeenCalledWith("/s/a.pdf");
});

it("người dùng đã mở tài liệu khác thì thôi", () => {
  const { openPdf, rerender } = setup();
  rerender({ doc: { path: "/s/b.pdf" }, recents: [] });
  rerender({ doc: null, recents: listed });
  expect(openPdf).not.toHaveBeenCalled();
});
