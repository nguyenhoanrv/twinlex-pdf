import { describe, expect, it } from "vitest";
import type { Box, ParagraphMapFile } from "../translate/sidecar";
import fixture from "./fixtures/bert-paragraphs.json";
import { tinyPage } from "./fixtures/tiny-pdf";
import {
  boxArea,
  intersectArea,
  mergeRects,
  normalizeRotation,
  ParagraphMap,
  parseParagraphMap,
  type Rotation,
  rotateBox,
  rotatePoint,
  unrotateBox,
  unrotatePoint,
} from "./parmap";

const bert = () => new ParagraphMap(parseParagraphMap(fixture)!);
const ROTATIONS: Rotation[] = [0, 90, 180, 270];
const close = (a: number[], b: number[]) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i], 4));

describe("rotation", () => {
  it("normalizes any PDF.js angle", () => {
    expect(normalizeRotation(0)).toBe(0);
    expect(normalizeRotation(450)).toBe(90);
    expect(normalizeRotation(-90)).toBe(270);
    expect(normalizeRotation(540)).toBe(180);
  });

  it("round-trips points and boxes for every rotation", () => {
    const box: Box = [0.1, 0.2, 0.4, 0.3];
    for (const r of ROTATIONS) {
      const [x, y] = rotatePoint(0.12, 0.34, r);
      close(unrotatePoint(x, y, r), [0.12, 0.34]);
      close(unrotateBox(rotateBox(box, r), r), box);
      expect(boxArea(rotateBox(box, r))).toBeCloseTo(boxArea(box), 6);
    }
  });

  it("matches PDF.js viewports of pages with /Rotate", async () => {
    // Unrotated frame of the map: (u, v) ↔ PDF point (u·W, H − v·H). Display frame = viewport point / viewport size.
    for (const r of ROTATIONS) {
      const { viewport } = await tinyPage(r);
      expect(normalizeRotation(viewport.rotation)).toBe(r);
      for (const [u, v] of [
        [0, 0],
        [1, 0],
        [0.25, 0.75],
        [0.6, 0.1],
      ]) {
        const [px, py] = viewport.convertToViewportPoint(u * 600, 800 - v * 800);
        close(rotatePoint(u, v, r), [px / viewport.width, py / viewport.height]);
      }
    }
  });
});

describe("geometry", () => {
  it("measures overlap", () => {
    expect(intersectArea([0, 0, 0.5, 0.5], [0.25, 0.25, 1, 1])).toBeCloseTo(0.0625);
    expect(intersectArea([0, 0, 0.1, 0.1], [0.2, 0.2, 0.3, 0.3])).toBe(0);
  });

  it("merges rects on one line and keeps lines apart", () => {
    const merged = mergeRects([
      [0.1, 0.1, 0.2, 0.12],
      [0.2, 0.1005, 0.35, 0.1205],
      [0.1, 0.13, 0.3, 0.15],
      [0.5, 0.5, 0.5, 0.6], // empty
    ]);
    expect(merged).toHaveLength(2);
    close(merged[0], [0.1, 0.1, 0.35, 0.1205]);
    close(merged[1], [0.1, 0.13, 0.3, 0.15]);
  });

  it("does not merge two columns on the same line", () => {
    expect(
      mergeRects([
        [0.1, 0.1, 0.45, 0.12],
        [0.55, 0.1, 0.9, 0.12],
      ]),
    ).toHaveLength(2);
  });
});

describe("parseParagraphMap", () => {
  it("reads the map the core writes", () => {
    const map = bert();
    expect(map.size).toBe(8);
    expect(map.byId("p1-03-d79da3")?.src_text).toBe("Abstract");
    expect(map.onPage(2)).toHaveLength(2);
  });

  it("finds the paragraph a search excerpt box overlaps most on its page", () => {
    const map = bert();
    // overlaps p1-02 mostly and p1-01 a little
    expect(map.overlapping(1, [0.2, 0.11, 0.8, 0.19])?.id).toBe("p1-02-4539d8");
    expect(map.overlapping(1, [0.9, 0.9, 0.95, 0.95])).toBeNull();
    expect(map.overlapping(99, [0, 0, 1, 1])).toBeNull();
  });

  it("rejects a file of the wrong shape and drops broken records", () => {
    expect(parseParagraphMap(null)).toBeNull();
    expect(parseParagraphMap({ version: 2, paragraphs: [] })).toBeNull();
    expect(parseParagraphMap({ version: 1 })).toBeNull();
    const file = parseParagraphMap({
      version: 1,
      paragraphs: [
        { id: "a", page: 1, src_box: [0, 0, 1, 1], dst_boxes: [[0, 0, 1, 1]], source_key: "ka" },
        { id: "a", page: 1, src_box: [0, 0, 1, 1], source_key: "ka" }, // duplicate id
        { id: "b", page: 0, src_box: [0, 0, 1, 1], source_key: "kb" }, // trang sai
        { id: "c", page: 1, src_box: [1, 1, 0, 0], source_key: "kc" }, // inverted box
        { id: "d", page: 2, src_box: [0, 0, 0.5, 0.5], dst_boxes: "x", kind: "weird", source_key: "kd" },
        { id: "e", page: 1, src_box: [0, 0, 1, 1] }, // missing the key that links to the core
        { id: "f", page: 1, src_box: [0, 0, 1, 1], source_key: "" },
        "junk",
      ],
    })!;
    expect(file.paragraphs.map((p) => p.id)).toEqual(["a", "d"]);
    const d = file.paragraphs[1];
    expect(d.kind).toBe("body");
    expect(d.dst_boxes).toEqual([[0, 0, 0.5, 0.5]]); // without target boxes the source boxes are used
    expect(d.src_text).toBe("");
    expect(d.source_key).toBe("kd");
  });
});

describe("hitTest", () => {
  it("finds the paragraph under a point on either side", () => {
    const map = bert();
    // "Abstract": source box [0.2671, 0.26755, 0.34163, 0.27755], translated box is wider [.. 0.50803, 0.28081]
    expect(map.hitTest("src", 1, 0.3, 0.272)?.id).toBe("p1-03-d79da3");
    expect(map.hitTest("dst", 1, 0.45, 0.275)?.id).toBe("p1-03-d79da3");
    expect(map.hitTest("src", 1, 0.45, 0.275)).toBeNull();
    expect(map.hitTest("src", 1, 0.3, 0.9)).toBeNull();
    expect(map.hitTest("src", 3, 0.3, 0.272)).toBeNull(); // page not in the map
  });

  it("prefers the smallest box when boxes overlap", () => {
    const file: ParagraphMapFile = {
      version: 1,
      source_pdf: "x.pdf",
      run_started_at: "",
      paragraphs: [
        {
          id: "big",
          page: 1,
          kind: "image",
          src_box: [0, 0, 1, 1],
          dst_boxes: [[0, 0, 1, 1]],
          src_text: "",
          dst_text: "",
          source_key: "",
          src_raw: "",
          dst_raw: "",
        },
        {
          id: "small",
          page: 1,
          kind: "body",
          src_box: [0.4, 0.4, 0.6, 0.6],
          dst_boxes: [[0.4, 0.4, 0.6, 0.6]],
          src_text: "",
          dst_text: "",
          source_key: "",
          src_raw: "",
          dst_raw: "",
        },
      ],
    };
    const map = new ParagraphMap(file);
    expect(map.hitTest("src", 1, 0.5, 0.5)?.id).toBe("small");
    expect(map.hitTest("src", 1, 0.1, 0.1)?.id).toBe("big");
  });

  it("maps a click on a rotated page back to the map frame", () => {
    const map = bert();
    const center: [number, number] = [0.3, 0.272]; // middle of "Abstract", unrotated frame
    for (const r of ROTATIONS) {
      const [x, y] = rotatePoint(center[0], center[1], r);
      expect(map.hitTest("src", 1, x, y, r)?.id).toBe("p1-03-d79da3");
    }
  });
});

describe("fromSelection", () => {
  const abstractBody: Box = [0.14961, 0.28913, 0.45909, 0.50233]; // paragraph p1-04

  it("picks the paragraph holding most of the selection", () => {
    const map = bert();
    // a small part touches "Abstract", most of it lies in the abstract paragraph
    const rects: Box[] = [
      [0.27, 0.27, 0.3, 0.275],
      [0.15, 0.3, 0.45, 0.32],
      [0.15, 0.32, 0.45, 0.34],
    ];
    expect(map.fromSelection("src", [{ page: 1, rects, rotation: 0 }])?.id).toBe("p1-04-4ed9f6");
  });

  it("adds up parts across pages", () => {
    const map = bert();
    const p2 = map.onPage(2)[1];
    const parts = [
      { page: 1, rects: [[0.15, 0.49, 0.2, 0.5] as Box], rotation: 0 as Rotation },
      { page: 2, rects: [[p2.src_box[0], p2.src_box[1], p2.src_box[2], p2.src_box[3]] as Box], rotation: 0 as Rotation },
    ];
    expect(map.fromSelection("src", parts)?.id).toBe(p2.id);
  });

  it("returns null when nothing is touched", () => {
    expect(bert().fromSelection("src", [{ page: 1, rects: [[0.9, 0.95, 0.95, 0.97]], rotation: 0 }])).toBeNull();
    expect(bert().fromSelection("src", [])).toBeNull();
  });

  it("works on rotated pages", () => {
    const map = bert();
    for (const r of ROTATIONS) {
      const shown = rotateBox([0.2, 0.35, 0.4, 0.37], r);
      expect(map.fromSelection("src", [{ page: 1, rects: [shown], rotation: r }])?.id).toBe("p1-04-4ed9f6");
    }
    expect(abstractBody[0]).toBeLessThan(0.2);
  });
});

describe("counterpart", () => {
  it("gives the boxes on the other side", () => {
    const map = bert();
    const fromSrc = map.counterpart("p1-03-d79da3", "src")!;
    expect(fromSrc.page).toBe(1);
    expect(fromSrc.boxes).toEqual([[0.2671, 0.26755, 0.50803, 0.28081]]);
    const fromDst = map.counterpart("p1-03-d79da3", "dst")!;
    expect(fromDst.boxes).toEqual([[0.2671, 0.26755, 0.34163, 0.27755]]);
    expect(map.counterpart("nope", "src")).toBeNull();
  });
});
