import { describe, expect, it } from "bun:test";
import type { CoreEventDto } from "@/shared/types/ipc.generated";
import { BootstrapEventBuffer, MAX_BOOTSTRAP_BUFFER_SIZE } from "./bootstrap-buffer";

function statusEvent(message: string): CoreEventDto {
  return {
    type: "StatusUpdate",
    payload: { message, code: null },
  };
}

describe("BootstrapEventBuffer", () => {
  it("buffers events before hydration and drains them in FIFO order after hydrate", () => {
    const buffer = new BootstrapEventBuffer();
    const order: string[] = [];

    buffer.push(statusEvent("ev-1"), (ev) => {
      if (ev.type === "StatusUpdate") order.push(ev.payload.message);
    });
    buffer.push(statusEvent("ev-2"), (ev) => {
      if (ev.type === "StatusUpdate") order.push(ev.payload.message);
    });

    expect(buffer.isHydrated).toBe(false);
    expect(buffer.pendingCount).toBe(2);
    expect(order).toEqual([]);

    buffer.hydrateAndDrain(
      () => order.push("hydrate"),
      (ev) => {
        if (ev.type === "StatusUpdate") order.push(ev.payload.message);
      },
    );

    expect(buffer.isHydrated).toBe(true);
    expect(buffer.pendingCount).toBe(0);
    expect(order).toEqual(["hydrate", "ev-1", "ev-2"]);

    // Subsequent live events bypass the buffer and dispatch immediately.
    buffer.push(statusEvent("ev-3"), (ev) => {
      if (ev.type === "StatusUpdate") order.push(ev.payload.message);
    });
    expect(buffer.pendingCount).toBe(0);
    expect(order).toEqual(["hydrate", "ev-1", "ev-2", "ev-3"]);
  });

  it("caps buffered events at 512 and drops oldest with warning callback", () => {
    const dropped: string[] = [];
    const buffer = new BootstrapEventBuffer(MAX_BOOTSTRAP_BUFFER_SIZE, (ev) => {
      if (ev.type === "StatusUpdate") dropped.push(ev.payload.message);
    });

    const dispatched: string[] = [];
    const dispatch = (ev: CoreEventDto) => {
      if (ev.type === "StatusUpdate") dispatched.push(ev.payload.message);
    };

    for (let i = 0; i < MAX_BOOTSTRAP_BUFFER_SIZE + 3; i += 1) {
      buffer.push(statusEvent(`ev-${i}`), dispatch);
    }

    expect(MAX_BOOTSTRAP_BUFFER_SIZE).toBe(512);
    expect(buffer.pendingCount).toBe(512);
    expect(dropped).toEqual(["ev-0", "ev-1", "ev-2"]);
    expect(dispatched).toEqual([]);

    let hydrated = false;
    buffer.hydrateAndDrain(() => {
      hydrated = true;
    }, dispatch);
    expect(hydrated).toBe(true);
    expect(dispatched.length).toBe(512);
    expect(dispatched[0]).toBe("ev-3");
    expect(dispatched[511]).toBe("ev-514");
  });
});
