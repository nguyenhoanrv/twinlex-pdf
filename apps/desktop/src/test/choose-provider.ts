import { fireEvent, screen, waitFor } from "@testing-library/react";
import { expect } from "vitest";

/** A whole mouse click: the pickers open and select on the press, not on `click` alone. */
export function press(el: Element) {
  fireEvent.pointerDown(el, { pointerType: "mouse" });
  fireEvent.mouseDown(el);
  fireEvent.pointerUp(el, { pointerType: "mouse" });
  fireEvent.mouseUp(el);
  fireEvent.click(el);
}

/** Opens the provider list by clicking its field. */
export async function openProviders(): Promise<HTMLElement[]> {
  press(await screen.findByRole("combobox", { name: "Nhà cung cấp" }));
  return screen.findAllByRole("option");
}

export async function chooseProvider(label: string) {
  await openProviders();
  press(screen.getByRole("option", { name: label }));
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
}
