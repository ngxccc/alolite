import type { CoreEventDto } from "@/shared/types/ipc.generated";

export const MAX_BOOTSTRAP_BUFFER_SIZE = 512;

/**
 * Buffers live `CoreEventDto`s arriving after `onCoreEvent(...)` registers but before
 * `bootstrapStores(snapshot)` finishes hydrating, then drains them in FIFO order so
 * startup events are neither dropped nor applied against unhydrated store state.
 */
export class BootstrapEventBuffer {
  private hydrated = false;
  private readonly queue: CoreEventDto[] = [];
  private readonly maxSize: number;
  private readonly onDropOldest?: (dropped: CoreEventDto) => void;

  constructor(
    maxSize: number = MAX_BOOTSTRAP_BUFFER_SIZE,
    onDropOldest?: (dropped: CoreEventDto) => void,
  ) {
    this.maxSize = Math.max(1, maxSize);
    this.onDropOldest = onDropOldest;
  }

  get isHydrated(): boolean {
    return this.hydrated;
  }

  get pendingCount(): number {
    return this.queue.length;
  }

  push(event: CoreEventDto, dispatch: (ev: CoreEventDto) => void): void {
    if (this.hydrated) {
      dispatch(event);
      return;
    }
    if (this.queue.length >= this.maxSize) {
      const dropped = this.queue.shift();
      if (dropped) {
        this.onDropOldest?.(dropped);
      }
    }
    this.queue.push(event);
  }

  hydrateAndDrain(hydrate: () => void, dispatch: (ev: CoreEventDto) => void): void {
    hydrate();
    this.hydrated = true;
    while (this.queue.length > 0) {
      const next = this.queue.shift();
      if (next) {
        dispatch(next);
      }
    }
  }
}
