import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { AppSettings, AutoReplyRule, CoreEventDto } from "@/shared/types/ipc.generated";
import { useChatStore } from "./use-chat-store";
import { useUIStore } from "./use-ui-store";

type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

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
  unhideThread: (threadId: string, isGroup: boolean) => Promise<void>;
  syncMuteSnapshot: (mutedThreads: Record<string, number>) => void;
  applyMuteEvents: (events: MuteEventItem[]) => void;

  loadAutoreplyRules: () => Promise<AutoReplyRule[]>;
  saveAutoreplyRules: (rules: AutoReplyRule[]) => Promise<void>;
}

export const useSettingsStore = create<SettingsStoreState>()(
  immer((set, get) => ({
    settings: null,
    autoreplyRules: [],

    setSettings: (settings) => {
      set((state) => {
        state.settings = settings;
      });
      useChatStore.getState().setSettingsSnapshot(settings);
    },

    updateSettings: async (patch) => {
      const prev = get().settings;
      if (!prev) return false;
      const next: AppSettings = { ...prev, ...patch };
      set((state) => {
        state.settings = next;
      });
      useChatStore.getState().setSettingsSnapshot(next);
      try {
        const saved = await getIpcClient().saveSettings(next);
        set((state) => {
          state.settings = saved;
        });
        useChatStore.getState().setSettingsSnapshot(saved);
        return true;
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useChatStore.getState().setSettingsSnapshot(prev);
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
      set((state) => {
        if (state.settings) {
          state.settings.pinned_threads = pinned_threads;
        }
      });
      useChatStore.getState().setSettingsSnapshot(get().settings);
      try {
        await getIpcClient().pinThread(threadId, isGroup, !isPinned);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useChatStore.getState().setSettingsSnapshot(prev);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    unhideThread: async (threadId, isGroup) => {
      const prev = get().settings;
      if (!prev) return;
      const hidden_threads = prev.hidden_threads.filter((id) => id !== threadId);
      set((state) => {
        if (state.settings) {
          state.settings.hidden_threads = hidden_threads;
        }
      });
      useChatStore.getState().setSettingsSnapshot(get().settings);
      try {
        await getIpcClient().hideThread(threadId, isGroup, false);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useChatStore.getState().setSettingsSnapshot(prev);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    muteThread: async (threadId, isGroup, durationSec, mute, untilSec) => {
      const prev = get().settings;
      if (!prev) return;
      const muted_threads = { ...prev.muted_threads };
      if (!mute || untilSec === null) {
        delete muted_threads[threadId];
      } else {
        muted_threads[threadId] = untilSec;
      }
      const next = { ...prev, muted_threads };
      set((state) => {
        if (state.settings) {
          state.settings.muted_threads = muted_threads;
        }
      });
      useChatStore.getState().applySettingsSync(next);
      try {
        await getIpcClient().muteThread(threadId, isGroup, durationSec, mute);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useChatStore.getState().applySettingsSync(prev);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    hideThread: async (threadId, isGroup) => {
      const prev = get().settings;
      if (!prev) return;
      const hidden_threads = prev.hidden_threads.includes(threadId)
        ? prev.hidden_threads
        : [...prev.hidden_threads, threadId];
      set((state) => {
        if (state.settings) {
          state.settings.hidden_threads = hidden_threads;
        }
      });
      useChatStore.getState().setSettingsSnapshot(get().settings);
      try {
        await getIpcClient().hideThread(threadId, isGroup, true);
      } catch (err) {
        set((state) => {
          state.settings = prev;
        });
        useChatStore.getState().setSettingsSnapshot(prev);
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    syncMuteSnapshot: (mutedThreads) => {
      set((state) => {
        if (!state.settings) return;
        state.settings.muted_threads = {
          ...state.settings.muted_threads,
          ...mutedThreads,
        };
      });
      useChatStore.getState().setSettingsSnapshot(get().settings);
    },

    applyMuteEvents: (events) => {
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
      });
      useChatStore.getState().setSettingsSnapshot(get().settings);
    },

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
  })),
);
