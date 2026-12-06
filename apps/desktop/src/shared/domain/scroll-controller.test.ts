import { describe, expect, it } from "bun:test";
import { ChatScrollController, type ScrollViewportPort } from "./scroll-controller";

class FakeViewport implements ScrollViewportPort {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
  scrollToBottomCalls: boolean[] = [];

  constructor(scrollHeight = 7500, scrollTop = 7100, clientHeight = 400) {
    this.scrollHeight = scrollHeight;
    this.scrollTop = scrollTop;
    this.clientHeight = clientHeight;
  }

  scrollToBottom(smooth: boolean): void {
    this.scrollToBottomCalls.push(smooth);
    this.scrollTop = this.scrollHeight;
  }

  setScrollTop(top: number): void {
    this.scrollTop = top;
  }
}

describe("ChatScrollController", () => {
  it("prevents ResizeObserver and near-bottom scroll events from yanking back to bottom during a jump", () => {
    const controller = new ChatScrollController();
    const viewport = new FakeViewport(7500, 7100, 400);

    controller.applyLayoutSnapshot(
      {
        threadId: "t-1",
        visibleMessages: [{ id: "m-1" }, { id: "m-150" }],
        firstKey: "m-1",
        lastKey: "m-150",
        lastMessageIsOutgoing: false,
        quoteHighlightActive: false,
        keyOf: (m) => m.id,
      },
      viewport,
    );
    expect(controller.getIsAtBottom()).toBe(true);

    controller.beginJump();
    expect(controller.getIsAtBottom()).toBe(false);

    // Simulate first smooth-scroll frame still within 80px of bottom
    viewport.scrollTop = 7080;
    const scrollState = controller.onViewportScroll(viewport);
    expect(scrollState.isAtBottom).toBe(false);

    // Simulate renderLimit expansion + ResizeObserver firing after jump starts
    viewport.scrollHeight = 10000;
    viewport.scrollTop = 500;
    controller.onContentResize(viewport);
    expect(viewport.scrollTop).toBe(500);

    controller.endJump(viewport);
    expect(controller.getIsAtBottom()).toBe(false);
  });

  it("resumes bottom stickiness on resize once scrollToBottom is triggered", () => {
    const controller = new ChatScrollController();
    const viewport = new FakeViewport(2000, 500, 400);

    controller.beginJump();
    controller.scrollToBottom(viewport, true);
    expect(controller.getIsAtBottom()).toBe(true);
    expect(controller.isJumpLocked()).toBe(false);

    viewport.scrollHeight = 2300;
    controller.onContentResize(viewport);
    expect(viewport.scrollTop).toBe(2300);
  });
});
