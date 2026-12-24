// @vitest-environment happy-dom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyStoredTheme, readStoredTheme, ThemeProvider, useResolvedTheme } from "./theme-provider";

/** Fake `matchMedia` for `prefers-color-scheme: dark`; its value can be changed and it counts the attached listeners. */
function fakeSystemTheme(initialDark: boolean) {
  let dark = initialDark;
  const listeners = new Set<() => void>();
  const query = {
    get matches() {
      return dark;
    },
    media: "(prefers-color-scheme: dark)",
    addEventListener: (_: string, fn: () => void) => listeners.add(fn),
    removeEventListener: (_: string, fn: () => void) => listeners.delete(fn),
  };
  vi.spyOn(window, "matchMedia").mockImplementation(() => query as unknown as MediaQueryList);
  return {
    listeners,
    set(next: boolean) {
      dark = next;
      act(() => listeners.forEach((fn) => fn()));
    },
  };
}

const isDark = () => document.documentElement.classList.contains("dark");

function Probe() {
  return <span data-testid="resolved">{useResolvedTheme()}</span>;
}

beforeEach(() => {
  document.documentElement.classList.remove("dark");
  window.localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ThemeProvider", () => {
  it("đặt và bỏ class dark theo light, dark và system", () => {
    fakeSystemTheme(true);
    const { rerender, getByTestId } = render(
      <ThemeProvider theme="dark">
        <Probe />
      </ThemeProvider>,
    );
    expect(isDark()).toBe(true);
    expect(getByTestId("resolved").textContent).toBe("dark");
    rerender(
      <ThemeProvider theme="light">
        <Probe />
      </ThemeProvider>,
    );
    expect(isDark()).toBe(false);
    expect(getByTestId("resolved").textContent).toBe("light");
    rerender(
      <ThemeProvider theme="system">
        <Probe />
      </ThemeProvider>,
    );
    expect(isDark()).toBe(true);
  });

  it("khi là system thì theo matchMedia lúc hệ thống đổi chủ đề", () => {
    const system = fakeSystemTheme(false);
    render(
      <ThemeProvider theme="system">
        <Probe />
      </ThemeProvider>,
    );
    expect(isDark()).toBe(false);
    system.set(true);
    expect(isDark()).toBe(true);
    system.set(false);
    expect(isDark()).toBe(false);
  });

  it("chỉ nghe prefers-color-scheme khi là system", () => {
    const system = fakeSystemTheme(false);
    const { rerender } = render(
      <ThemeProvider theme="light">
        <Probe />
      </ThemeProvider>,
    );
    expect(system.listeners.size).toBe(0);
    system.set(true);
    expect(isDark()).toBe(false);
    rerender(
      <ThemeProvider theme="system">
        <Probe />
      </ThemeProvider>,
    );
    expect(system.listeners.size).toBe(1);
    expect(isDark()).toBe(true);
    rerender(
      <ThemeProvider theme="dark">
        <Probe />
      </ThemeProvider>,
    );
    expect(system.listeners.size).toBe(0);
  });

  it("ghi bản sao chủ đề vào localStorage để lần khởi động sau áp trước lần vẽ đầu", () => {
    fakeSystemTheme(false);
    render(
      <ThemeProvider theme="dark">
        <Probe />
      </ThemeProvider>,
    );
    expect(readStoredTheme()).toBe("dark");
    cleanup();
    document.documentElement.classList.remove("dark");
    applyStoredTheme();
    expect(isDark()).toBe(true);
  });
});

describe("bản sao chủ đề trong localStorage", () => {
  it("giá trị lạ hoặc chưa có thì về system", () => {
    expect(readStoredTheme()).toBe("system");
    window.localStorage.setItem("twinlex.theme", "blue");
    expect(readStoredTheme()).toBe("system");
  });

  it("localStorage ném lỗi thì về system và vẫn vẽ được", () => {
    fakeSystemTheme(true);
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("bị chặn");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("bị chặn");
    });
    expect(readStoredTheme()).toBe("system");
    applyStoredTheme();
    expect(isDark()).toBe(true);
    expect(() =>
      render(
        <ThemeProvider theme="light">
          <Probe />
        </ThemeProvider>,
      ),
    ).not.toThrow();
    expect(isDark()).toBe(false);
  });
});
