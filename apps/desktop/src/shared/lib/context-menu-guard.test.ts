import { describe, expect, it } from "bun:test";
import { shouldAllowNativeContextMenu } from "./context-menu-guard";

type FakeElement = {
  tagName?: string;
  type?: string;
  isContentEditable?: boolean;
  parentElement?: FakeElement | null;
  closest?: (selector: string) => FakeElement | null;
};

function makeContextMenuEvent(
  target: FakeElement | null,
  defaultPrevented = false,
): Pick<MouseEvent, "defaultPrevented" | "target"> {
  return {
    defaultPrevented,
    target: target as unknown as EventTarget,
  };
}

describe("shouldAllowNativeContextMenu", () => {
  it("blocks default browser menu on empty areas and generic elements", () => {
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "DIV" }))).toBe(false);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(null))).toBe(false);
  });

  it("does not interfere when a custom app context menu already handled the event", () => {
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "DIV" }, true))).toBe(true);
  });

  it("allows native context menu on text inputs and textareas", () => {
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "text" })),
    ).toBe(true);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "search" })),
    ).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "TEXTAREA" }))).toBe(true);
  });

  it("blocks native context menu on non-text inputs like checkboxes or buttons", () => {
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "checkbox" })),
    ).toBe(false);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "button" })),
    ).toBe(false);
  });

  it("allows native context menu inside contenteditable elements", () => {
    const editableParent: FakeElement = { tagName: "DIV", isContentEditable: true };
    const childSpan: FakeElement = {
      tagName: "SPAN",
      closest: (selector: string) => (selector.includes("contenteditable") ? editableParent : null),
    };

    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(childSpan))).toBe(true);
  });

  it("resolves WebView2 Text node targets via parentElement", () => {
    const textInsideInput: FakeElement = {
      parentElement: { tagName: "INPUT", type: "text" },
    };
    const textInsideDiv: FakeElement = {
      parentElement: { tagName: "DIV" },
    };

    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(textInsideInput))).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(textInsideDiv))).toBe(false);
  });

  it("allows native context menu when non-whitespace text is selected", () => {
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "P" }), "selected message text"),
    ).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "P" }), "   \n\t  ")).toBe(
      false,
    );
  });
});
