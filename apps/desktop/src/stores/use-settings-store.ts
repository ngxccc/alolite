import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { getIpcClient } from "@/shared/api/ipc-client";
import type {
  AppSettings,
  AutoReplyRule,
  CoreEventDto,
  ImportSummaryDto,
} from "@/shared/types/ipc.generated";
import { useUIStore } from "./use-ui-store";

type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

function formatIpcError(err: unknown): string {
  if (err && typeof err === "object" && "message" in err && typeof err.message === "string") {
    return err.message;
  }
  return err instanceof Error ? err.message : String(err);
}

export interface SettingsStoreState {
  settings: AppSettings | null;
  autoreplyRules: AutoReplyRule[];

  setSettings: (settings: AppSettings | null) => void;
  updateSettings: (patch: Partial<AppSettings>) => Promise<boolean>;
  togglePinThread: (threadId: string, isGroup: boolean) => Promise<void>;
  muteThread: (
    threadId: string,
    isGroup: boolean,
    durationSec: number,
    mute: boolean,
    untilMs: number | null,
  ) => Promise<void>;
  hideThread: (threadId: string, isGroup: boolean) => Promise<void>;
  syncMuteSnapshot: (mutedThreads: Record<string, number>) => void;
  applyMuteEvents: (events: MuteEventItem[]) => void;

  loadAutoreplyRules: () => Promise<AutoReplyRule[]>;
  saveAutoreplyRules: (rules: AutoReplyRule[]) => Promise<void>;
  exportCustomStickersTemplate: () => Promise<string>;
  spawnMultiProfile: (profileName: string) => Promise<void>;
  pickDirectory: (title: string) => Promise<string | null>;
  pickFilePath: (title: string) => Promise<string | null>;
  openPathInOs: (path: string) => Promise<void>;
  importLocalHistory: (path: string) => Promise<ImportSummaryDto>;
  autoDetectImportHistory: () => Promise<ImportSummaryDto>;
}

export const useSettingsStore = create<SettingsStoreState>()(
  immer((set, get) => ({
    settings: null,
    autoreplyRules: [],

    setSettings: (settings) =>
      set((state) => {
        state.settings = settings;
      }),

    updateSettings: async (patch) => {
      const prev = get().settings;
      if (!prev) return false;
      const next: AppSettings = { ...prev, ...patch };
      set((state) => {
        state.settings = next;
      });
      try {
        const saved = await getIpcClient().saveSettings(next);
        set((state) => {
          state.settings = saved;
        });
        return true;
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useUIStore.getState().showToast(formatIpcError(err), "error");
        return false;
      }
    },

    togglePinThread: async (threadId, isGroup) => {
      const prev = get().settings;
      if (!prev) return;
      const isPinned = prev.pinned_threads.includes(threadId);
      const pinned_threads = isPinned
        ? prev.pinned_threads.filter((id) => id !== threadId)
        : [...prev.pinned_threads, threadId];
      if (!(await get().updateSettings({ pinned_threads }))) return;
      try {
        await getIpcClient().pinThread(threadId, isGroup, !isPinned);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        void getIpcClient()
          .saveSettings(prev)
          .catch(() => undefined);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    muteThread: async (threadId, isGroup, durationSec, mute, untilMs) => {
      const prev = get().settings;
      if (!prev) return;
      const muted_threads = { ...prev.muted_threads };
      if (!mute || untilMs === null) {
        delete muted_threads[threadId];
      } else {
        muted_threads[threadId] = untilMs;
      }
      if (!(await get().updateSettings({ muted_threads }))) return;
      try {
        await getIpcClient().muteThread(threadId, isGroup, durationSec, mute);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        void getIpcClient()
          .saveSettings(prev)
          .catch(() => undefined);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    hideThread: async (threadId, isGroup) => {
      const prev = get().settings;
      if (!prev) return;
      const hidden_threads = prev.hidden_threads.includes(threadId)
        ? prev.hidden_threads
        : [...prev.hidden_threads, threadId];
      if (!(await get().updateSettings({ hidden_threads }))) return;
      try {
        await getIpcClient().hideThread(threadId, isGroup, true);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        void getIpcClient()
          .saveSettings(prev)
          .catch(() => undefined);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    syncMuteSnapshot: (mutedThreads) =>
      set((state) => {
        if (!state.settings) return;
        state.settings.muted_threads = {
          ...state.settings.muted_threads,
          ...mutedThreads,
        };
      }),

    applyMuteEvents: (events) =>
      set((state) => {
        if (!state.settings) return;
        for (const ev of events) {
          if (ev.muted) {
            if (ev.settings_until != null) {
              state.settings.muted_threads[ev.thread_id] = ev.settings_until;
            }
          } else {
            delete state.settings.muted_threads[ev.thread_id];
          }
        }
      }),

    loadAutoreplyRules: async () => {
      const client = getIpcClient();
      if (!client.isTauriRuntime()) return [];
      try {
        const rules = await client.getAutoreplyRules();
        set((state) => {
          state.autoreplyRules = rules;
        });
        return rules;
      } catch (err) {
        useUIStore.getState().showToast(formatIpcError(err), "error");
        return [];
      }
    },

    saveAutoreplyRules: async (rules) => {
      try {
        await getIpcClient().saveAutoreplyRules(rules);
        set((state) => {
          state.autoreplyRules = rules;
        });
      } catch (err) {
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    exportCustomStickersTemplate: () => getIpcClient().exportCustomStickersTemplate(),

    spawnMultiProfile: (profileName) => getIpcClient().spawnMultiProfile(profileName),

    pickDirectory: (title) => getIpcClient().pickFile({ directory: true, title }),

    pickFilePath: (title) => getIpcClient().pickFile({ title }),

    openPathInOs: (path) => getIpcClient().openPathInOs(path),

    importLocalHistory: (path) => getIpcClient().importLocalHistory(path),

    autoDetectImportHistory: () => getIpcClient().autoDetectImportHistory(),
  })),
);
