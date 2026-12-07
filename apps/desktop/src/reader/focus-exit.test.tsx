// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FOCUS_EXIT_IDLE_MS, FocusExit } from "./focus-exit";

function Area({ onExit = () => undefined }: { onExit?(): void }) {
  const [area, setArea] = useState<HTMLDivElement | null>(null);
  return (
    <div ref={setArea}>
      <div data-testid="page" />
      <FocusExit area={area} onExit={onExit} />
    </div>
  );
}

const button = () => screen.getByRole("button", { name: /Thoát chế độ tập trung/ });
const hidden = () => button().parentElement!.dataset.hidden;
const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
const move = (clientY: number) => act(() => void fireEvent.mouseMove(screen.getByTestId("page"), { clientY }));

describe("nút thoát chế độ tập trung", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("tự ẩn sau một lúc", () => {
    render(<Area />);
    expect(hidden()).toBe("false");
    wait(FOCUS_EXIT_IDLE_MS);
    expect(hidden()).toBe("true");
  });

  it("rê chuột lên đỉnh thì hiện và giữ nguyên, rời đi thì ẩn lại", () => {
    render(<Area />);
    wait(FOCUS_EXIT_IDLE_MS);
    move(10);
    expect(hidden()).toBe("false");
    wait(FOCUS_EXIT_IDLE_MS * 2);
    expect(hidden()).toBe("false");
    move(400);
    wait(FOCUS_EXIT_IDLE_MS - 100);
    // moving around lower down does not restart the countdown
    move(420);
    wait(100);
    expect(hidden()).toBe("true");
  });

  it("đang được focus thì không ẩn, bấm thì thoát", () => {
    const onExit = vi.fn();
    render(<Area onExit={onExit} />);
    act(() => button().focus());
    wait(FOCUS_EXIT_IDLE_MS);
    expect(hidden()).toBe("false");
    fireEvent.click(button());
    expect(onExit).toHaveBeenCalledOnce();
  });
});
