import { EditorView } from "@codemirror/view";
import { act } from "@testing-library/react";

/**
 * CodeMirror measures layout with Range; happy-dom does no layout, so the measuring functions must return empty boxes.
 * happy-dom also fires `selectionchange` while CodeMirror is in the middle of an update (CodeMirror reports "update in progress"), and
 * fires it again after every time CodeMirror sets the DOM selection (an endless loop when deferred to a later task). Real browsers do not do this.
 * Tests drive the box through transactions and keys and do not need this event, so it is dropped. Call in `beforeAll`.
 */
export function stubRangeLayout() {
  const dispatch = document.dispatchEvent.bind(document);
  document.dispatchEvent = (event: Event) => (event.type === "selectionchange" ? true : dispatch(event));
  const rect = { x: 0, y: 0, width: 0, height: 0, top: 0, right: 0, bottom: 0, left: 0, toJSON: () => ({}) } as DOMRect;
  Range.prototype.getBoundingClientRect = () => rect;
  Range.prototype.getClientRects = () =>
    ({ length: 0, item: () => null, [Symbol.iterator]: [][Symbol.iterator] }) as unknown as DOMRectList;
}

export const editorView = () => EditorView.findFromDOM(document.querySelector(".cm-editor") as HTMLElement)!;
export const editorText = () => editorView().state.doc.toString();
/** Replace all text in the box as if the user typed it: a user transaction, so the box reports `onChange`. */
export const typeInEditor = (value: string) =>
  act(() => editorView().dispatch({ changes: { from: 0, to: editorView().state.doc.length, insert: value } }));
export const moveCursor = (anchor: number) => act(() => editorView().dispatch({ selection: { anchor } }));
