import { describe, expect, it } from "bun:test";
import {
  attachContextMenuGuard,
  shouldAllowNativeContextMenu,
  type ContextMenuEventLike,
  type SelectionLike,
} from "./context-menu-guard";

type FakeElement = {
  tagName?: string;
  type?: string;
  disabled?: boolean;
  readOnly?: boolean;
  isContentEditable?: boolean;
  parentElement?: FakeElement | null;
  closest?: (selector: string) => FakeElement | null;
};

function makeContextMenuEvent(
  target: FakeElement | null,
  options: { defaultPrevented?: boolean; clientX?: number; clientY?: number } = {},
): ContextMenuEventLike {
  return {
    defaultPrevented: options.defaultPrevented ?? false,
    target: target as unknown as EventTarget,
    clientX: options.clientX,
    clientY: options.clientY,
  };
}

describe("shouldAllowNativeContextMenu", () => {
  it("blocks default browser menu on empty areas and generic elements", () => {
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "DIV" }))).toBe(false);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(null))).toBe(false);
  });

  it("does not interfere when a custom app context menu already handled the event", () => {
    expect(
      shouldAllowNativeContextMenu(
        makeContextMenuEvent({ tagName: "DIV" }, { defaultPrevented: true }),
      ),
    ).toBe(true);
  });

  it("allows native context menu on editable text inputs and textareas", () => {
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT" }))).toBe(true);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "text" })),
    ).toBe(true);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "search" })),
    ).toBe(true);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "email" })),
    ).toBe(true);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type: "password" })),
    ).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "TEXTAREA" }))).toBe(true);
  });

  it("blocks native context menu on disabled or readOnly inputs and textareas", () => {
    expect(
      shouldAllowNativeContextMenu(
        makeContextMenuEvent({ tagName: "INPUT", type: "text", disabled: true }),
      ),
    ).toBe(false);
    expect(
      shouldAllowNativeContextMenu(
        makeContextMenuEvent({ tagName: "INPUT", type: "text", readOnly: true }),
      ),
    ).toBe(false);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "TEXTAREA", disabled: true })),
    ).toBe(false);
    expect(
      shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "TEXTAREA", readOnly: true })),
    ).toBe(false);
  });

  it("blocks native context menu on all non-text input types", () => {
    const nonTextTypes = [
      "button",
      "checkbox",
      "color",
      "file",
      "hidden",
      "image",
      "radio",
      "range",
      "reset",
      "submit",
    ];
    for (const type of nonTextTypes) {
      expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "INPUT", type }))).toBe(
        false,
      );
    }
  });

  it("respects contenteditable true, plaintext-only, and nested false", () => {
    const editableParent: FakeElement = { tagName: "DIV", isContentEditable: true };
    const childSpan: FakeElement = {
      tagName: "SPAN",
      closest: (selector: string) =>
        selector.includes('contenteditable="true"') ? editableParent : null,
    };
    const plaintextSpan: FakeElement = {
      tagName: "SPAN",
      closest: (selector: string) =>
        selector.includes('contenteditable="plaintext-only"') ? { tagName: "DIV" } : null,
    };
    const nonEditableInsideEditable: FakeElement = {
      tagName: "SPAN",
      isContentEditable: false,
      closest: () => editableParent,
    };

    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(childSpan))).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(plaintextSpan))).toBe(true);
    expect(shouldAllowNativeContextMenu(makeContextMenuEvent(nonEditableInsideEditable))).toBe(
      false,
    );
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

  it("allows native context menu only when right-clicking within a non-whitespace selection", () => {
    const selection: SelectionLike = {
      isCollapsed: false,
      rangeCount: 1,
      toString: () => "selected message text",
      getRangeAt: () => ({
        getClientRects: () => [{ left: 100, right: 200, top: 50, bottom: 70 }],
      }),
    };

    expect(
      shouldAllowNativeContextMenu(
        makeContextMenuEvent({ tagName: "P" }, { clientX: 150, clientY: 60 }),
        selection,
      ),
    ).toBe(true);

    // Right-clicking an unrelated empty area while text is selected elsewhere must still block.
    expect(
      shouldAllowNativeContextMenu(
        makeContextMenuEvent({ tagName: "DIV" }, { clientX: 20, clientY: 20 }),
        selection,
      ),
    ).toBe(false);

    expect(shouldAllowNativeContextMenu(makeContextMenuEvent({ tagName: "P" }), "   \n\t  ")).toBe(
      false,
    );
  });
});

describe("attachContextMenuGuard", () => {
  it("skips listener registration in dev mode so DevTools inspect remains available", () => {
    let added = false;
    let removed = false;
    const fakeWindow = {
      addEventListener: () => {
        added = true;
      },
      removeEventListener: () => {
        removed = true;
      },
      getSelection: () => null,
    };

    const cleanup = attachContextMenuGuard(fakeWindow, true);
    expect(cleanup).toBeUndefined();
    expect(added).toBe(false);
    expect(removed).toBe(false);
  });

  it("prevents default on non-editable targets in production and removes listener on cleanup", () => {
    const listeners = new Map<string, (e: MouseEvent) => void>();
    let removed = false;
    const fakeWindow = {
      addEventListener: (type: string, cb: EventListenerOrEventListenerObject) => {
        listeners.set(type, cb as (e: MouseEvent) => void);
      },
      removeEventListener: (type: string, cb: EventListenerOrEventListenerObject) => {
        if (listeners.get(type) === cb) {
          removed = true;
        }
      },
      getSelection: () => null,
    };

    const cleanup = attachContextMenuGuard(fakeWindow, false);
    const listener = listeners.get("contextmenu");
    expect(listener).toBeDefined();

    let prevented = false;
    listener?.({
      defaultPrevented: false,
      target: { tagName: "DIV" } as unknown as EventTarget,
      preventDefault: () => {
        prevented = true;
      },
    } as unknown as MouseEvent);
    expect(prevented).toBe(true);

    cleanup?.();
    expect(removed).toBe(true);
  });
});
