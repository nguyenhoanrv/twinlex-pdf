// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, expect, it } from "vitest";
import { Toaster } from "./sonner";

afterEach(cleanup);

it("toast lỗi không tự tắt vẫn đóng được bằng nút", async () => {
  render(<Toaster />);
  act(() => void toast.error("Có lỗi", { duration: Number.POSITIVE_INFINITY }));
  fireEvent.click(await screen.findByRole("button", { name: "Đóng thông báo" }));
  await waitFor(() => expect(screen.queryByText("Có lỗi")).toBeNull());
});
