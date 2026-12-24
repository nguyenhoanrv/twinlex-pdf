// @vitest-environment happy-dom
import { act, cleanup, render, screen } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Drawer, DrawerContent, DrawerTitle } from "@/components/ui/drawer";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Toaster } from "@/components/ui/sonner";
import { Overlay } from "../pdf/overlay";
import type { SyncScroll } from "../pdf/sync-scroll";
import type { PdfPane } from "../pdf/viewer";
import { ESC_OWNERS } from "../shell/shortcuts";

afterEach(() => {
  cleanup();
  toast.dismiss();
  vi.restoreAllMocks();
});

/** Minimal fake PDF.js frame: just enough for `Overlay` to register its listeners. */
function fakePane(): PdfPane {
  const container = document.createElement("div");
  document.body.append(container);
  return {
    container,
    doc: {},
    viewer: { getPageView: () => undefined, pagesCount: 0, currentPageNumber: 1 },
    eventBus: { on: () => undefined },
  } as unknown as PdfPane;
}

/** `Overlay` only reads the selection (`readSelection`) after a `pointerup` outside `.pt-ui`; returns whether it read it. */
async function pointerUpReadsSelection(target: Element): Promise<boolean> {
  const overlay = new Overlay({ src: fakePane(), dst: fakePane() }, { scrollPane: () => undefined } as unknown as SyncScroll);
  const spy = vi.spyOn(overlay, "readSelection");
  target.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0 }));
  await act(async () => {
    await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
  });
  overlay.destroy();
  return spy.mock.calls.length > 0;
}

async function slot(name: string): Promise<Element> {
  await screen.findByText("nội dung");
  const el = document.querySelector(`[data-slot="${name}"]`);
  if (!el) throw new Error(`không thấy data-slot=${name}`);
  return el;
}

describe("lớp pt-ui của component shadcn nổi", () => {
  it("điều kiện đối chứng: thả chuột lên phần tử thường thì Overlay đọc vùng chọn", async () => {
    const plain = document.createElement("div");
    document.body.append(plain);
    expect(await pointerUpReadsSelection(plain)).toBe(true);
  });

  it("popover: Positioner và Popup mang pt-ui", async () => {
    render(
      <Popover open>
        <PopoverTrigger>mở</PopoverTrigger>
        <PopoverContent>nội dung</PopoverContent>
      </Popover>,
    );
    const popup = await slot("popover-content");
    expect(popup.classList.contains("pt-ui")).toBe(true);
    expect(popup.parentElement!.classList.contains("pt-ui")).toBe(true);
    expect(await pointerUpReadsSelection(popup.parentElement!)).toBe(false);
    expect(await pointerUpReadsSelection(popup)).toBe(false);
  });

  it("dropdown-menu: Positioner, Popup và mục menu không đọc vùng chọn", async () => {
    render(
      <DropdownMenu open>
        <DropdownMenuTrigger>mở</DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuItem>nội dung</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>,
    );
    const popup = await slot("dropdown-menu-content");
    expect(popup.classList.contains("pt-ui")).toBe(true);
    expect(popup.parentElement!.classList.contains("pt-ui")).toBe(true);
    expect(await pointerUpReadsSelection(popup.parentElement!)).toBe(false);
    expect(await pointerUpReadsSelection(screen.getByText("nội dung"))).toBe(false);
  });

  it("sheet: nền và nội dung không đọc vùng chọn", async () => {
    render(
      <Sheet open>
        <SheetContent>
          <SheetTitle>tiêu đề</SheetTitle>
          nội dung
        </SheetContent>
      </Sheet>,
    );
    const content = await slot("sheet-content");
    const backdrop = document.querySelector('[data-slot="sheet-overlay"]')!;
    expect(backdrop).toBeTruthy();
    expect(await pointerUpReadsSelection(backdrop)).toBe(false);
    expect(await pointerUpReadsSelection(content)).toBe(false);
  });

  it("dialog: nền và nội dung không đọc vùng chọn; Esc từ trong hộp thoại thuộc về nó (ESC_OWNERS nhận role=dialog)", async () => {
    render(
      <Dialog open>
        <DialogContent>
          <DialogTitle>tiêu đề</DialogTitle>
          <button>nội dung</button>
        </DialogContent>
      </Dialog>,
    );
    const content = await slot("dialog-content");
    const backdrop = document.querySelector('[data-slot="dialog-overlay"]')!;
    expect(backdrop).toBeTruthy();
    expect(await pointerUpReadsSelection(backdrop)).toBe(false);
    expect(await pointerUpReadsSelection(content)).toBe(false);
    expect(screen.getByText("nội dung").closest(ESC_OWNERS)).not.toBeNull();
  });

  it("drawer: nền, khung nhìn và nội dung không đọc vùng chọn", async () => {
    render(
      <Drawer open>
        <DrawerContent>
          <DrawerTitle>tiêu đề</DrawerTitle>
          nội dung
        </DrawerContent>
      </Drawer>,
    );
    const popup = await slot("drawer-popup");
    for (const name of ["drawer-overlay", "drawer-viewport"]) {
      const el = document.querySelector(`[data-slot="${name}"]`)!;
      expect(el, name).toBeTruthy();
      expect(await pointerUpReadsSelection(el)).toBe(false);
    }
    expect(await pointerUpReadsSelection(popup)).toBe(false);
  });

  it("toast: thả chuột lên toast không đọc vùng chọn", async () => {
    render(<Toaster />);
    act(() => {
      toast("nội dung");
    });
    const text = await screen.findByText("nội dung");
    expect(text.closest(".pt-ui")).toBeTruthy();
    expect(await pointerUpReadsSelection(text)).toBe(false);
  });
});
