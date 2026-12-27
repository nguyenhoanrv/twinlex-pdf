// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { Cover, CoverLoader } from "@/library/doc-cover";
import { CoverImage } from "./book-cover";

afterEach(cleanup);

function shown(ratio: number, natural = false) {
  const cover: Cover = { status: "ok", url: "blob:x", author: null, ratio };
  const loader: CoverLoader = { load: async () => cover, peek: () => cover };
  const { container } = render(<CoverImage pdf="/a.pdf" title="a" loader={loader} natural={natural} />);
  const img = container.querySelector("img") as HTMLImageElement;
  return { box: img.parentElement as HTMLElement, img };
}

describe("CoverImage", () => {
  it("an upright page fills the book shape", () => {
    const { box, img } = shown(0.7, true);
    expect(img.className).toContain("object-cover");
    expect(box.style.aspectRatio).toBe("");
  });

  it("a landscape page is shown whole, never cut at the sides", () => {
    const { box, img } = shown(16 / 9);
    expect(img.className).toContain("object-contain");
    expect(box.style.aspectRatio).toBe("");
  });

  it("on the shelf the box takes the shape of a landscape page", () => {
    const { box } = shown(1.5, true);
    expect(box.style.aspectRatio).toBe("1.5 / 1");
  });
});
