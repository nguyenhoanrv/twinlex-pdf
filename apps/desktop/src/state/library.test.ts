import { afterEach, describe, expect, it, vi } from "vitest";
import type { RecentView } from "../translate/client";
import { describeRecent, filterLibrary, foldText, LastPageSaver } from "./library";

const entry = (pdf: string, opened_at: string): RecentView => ({
  pdf,
  out_dir: pdf.replace(/\.pdf$/, "-vi"),
  date: opened_at,
  total_pages: 3,
  model: "m",
  pages: null,
  status: "ok",
  opened_at,
  last_page: null,
  last_read_at: null,
  title: null,
  title_vi: null,
  pdf_exists: true,
  outputs_exist: true,
});

describe("foldText", () => {
  it("bỏ dấu tiếng Việt, đ/Đ thành d, chữ thường", () => {
    expect(foldText("Bài Báo Đầu Tiên")).toBe("bai bao dau tien");
    expect(foldText("ĐƯỜNG ĐI CỦA NGƯỜI")).toBe("duong di cua nguoi");
    expect(foldText("Ỹ ỹ Ữ ự ặ Ẫ ở")).toBe("y y u u a a o");
    expect(foldText("đđĐĐ")).toBe("dddd");
  });

  it("chữ đã dựng sẵn (NFC) và chữ tổ hợp (NFD) cho cùng kết quả", () => {
    const nfc = "Nguyễn Thị Hoà".normalize("NFC");
    const nfd = "Nguyễn Thị Hoà".normalize("NFD");
    expect(nfc).not.toBe(nfd);
    expect(foldText(nfc)).toBe(foldText(nfd));
    expect(foldText(nfc)).toBe("nguyen thi hoa");
  });

  it("gộp khoảng trắng, giữ chữ không có dấu và chữ số", () => {
    expect(foldText("  BERT   2019\tbản  dịch ")).toBe("bert 2019 ban dich");
    expect(foldText("")).toBe("");
    expect(foldText("über café")).toBe("uber cafe");
  });
});

describe("filterLibrary", () => {
  const list = [
    entry("/a/Bài báo BERT.pdf", "2026-11-20T10:00:00+07:00"),
    entry("/a/Đường đi ngắn nhất.pdf", "2026-11-21T09:00:00+07:00"),
    entry("/b/attention-is-all-you-need.pdf", "2026-11-19T08:00:00+07:00"),
    entry("/c/thu muc co dau Bài/khac.pdf", "2026-11-18T08:00:00+07:00"),
    entry("/a/hong-ngay.pdf", "không phải ngày"),
  ];

  it("ô tìm rỗng: mọi mục, xếp theo lần mở gần nhất, ngày hỏng xếp cuối", () => {
    expect(filterLibrary(list, "").map((e) => e.pdf)).toEqual([
      "/a/Đường đi ngắn nhất.pdf",
      "/a/Bài báo BERT.pdf",
      "/b/attention-is-all-you-need.pdf",
      "/c/thu muc co dau Bài/khac.pdf",
      "/a/hong-ngay.pdf",
    ]);
    expect(filterLibrary(list, "   ")).toHaveLength(5);
  });

  it("gõ không dấu, có dấu, hoa thường đều tìm thấy", () => {
    for (const q of ["bai bao", "BÀI BÁO", "bài bao", "Bai Bao bert", "bert"])
      expect(
        filterLibrary(list, q).map((e) => e.pdf),
        q,
      ).toEqual(["/a/Bài báo BERT.pdf"]);
    for (const q of ["duong", "đường", "DUONG DI", "ngan nhat"])
      expect(
        filterLibrary(list, q).map((e) => e.pdf),
        q,
      ).toEqual(["/a/Đường đi ngắn nhất.pdf"]);
  });

  it("chỉ tìm theo tên file, không theo thư mục", () => {
    expect(filterLibrary(list, "thu muc")).toEqual([]);
    expect(filterLibrary(list, "khac").map((e) => e.pdf)).toEqual(["/c/thu muc co dau Bài/khac.pdf"]);
  });

  it("mỗi từ phải có trong tên, không cần đúng thứ tự", () => {
    expect(filterLibrary(list, "need attention").map((e) => e.pdf)).toEqual(["/b/attention-is-all-you-need.pdf"]);
    expect(filterLibrary(list, "attention bert")).toEqual([]);
    expect(filterLibrary(list, "xyz")).toEqual([]);
  });

  it("không đổi mảng đầu vào", () => {
    const copy = [...list];
    filterLibrary(list, "");
    expect(list).toEqual(copy);
  });
});

describe("describeRecent: bản dịch một phần", () => {
  it("N/tổng trang đã dịch, đếm theo tập trang", () => {
    expect(describeRecent({ model: "m", pages: "21-62", total_pages: 634 })).toBe("42/634 trang đã dịch · m");
    expect(describeRecent({ model: null, pages: "1-2,5,9-10", total_pages: 16 })).toBe("5/16 trang đã dịch");
    expect(describeRecent({ model: "m", pages: null, total_pages: 634 })).toBe("634 trang · m");
    expect(describeRecent({ model: null, pages: "1-3", total_pages: null })).toBe("đã dịch trang 1-3");
    expect(describeRecent({ model: null, pages: "x", total_pages: 10 })).toBe("đã dịch trang x trên 10");
  });
});

describe("LastPageSaver: nhớ trang đang đọc", () => {
  afterEach(() => vi.useRealTimers());

  it("ghi một lần, 1 giây sau lần đổi trang cuối, với trang mới nhất", async () => {
    vi.useFakeTimers();
    const saved: [string, number][] = [];
    const saver = new LastPageSaver(async (pdf, page) => void saved.push([pdf, page]));
    for (const p of [2, 3, 4, 5]) {
      saver.report("/a.pdf", p);
      await vi.advanceTimersByTimeAsync(400);
    }
    expect(saved).toEqual([]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(saved).toEqual([["/a.pdf", 5]]);
    saver.report("/a.pdf", 5); // same page: not written again
    await vi.advanceTimersByTimeAsync(2000);
    expect(saved).toHaveLength(1);
  });

  it("đổi tài liệu thì ghi ngay trang của tài liệu trước; flush ghi trang đang chờ", async () => {
    vi.useFakeTimers();
    const saved: [string, number][] = [];
    const saver = new LastPageSaver(async (pdf, page) => void saved.push([pdf, page]));
    saver.report("/a.pdf", 7);
    saver.report("/b.pdf", 2);
    await vi.advanceTimersByTimeAsync(0);
    expect(saved).toEqual([["/a.pdf", 7]]);
    await saver.flush();
    expect(saved).toEqual([
      ["/a.pdf", 7],
      ["/b.pdf", 2],
    ]);
    saver.report("/b.pdf", 0); // invalid page is dropped
    await saver.flush();
    expect(saved).toHaveLength(2);
  });

  it("ghi lỗi: thử lại rồi mới báo", async () => {
    let calls = 0;
    const errors: unknown[] = [];
    const saver = new LastPageSaver(
      async () => {
        calls++;
        throw new Error("đĩa đầy");
      },
      0,
      (e) => errors.push(e),
      [1, 1, 1],
    );
    saver.report("/a.pdf", 3);
    await saver.flush();
    expect(errors).toHaveLength(1);
    expect(calls).toBe(4);
  });
});
