import type { SettingsStoreState } from "./types";
export type { SetSettingsOptions, SettingsStoreState } from "./types";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { ThreadPresentationSettings } from "@/shared/domain/threads";
import type { AppSettings } from "@/shared/types/ipc.generated";
import { useChatStore } from "./use-chat-store";
import { useUIStore } from "./use-ui-store";

function shallowEqualStringArray(a: readonly string[], b: readonly string[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function shallowEqualNumberRecord(
  a: Readonly<Record<string, number | undefined>>,
  b: Readonly<Record<string, number | undefined>>,
): boolean {
  if (a === b) return true;
  const keysA = Object.keys(a);
  const keysB = Object.keys(b);
  if (keysA.length !== keysB.length) return false;
  for (const key of keysA) {
    if (!Object.hasOwn(b, key) || a[key] !== b[key]) return false;
  }
  return true;
}

function extractThreadSettings(settings: AppSettings | null): ThreadPresentationSettings | null {
  if (!settings) return null;
  return {
    pinned_threads: settings.pinned_threads,
    hidden_threads: settings.hidden_threads,
    archived_threads: settings.archived_threads,
    muted_threads: settings.muted_threads,
    preserve_recalled_messages: settings.preserve_recalled_messages,
  };
}

function threadPresentationChanged(prev: AppSettings | null, next: AppSettings | null): boolean {
  if (prev === next) return false;
  if (!prev || !next) return true;
  return (
    !shallowEqualStringArray(prev.pinned_threads, next.pinned_threads) ||
    !shallowEqualStringArray(prev.hidden_threads, next.hidden_threads) ||
    !shallowEqualStringArray(prev.archived_threads, next.archived_threads) ||
    !shallowEqualNumberRecord(prev.muted_threads, next.muted_threads) ||
    prev.preserve_recalled_messages !== next.preserve_recalled_messages
  );
}

let sessionEpoch = 0;
let nextMutationRev = 0;
const inFlightByScope = new Map<string, number>();
// Confirmed pre-optimistic value per active scope so double failures revert to the last confirmed value
// and full-struct saveSettings payloads do not persist unconfirmed thread flags.
const baselineByScope = new Map<string, unknown>();
let saveSettingsTail: Promise<void> = Promise.resolve();

type ThreadListScopeField = "pinned_threads" | "hidden_threads" | "archived_threads";

const THREAD_LIST_SCOPES: readonly { prefix: string; field: ThreadListScopeField }[] = [
  { prefix: "pin:", field: "pinned_threads" },
  { prefix: "hide:", field: "hidden_threads" },
  { prefix: "archive:", field: "archived_threads" },
];

function applyMembership(list: string[], threadId: string, shouldInclude: boolean): string[] {
  const present = list.includes(threadId);
  if (shouldInclude && !present) {
    list.push(threadId);
    return list;
  }
  if (!shouldInclude && present) {
    return list.filter((id) => id !== threadId);
  }
  return list;
}

function mergePreservingInFlightScopes(current: AppSettings, incoming: AppSettings): AppSettings {
  if (inFlightByScope.size === 0) return incoming;

  const merged: AppSettings = { ...incoming };
  const mergedRec = merged as unknown as Record<string, unknown>;
  const currentRec = current as unknown as Record<string, unknown>;
  const copiedLists = new Set<ThreadListScopeField>();
  let mutedCopied = false;

  for (const scope of inFlightByScope.keys()) {
    if (scope.startsWith("patch:")) {
      const key = scope.slice(6);
      mergedRec[key] = currentRec[key];
      continue;
    }
    const listSpec = THREAD_LIST_SCOPES.find((spec) => scope.startsWith(spec.prefix));
    if (listSpec) {
      const threadId = scope.slice(listSpec.prefix.length);
      if (!copiedLists.has(listSpec.field)) {
        merged[listSpec.field] = [...merged[listSpec.field]];
        copiedLists.add(listSpec.field);
      }
      merged[listSpec.field] = applyMembership(
        merged[listSpec.field],
        threadId,
        current[listSpec.field].includes(threadId),
      );
      continue;
    }
    if (scope.startsWith("mute:")) {
      const threadId = scope.slice(5);
      if (!mutedCopied) {
        merged.muted_threads = { ...merged.muted_threads };
        mutedCopied = true;
      }
      if (Object.hasOwn(current.muted_threads, threadId)) {
        const val = current.muted_threads[threadId];
        if (val !== undefined) merged.muted_threads[threadId] = val;
      } else {
        delete merged.muted_threads[threadId];
      }
    }
  }

  return merged;
}

function stripUnconfirmedThreadFlags(settings: AppSettings): AppSettings {
  if (inFlightByScope.size === 0) return settings;
  const next: AppSettings = { ...settings };
  const copiedLists = new Set<ThreadListScopeField>();
  let mutedCopied = false;

  for (const scope of inFlightByScope.keys()) {
    const listSpec = THREAD_LIST_SCOPES.find((spec) => scope.startsWith(spec.prefix));
    if (listSpec) {
      const threadId = scope.slice(listSpec.prefix.length);
      if (!copiedLists.has(listSpec.field)) {
        next[listSpec.field] = [...next[listSpec.field]];
        copiedLists.add(listSpec.field);
      }
      next[listSpec.field] = applyMembership(
        next[listSpec.field],
        threadId,
        baselineByScope.get(scope) === true,
      );
      continue;
    }
    if (scope.startsWith("mute:")) {
      const threadId = scope.slice(5);
      const prevUntil = baselineByScope.get(scope) as number | undefined;
      if (!mutedCopied) {
        next.muted_threads = { ...next.muted_threads };
        mutedCopied = true;
      }
      if (prevUntil !== undefined) next.muted_threads[threadId] = prevUntil;
      else delete next.muted_threads[threadId];
    }
  }

  return copiedLists.size > 0 || mutedCopied ? next : settings;
}

export const useSettingsStore = create<SettingsStoreState>()(
  immer((set, get) => {
    const commitSettings = (next: AppSettings | null, forceProject = false): void => {
      const prev = get().settings;
      set((state) => {
        state.settings = next;
      });
      if (forceProject || threadPresentationChanged(prev, next)) {
        useChatStore.getState().applyThreadSettings(extractThreadSettings(next));
      }
    };

    const runScopedMutation = async (
      scopeKey: string,
      baseline: unknown,
      apply: (current: AppSettings) => {
        next: AppSettings;
        rollback: (latest: AppSettings, confirmedBaseline: unknown) => AppSettings;
      },
      persist: (optimistic: AppSettings) => Promise<void>,
    ): Promise<boolean> => {
      const current = get().settings;
      if (!current) return false;
      const epoch = sessionEpoch;
      const rev = ++nextMutationRev;
      if (!inFlightByScope.has(scopeKey)) {
        baselineByScope.set(scopeKey, baseline);
      }
      inFlightByScope.set(scopeKey, rev);

      const { next, rollback } = apply(current);
      commitSettings(next);

      try {
        await persist(next);
        return true;
      } catch (err) {
        if (epoch === sessionEpoch) {
          if (inFlightByScope.get(scopeKey) === rev) {
            const latest = get().settings;
            if (latest) {
              commitSettings(rollback(latest, baselineByScope.get(scopeKey)));
            }
          }
          useUIStore.getState().showToast(formatIpcError(err), "error");
        }
        return false;
      } finally {
        if (epoch === sessionEpoch && inFlightByScope.get(scopeKey) === rev) {
          inFlightByScope.delete(scopeKey);
          baselineByScope.delete(scopeKey);
        }
      }
    };

    return {
      settings: null,
      autoreplyRules: [],

      setSettings: (settings, options) => {
        if (options?.authoritative) {
          sessionEpoch += 1;
          inFlightByScope.clear();
          baselineByScope.clear();
          commitSettings(settings, true);
          return;
        }
        const current = get().settings;
        const next =
          settings && current ? mergePreservingInFlightScopes(current, settings) : settings;
        commitSettings(next, current === null && next !== null);
      },

      updateSettings: async (patch) => {
        const current = get().settings;
        if (!current) return false;
        const patchKeys = Object.keys(patch) as (keyof AppSettings)[];
        if (patchKeys.length === 0) return true;

        const epoch = sessionEpoch;
        const rev = ++nextMutationRev;
        for (const key of patchKeys) {
          const scope = `patch:${String(key)}`;
          if (!inFlightByScope.has(scope)) {
            baselineByScope.set(scope, current[key]);
          }
          inFlightByScope.set(scope, rev);
        }

        const optimistic: AppSettings = { ...current, ...patch };
        commitSettings(optimistic);

        // Serialize full-struct saveSettings IPC calls so concurrent patches do not overwrite each other on Rust.
        const runPersist = async (): Promise<boolean> => {
          if (epoch !== sessionEpoch) return true;
          const latestBeforeSave = stripUnconfirmedThreadFlags(get().settings ?? optimistic);
          const payload: AppSettings = { ...latestBeforeSave, ...patch };
          try {
            const saved = await getIpcClient().saveSettings(payload);
            if (epoch !== sessionEpoch) return true;

            const activePatchKeys: (keyof AppSettings)[] = [];
            for (const key of patchKeys) {
              const scope = `patch:${String(key)}`;
              if (inFlightByScope.get(scope) === rev) {
                inFlightByScope.delete(scope);
                baselineByScope.delete(scope);
                activePatchKeys.push(key);
              }
            }

            if (inFlightByScope.size === 0) {
              commitSettings(saved);
            } else if (activePatchKeys.length > 0) {
              const latest = get().settings;
              if (latest) {
                const merged = { ...latest } as Record<string, unknown>;
                const savedRec = saved as Record<string, unknown>;
                for (const key of activePatchKeys) {
                  merged[key] = savedRec[key];
                }
                commitSettings(merged as unknown as AppSettings);
              }
            }
            return true;
          } catch (err) {
            if (epoch === sessionEpoch) {
              const keysToRevert: (keyof AppSettings)[] = [];
              const baselinesToRestore = new Map<keyof AppSettings, unknown>();
              for (const key of patchKeys) {
                const scope = `patch:${String(key)}`;
                if (inFlightByScope.get(scope) === rev) {
                  baselinesToRestore.set(key, baselineByScope.get(scope));
                  inFlightByScope.delete(scope);
                  baselineByScope.delete(scope);
                  keysToRevert.push(key);
                }
              }
              const latest = get().settings;
              if (latest && keysToRevert.length > 0) {
                const reverted = { ...latest } as Record<string, unknown>;
                for (const key of keysToRevert) {
                  reverted[key] = baselinesToRestore.get(key);
                }
                commitSettings(reverted as unknown as AppSettings);
              }
              useUIStore.getState().showToast(formatIpcError(err), "error");
            }
            return false;
          }
        };

        const resultPromise = saveSettingsTail.then(runPersist, runPersist);
        saveSettingsTail = resultPromise.then(
          () => undefined,
          () => undefined,
        );
        return resultPromise;
      },

      togglePinThread: async (threadId, isGroup) => {
        const current = get().settings;
        if (!current) return;
        const wasPinned = current.pinned_threads.includes(threadId);
        await runScopedMutation(
          `pin:${threadId}`,
          wasPinned,
          (settings) => ({
            next: {
              ...settings,
              pinned_threads: wasPinned
                ? settings.pinned_threads.filter((id) => id !== threadId)
                : [...settings.pinned_threads, threadId],
            },
            rollback: (latest, confirmedBaseline) => {
              const shouldBePinned = confirmedBaseline === true;
              return {
                ...latest,
                pinned_threads: shouldBePinned
                  ? latest.pinned_threads.includes(threadId)
                    ? latest.pinned_threads
                    : [...latest.pinned_threads, threadId]
                  : latest.pinned_threads.filter((id) => id !== threadId),
              };
            },
          }),
          () => getIpcClient().pinThread(threadId, isGroup, !wasPinned),
        );
      },

      toggleArchiveThread: async (threadId, isGroup) => {
        const current = get().settings;
        if (!current) return;
        const wasArchived = current.archived_threads.includes(threadId);
        await runScopedMutation(
          `archive:${threadId}`,
          wasArchived,
          (settings) => ({
            next: {
              ...settings,
              archived_threads: wasArchived
                ? settings.archived_threads.filter((id) => id !== threadId)
                : [...settings.archived_threads, threadId],
            },
            rollback: (latest, confirmedBaseline) => {
              const shouldBeArchived = confirmedBaseline === true;
              return {
                ...latest,
                archived_threads: shouldBeArchived
                  ? latest.archived_threads.includes(threadId)
                    ? latest.archived_threads
                    : [...latest.archived_threads, threadId]
                  : latest.archived_threads.filter((id) => id !== threadId),
              };
            },
          }),
          () => getIpcClient().archiveThread(threadId, isGroup, !wasArchived),
        );
      },

      unhideThread: async (threadId, isGroup) => {
        const current = get().settings;
        if (!current) return;
        const wasHidden = current.hidden_threads.includes(threadId);
        await runScopedMutation(
          `hide:${threadId}`,
          wasHidden,
          (settings) => ({
            next: {
              ...settings,
              hidden_threads: settings.hidden_threads.filter((id) => id !== threadId),
            },
            rollback: (latest, confirmedBaseline) => {
              const shouldBeHidden = confirmedBaseline === true;
              return {
                ...latest,
                hidden_threads: shouldBeHidden
                  ? latest.hidden_threads.includes(threadId)
                    ? latest.hidden_threads
                    : [...latest.hidden_threads, threadId]
                  : latest.hidden_threads.filter((id) => id !== threadId),
              };
            },
          }),
          () => getIpcClient().hideThread(threadId, isGroup, false),
        );
      },

      muteThread: async (threadId, isGroup, durationSec, mute, untilSec) => {
        const current = get().settings;
        if (!current) return;
        const prevUntil = Object.hasOwn(current.muted_threads, threadId)
          ? current.muted_threads[threadId]
          : undefined;
        await runScopedMutation(
          `mute:${threadId}`,
          prevUntil,
          (settings) => {
            const muted_threads = { ...settings.muted_threads };
            if (!mute || untilSec === null) {
              delete muted_threads[threadId];
            } else {
              muted_threads[threadId] = untilSec;
            }
            return {
              next: { ...settings, muted_threads },
              rollback: (latest, confirmedBaseline) => {
                const reverted = { ...latest.muted_threads };
                const baseUntil = confirmedBaseline as number | undefined;
                if (baseUntil !== undefined) {
                  reverted[threadId] = baseUntil;
                } else {
                  delete reverted[threadId];
                }
                return { ...latest, muted_threads: reverted };
              },
            };
          },
          () => getIpcClient().muteThread(threadId, isGroup, durationSec, mute),
        );
      },

      hideThread: async (threadId, isGroup) => {
        const current = get().settings;
        if (!current) return;
        const wasHidden = current.hidden_threads.includes(threadId);
        await runScopedMutation(
          `hide:${threadId}`,
          wasHidden,
          (settings) => ({
            next: {
              ...settings,
              hidden_threads: settings.hidden_threads.includes(threadId)
                ? settings.hidden_threads
                : [...settings.hidden_threads, threadId],
            },
            rollback: (latest, confirmedBaseline) => {
              const shouldBeHidden = confirmedBaseline === true;
              return {
                ...latest,
                hidden_threads: shouldBeHidden
                  ? latest.hidden_threads.includes(threadId)
                    ? latest.hidden_threads
                    : [...latest.hidden_threads, threadId]
                  : latest.hidden_threads.filter((id) => id !== threadId),
              };
            },
          }),
          () => getIpcClient().hideThread(threadId, isGroup, true),
        );
      },

      syncMuteSnapshot: (mutedThreads) => {
        const current = get().settings;
        if (!current) return;
        const nextMuted = { ...current.muted_threads };
        let changed = false;
        for (const [threadId, until] of Object.entries(mutedThreads)) {
          if (inFlightByScope.has(`mute:${threadId}`)) continue;
          if (nextMuted[threadId] !== until) {
            nextMuted[threadId] = until;
            changed = true;
          }
        }
        if (changed) {
          commitSettings({ ...current, muted_threads: nextMuted });
        }
      },

      applyMuteEvents: (events) => {
        const current = get().settings;
        if (!current) return;
        const muted_threads = { ...current.muted_threads };
        let changed = false;
        for (const ev of events) {
          if (inFlightByScope.has(`mute:${ev.thread_id}`)) continue;
          if (ev.muted) {
            if (ev.settings_until != null && muted_threads[ev.thread_id] !== ev.settings_until) {
              muted_threads[ev.thread_id] = ev.settings_until;
              changed = true;
            }
          } else if (Object.hasOwn(muted_threads, ev.thread_id)) {
            delete muted_threads[ev.thread_id];
            changed = true;
          }
        }
        if (changed) {
          commitSettings({ ...current, muted_threads });
        }
      },

      loadAutoreplyRules: async () => {
        const client = getIpcClient();
        if (!client.isTauriRuntime()) return [];
        const epoch = sessionEpoch;
        try {
          const rules = await client.getAutoreplyRules();
          if (epoch !== sessionEpoch) return [];
          set((state) => {
            state.autoreplyRules = rules;
          });
          return rules;
        } catch (err) {
          if (epoch === sessionEpoch) {
            useUIStore.getState().showToast(formatIpcError(err), "error");
          }
          return [];
        }
      },

      saveAutoreplyRules: async (rules) => {
        const epoch = sessionEpoch;
        try {
          await getIpcClient().saveAutoreplyRules(rules);
          if (epoch !== sessionEpoch) return;
          set((state) => {
            state.autoreplyRules = rules;
          });
        } catch (err) {
          if (epoch === sessionEpoch) {
            useUIStore.getState().showToast(formatIpcError(err), "error");
          }
        }
      },

      resetAccountSettings: () => {
        sessionEpoch += 1;
        inFlightByScope.clear();
        baselineByScope.clear();
        set((state) => {
          state.settings = null;
          state.autoreplyRules = [];
        });
        useChatStore.getState().applyThreadSettings(null);
      },
    };
  }),
);
