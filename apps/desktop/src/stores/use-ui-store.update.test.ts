import { beforeEach, describe, expect, it } from "bun:test";
import { useUIStore } from "./use-ui-store";

describe("useUIStore update state", () => {
  beforeEach(() => {
    useUIStore.setState({
      updateChecking: false,
      updateInfo: null,
      updateError: null,
      updateDownloading: false,
      updateDownloadMessage: "",
      updateProgress: null,
      dismissedUpdateVersion: null,
      toast: null,
    });
  });

  it("tracks dismissed update banner version and clears progress when download finishes", () => {
    const store = useUIStore.getState();
    store.setUpdateDownloadStatus(true, "Đang tải v0.7.0…");
    store.setUpdateDownloadProgress({ downloaded: 5_000_000, total: 10_000_000 });
    expect(useUIStore.getState().updateProgress).toEqual({
      downloaded: 5_000_000,
      total: 10_000_000,
    });

    store.setUpdateDownloadStatus(false, "Lỗi cập nhật: timeout");
    expect(useUIStore.getState().updateDownloading).toBe(false);
    expect(useUIStore.getState().updateProgress).toBeNull();

    store.dismissUpdateBanner("0.7.0");
    expect(useUIStore.getState().dismissedUpdateVersion).toBe("0.7.0");
  });

  it("clears downloading and progress state when update is applied", () => {
    const store = useUIStore.getState();
    store.setUpdateDownloadStatus(true, "Đang tải v0.7.0…");
    store.setUpdateDownloadProgress({ downloaded: 10_000_000, total: 10_000_000 });
    store.setUpdateApplied("0.7.0");

    const next = useUIStore.getState();
    expect(next.updateDownloading).toBe(false);
    expect(next.updateProgress).toBeNull();
    expect(next.updateDownloadMessage).toContain("0.7.0");
  });
});
