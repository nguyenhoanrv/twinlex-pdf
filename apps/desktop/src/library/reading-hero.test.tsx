// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-fs", () => ({ stat: vi.fn(), readFile: vi.fn() }));
vi.mock("@tauri-apps/plugin-store", () => ({ load: vi.fn() }));

import type { RecentView } from "../translate/client";
import type { Cover, CoverLoader } from "./doc-cover";
import { ReadingHero } from "./reading-hero";

afterEach(cleanup);

const recent = {
  pdf: "/a.pdf",
  out_dir: "/a-vi",
  date: "2026-11-20T10:00:00+07:00",
  total_pages: 3,
  pdf_exists: true,
  outputs_exist: false,
  last_page: 2,
} as unknown as RecentView;

describe("ReadingHero", () => {
  it("shows the whole page in its own shape", () => {
    const cover: Cover = { status: "ok", url: "blob:x", author: null, ratio: 1.5 };
    const loader: CoverLoader = { load: async () => cover, peek: () => cover };
    const { container } = render(<ReadingHero recent={recent} loader={loader} author={null} onOpen={() => {}} />);
    const page = container.querySelector("[data-page]") as HTMLElement;
    expect(page.style.aspectRatio).toBe("1.5 / 1");
  });
});
