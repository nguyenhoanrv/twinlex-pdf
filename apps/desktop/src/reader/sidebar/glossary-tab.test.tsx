// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-fs", () => ({
  readTextFile: vi.fn(async () => "source,target,tgt_lng\r\nencoder,bộ mã hóa,vi\r\nself-attention,tự chú ý,vi\r\n"),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn(async () => undefined) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(async () => "/tai-ve/thuat-ngu.csv") }));
vi.mock("../../translate/library-api", () => ({ saveGlossaryCsv: vi.fn(async (_dir: string, dest: string) => dest) }));

import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { readTextFile } from "@tauri-apps/plugin-fs";
import { UserGlossaryStore } from "../../state/edits";
import { emptyQueue, type QueueAction, type QueueState, queueReducer } from "../../state/queue";
import type { AppState } from "../../state/store";
import { settle } from "../../test/fake-assist";
import { saveGlossaryCsv } from "../../translate/library-api";
import type { UserTerm } from "../../translate/sidecar";
import { GlossaryTab } from "./glossary-tab";
import { translationOf, withState } from "./test-utils";

afterEach(cleanup);

const queueOf = (actions: QueueAction[]): QueueState => actions.reduce(queueReducer, emptyQueue);

async function setup(initial: UserTerm[] | Error = [], state: Partial<AppState> = {}) {
  const saved: UserTerm[][] = [];
  const store = new UserGlossaryStore("/a/b-vi", () => undefined, {
    load: async () => {
      if (initial instanceof Error) throw initial;
      return initial;
    },
    save: async (_d, t) => void saved.push([...t]),
  });
  await store.load();
  render(withState(<GlossaryTab store={store} />, { translation: translationOf(), ...state }));
  await act(async () => settle());
  return { store, saved };
}
const cell = (source: string) => screen.getByRole("row", { name: new RegExp(source) });

describe("tab Thuật ngữ", () => {
  it("bảng gộp: dòng người dùng sửa đè lên lượt 0, có dấu đã sửa và nút quay về", async () => {
    await setup([
      { source: "encoder", target: "khối mã hóa" },
      { source: "token", target: "từ tố" },
    ]);
    expect(within(cell("encoder")).getByRole("button", { name: "khối mã hóa" })).toBeTruthy();
    expect(within(cell("encoder")).getByText("đã sửa").getAttribute("title")).toContain("bộ mã hóa");
    expect(within(cell("token")).getByText("đã thêm")).toBeTruthy();
    expect(within(cell("self-attention")).queryByText("đã sửa")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("3 thuật ngữ · 2 đã sửa");
  });

  it("sửa tại chỗ: Enter lưu vào glossary-user.csv; Esc hủy; ↺ quay về bản lượt 0", async () => {
    const { saved, store } = await setup();
    fireEvent.click(within(cell("self-attention")).getByRole("button", { name: "tự chú ý" }));
    const input = screen.getByRole("textbox", { name: "Bản dịch của self-attention" });
    fireEvent.change(input, { target: { value: "cơ chế tự chú ý" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await act(async () => store.flush());
    expect(saved.slice(-1)[0]).toEqual([{ source: "self-attention", target: "cơ chế tự chú ý" }]);
    fireEvent.click(within(cell("encoder")).getByRole("button", { name: "bộ mã hóa" }));
    const enc = screen.getByRole("textbox", { name: "Bản dịch của encoder" });
    fireEvent.change(enc, { target: { value: "thử" } });
    fireEvent.keyDown(enc, { key: "Escape" });
    await act(async () => store.flush());
    expect(saved).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Bỏ chỗ sửa của self-attention" }));
    await act(async () => store.flush());
    expect(saved.slice(-1)[0]).toEqual([]);
    expect(within(cell("self-attention")).getByRole("button", { name: "tự chú ý" })).toBeTruthy();
  });

  it("thêm thuật ngữ mới; thuật ngữ đã có (khác hoa thường) thì báo trùng, không thêm", async () => {
    const { saved, store } = await setup();
    const add = (source: string, target: string) => {
      fireEvent.change(screen.getByRole("textbox", { name: "Thuật ngữ gốc mới" }), { target: { value: source } });
      fireEvent.change(screen.getByRole("textbox", { name: "Bản dịch của thuật ngữ mới" }), { target: { value: target } });
      fireEvent.click(screen.getByRole("button", { name: "Thêm" }));
    };
    add(" Encoder ", "bộ mã");
    await act(async () => settle());
    expect(screen.getByText(/đã có trong bảng/)).toBeTruthy();
    await act(async () => store.flush());
    expect(saved).toHaveLength(0);
    add("token", "từ tố");
    await act(async () => store.flush());
    expect(saved.slice(-1)[0]).toEqual([{ source: "token", target: "từ tố" }]);
  });

  it("đang dịch lại: chỉ xem, không sửa được", async () => {
    const queue = queueOf([
      {
        type: "add",
        id: "r",
        pdf: "/a/b.pdf",
        outDir: "/a/b-vi",
        pages: null,
        options: { model: null, noReview: false, ignoreCache: false },
      },
      { type: "starting", id: "r" },
    ]);
    await setup([], { doc: { path: "/a/b.pdf" }, queue });
    expect((within(cell("encoder")).getByRole("button", { name: "bộ mã hóa" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: "Thêm" })).toBeNull();
    expect(screen.getByText(/chờ xong rồi sửa thuật ngữ/)).toBeTruthy();
  });

  it("glossary-user.csv hỏng: báo lỗi và khóa sửa", async () => {
    await setup(new Error("glossary-user.csv không đúng định dạng"));
    expect(screen.getByRole("alert").textContent).toBeTruthy();
    expect((within(cell("encoder")).getByRole("button", { name: "bộ mã hóa" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("lọc theo cả gốc lẫn bản dịch; Xuất CSV lưu bảng hiệu lực nếu lõi đã ghi", async () => {
    await setup([], { translation: translationOf({ glossary_effective: "/a/b-vi/b.glossary.effective.csv" }) });
    fireEvent.change(screen.getByRole("searchbox", { name: "Lọc thuật ngữ" }), { target: { value: "chú ý" } });
    expect(screen.getAllByRole("row")).toHaveLength(1);
    expect(screen.getByRole("status").textContent).toContain("1/2 thuật ngữ");
    fireEvent.click(screen.getByRole("button", { name: "Xuất CSV" }));
    await act(async () => settle());
    expect(saveDialog).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "b.glossary.effective.csv" }));
    expect(readTextFile).toHaveBeenLastCalledWith("/a/b-vi/b.glossary.effective.csv");
    expect(saveGlossaryCsv).toHaveBeenCalledWith("/a/b-vi", "/tai-ve/thuat-ngu.csv", expect.stringContaining("encoder"));
  });

  it("chưa có bản dịch: giải thích", async () => {
    render(withState(<GlossaryTab store={null} />));
    expect(screen.getByText(/Dịch tài liệu để có bảng thuật ngữ/)).toBeTruthy();
  });
});
