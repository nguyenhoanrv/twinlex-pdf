// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { PaneHead } from "./pane-head";

afterEach(cleanup);

const head = (props: Partial<Parameters<typeof PaneHead>[0]> = {}) => render(<PaneHead side="src" single={false} {...props} />);

describe("đầu khung đọc", () => {
  it("ô bản gốc ghi Tiếng Anh khi chưa biết ngôn ngữ và Tiếng Nhật khi nguồn là tiếng Nhật", () => {
    const { unmount } = head();
    expect(screen.getByText("Tiếng Anh")).toBeTruthy();
    unmount();
    head({ sourceLang: "ja" });
    expect(screen.getByText("Tiếng Nhật")).toBeTruthy();
    expect(screen.queryByText("Tiếng Anh")).toBeNull();
  });

  it("ô bản dịch luôn là Tiếng Việt", () => {
    head({ side: "dst", sourceLang: "ja" });
    expect(screen.getByText("Tiếng Việt")).toBeTruthy();
  });

  it("một khung: có chấm chỉ khung đang xem và cách vuốt", () => {
    head({ single: true });
    expect(screen.getByRole("img", { name: "Vuốt sang trái để xem bản dịch" })).toBeTruthy();
  });
});
