import type { CoreEventDto } from "@/shared/types/ipc.generated";

export const MAX_BOOTSTRAP_BUFFER_SIZE = 512;

/**
 * Buffers items arriving after listeners register but before hydration completes,
 * then drains them in FIFO order so startup events are neither dropped nor applied
 * against unhydrated store state.
 */
export class BootstrapEventBuffer<T = CoreEventDto> {
  private hydrated = false;
  private readonly queue: T[] = [];
  private readonly maxSize: number;
  private readonly onDropOldest?: (dropped: T) => void;

  constructor(maxSize: number = MAX_BOOTSTRAP_BUFFER_SIZE, onDropOldest?: (dropped: T) => void) {
    this.maxSize = Math.max(1, maxSize);
    this.onDropOldest = onDropOldest;
  }

  get isHydrated(): boolean {
    return this.hydrated;
  }

  get pendingCount(): number {
    return this.queue.length;
  }

  push(item: T, dispatch: (ev: T) => void): void {
    if (this.hydrated) {
      dispatch(item);
      return;
    }
    if (this.queue.length >= this.maxSize) {
      const dropped = this.queue.shift();
      if (dropped !== undefined) {
        this.onDropOldest?.(dropped);
      }
    }
    this.queue.push(item);
  }

  hydrateAndDrain(hydrate: () => void, dispatch: (ev: T) => void): void {
    hydrate();
    this.hydrated = true;
    while (this.queue.length > 0) {
      const next = this.queue.shift();
      if (next !== undefined) {
        dispatch(next);
      }
    }
  }
}
