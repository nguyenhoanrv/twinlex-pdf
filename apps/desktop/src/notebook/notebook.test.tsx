// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DocNotes } from "../translate/library-api";
import type { Highlight } from "../translate/sidecar";

const disk = new Map<string, Highlight[]>();
const list = vi.fn<() => Promise<DocNotes[]>>();
const undos: (() => unknown)[] = [];

vi.mock("../translate/library-api", () => ({ listAllNotes: () => list() }));
vi.mock("../translate/sidecar", async (original) => ({
  ...(await original<typeof import("../translate/sidecar")>()),
  loadNotes: async (dir: string) => ({ version: 2, highlights: disk.get(dir) ?? [] }),
  saveNotes: async (dir: string, file: { highlights: Highlight[] }) => void disk.set(dir, file.highlights),
}));
vi.mock("../state/toasts", () => ({ toasts: { deleted: (_: string, undo: () => unknown) => undos.push(undo), error: vi.fn() } }));

const { useAllNotes } = await import("./use-all-notes");
const { NotebookScreen } = await import("./notebook-screen");
const { clipBox } = await import("./note-clip");

const note = (id: string, color: Highlight["color"]): Highlight => ({
  id,
  color,
  side: "dst",
  page: 3,
  paragraph_id: "p1",
  offset: 0,
  rects: [[0.1, 0.2, 0.5, 0.3]],
  text: `đoạn ${id}`,
  created_at: "t",
});
const doc = (highlights: Highlight[]): DocNotes => ({ pdf: "/a/paper.pdf", out_dir: "/a/paper-vi", highlights, error: null });
const loader = { load: async () => ({ status: "failed" as const }), peek: () => undefined };

beforeEach(() => {
  disk.clear();
  undos.length = 0;
  disk.set("/a/paper-vi", [note("1", "yellow"), note("2", "blue")]);
  list.mockImplementation(async () => [doc(disk.get("/a/paper-vi") ?? [])]);
});
afterEach(cleanup);

describe("Sổ tay", () => {
  it("xóa bài không mở thì ghi thẳng vào file, Hoàn tác đưa về đúng chỗ", async () => {
    const { result } = renderHook(() => useAllNotes(true, 0, null));
    await waitFor(() => expect(result.current.count).toBe(2));
    act(() => result.current.remove(result.current.docs[0], result.current.docs[0].highlights[0]));
    await waitFor(() => expect(result.current.count).toBe(1));
    expect(disk.get("/a/paper-vi")?.map((h) => h.id)).toEqual(["2"]);
    await act(async () => void (await undos[0]()));
    expect(disk.get("/a/paper-vi")?.map((h) => h.id)).toEqual(["1", "2"]);
    expect(result.current.count).toBe(2);
  });

  it("bài đang mở thì xóa qua NotesStore của nó", async () => {
    const store = { outDir: "/a/paper-vi", remove: vi.fn(), reinstate: vi.fn(() => true) };
    const { result } = renderHook(() => useAllNotes(true, 0, store as never));
    await waitFor(() => expect(result.current.count).toBe(2));
    act(() => result.current.remove(result.current.docs[0], result.current.docs[0].highlights[1]));
    expect(store.remove).toHaveBeenCalledWith("2");
    expect(disk.get("/a/paper-vi")).toHaveLength(2);
  });

  it("lọc theo màu, mở đúng trang và đoạn", () => {
    const onOpen = vi.fn();
    const notes = { docs: [doc([note("1", "yellow"), note("2", "blue")])], loading: false, count: 2, remove: vi.fn() };
    render(<NotebookScreen notes={notes} recents={[]} onOpen={onOpen} onLibrary={() => {}} loader={loader} />);
    fireEvent.click(screen.getByRole("button", { name: "Cần xem lại" }));
    expect(screen.queryByText("đoạn 1")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Mở trang 3" }));
    expect(onOpen).toHaveBeenCalledWith({ pdf: "/a/paper.pdf", page: 3, paragraphId: "p1" });
  });

  it("chưa có ghi chú thì mời về thư viện", () => {
    const onLibrary = vi.fn();
    render(
      <NotebookScreen
        notes={{ docs: [], loading: false, count: 0, remove: vi.fn() }}
        recents={[]}
        onOpen={() => {}}
        onLibrary={onLibrary}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Về thư viện" }));
    expect(onLibrary).toHaveBeenCalled();
  });

  it("khung cắt bao mọi ô của đoạn đánh dấu", () => {
    const box = clipBox([
      [0.2, 0.2, 0.4, 0.25],
      [0.1, 0.26, 0.3, 0.3],
    ]);
    expect(box?.map((v) => Math.round(v * 1000) / 1000)).toEqual([0.088, 0.188, 0.412, 0.312]);
    expect(clipBox([])).toBeNull();
  });
});
