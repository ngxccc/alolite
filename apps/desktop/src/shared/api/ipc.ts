import type {
  CallPipSnapshotDto,
  CapturedScreenshot,
  DeepLinkAction,
  IpcClient,
  OcrProgressDto,
  OcrResult,
  RecentSearchEntry,
  RecentSearchState,
  ScreenshotShortcutInfo,
  UserProfileDetail,
} from "./ipc.types";
export type {
  CallPipSnapshotDto,
  CapturedScreenshot,
  DeepLinkAction,
  IpcClient,
  OcrLineDto,
  OcrProgressDto,
  OcrResult,
  RecentSearchEntry,
  RecentSearchState,
  ScreenshotShortcutInfo,
  UserProfileDetail,
} from "./ipc.types";
import { OCR_PROGRESS_EVENT } from "./ipc.constants";
export { OCR_PROGRESS_EVENT } from "./ipc.constants";

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  formatCoreErrorReason,
  VI_CORE_ERROR_REASONS,
  VI_CORE_ERRORS,
} from "@/shared/i18n/error-dictionary";
import type {
  AccountPrivacyPatch,
  AccountPrivacySettings,
  AccountProfile,
  AppSettings,
  AudioDeviceList,
  AutoReplyRule,
  CameraDeviceInfo,
  BusinessCommand,
  QuickMessageCreateDraft,
  QuickMessageUpdateDraft,
  ServerAutoReplyDraft,
  ChatMessage,
  CoreBootstrapSnapshot,
  CoreCommand,
  CoreErrorCode,
  CoreErrorReason,
  CoreEventDto,
  CreatePollRequest,
  ListGroupBoardRequest,
  SaveGroupTopicRequest,
  SaveOneOnOneReminderRequest,
  SavePersonalTodoRequest,
  UpdateGroupPinsRequest,
  DevDiagnosticsSnapshot,
  BankCardPayload,
  ContactCardPayload,
  GifItem,
  GroupSettings,
  ImportSummaryDto,
  LogCleanupRequest,
  LogCleanupSummary,
  MessageDeleteTarget,
  OutgoingMention,
  TwoFactorUpdateOutcome,
  UrlSafetyCheckResult,
} from "@/shared/types/ipc.generated";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

function isCoreErrorCode(value: unknown): value is CoreErrorCode {
  return typeof value === "string" && Object.hasOwn(VI_CORE_ERRORS, value);
}

function isCoreErrorReason(value: unknown): value is CoreErrorReason {
  return typeof value === "string" && Object.hasOwn(VI_CORE_ERROR_REASONS, value);
}

function normalizeErrorParams(value: unknown): Record<string, string> | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (typeof v === "string") {
      out[k] = v;
    }
  }
  return Object.keys(out).length > 0 ? out : null;
}

export function formatIpcError(err: unknown): string {
  if (err && typeof err === "object") {
    const record = err as { code?: unknown; message?: unknown; reason?: unknown; params?: unknown };
    if (isCoreErrorReason(record.reason)) {
      return formatCoreErrorReason(record.reason, normalizeErrorParams(record.params));
    }
    const message = typeof record.message === "string" ? record.message.trim() : "";
    if (message.length > 0) {
      return message;
    }
    if (isCoreErrorCode(record.code)) {
      return VI_CORE_ERRORS[record.code];
    }
    if (!(err instanceof Error)) {
      return VI_CORE_ERRORS.Internal;
    }
  }
  if (err instanceof Error) {
    return err.message.trim() || String(err);
  }
  return String(err).trim();
}

type IpcErrorHandler = (message: string) => void;
let ipcErrorHandler: IpcErrorHandler | null = null;

export function setIpcErrorHandler(handler: IpcErrorHandler | null): void {
  ipcErrorHandler = handler;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite.");
  }
  return invoke<T>(cmd, args);
}

async function dispatch(cmd: CoreCommand): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  try {
    await invoke<void>("dispatch_command", { cmd });
  } catch (err) {
    ipcErrorHandler?.(formatIpcError(err));
  }
}

async function dispatchStrict(cmd: CoreCommand): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke<void>("dispatch_command", { cmd });
}

export const ipc = {
  onCoreEvent(handler: (event: CoreEventDto) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<CoreEventDto>("core-event", (ev) => handler(ev.payload));
  },

  dispatch,

  onDeepLink(handler: (action: DeepLinkAction) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<DeepLinkAction>("deep-link", (ev) => handler(ev.payload));
  },
  onSystemIdle(handler: (idle: boolean) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => undefined);
    }
    return listen<boolean>("system-idle", (ev) => handler(Boolean(ev.payload)));
  },
  onSystemTheme(handler: (theme: "dark" | "light") => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => undefined);
    }
    return listen<"dark" | "light">("alolite://system-theme", (ev) => handler(ev.payload));
  },
  takePendingDeepLink: (): Promise<DeepLinkAction | null> =>
    isTauriRuntime()
      ? call<DeepLinkAction | null>("take_pending_deep_link")
      : Promise.resolve(null),
  takePendingScreenshot: (): Promise<CapturedScreenshot | null> =>
    isTauriRuntime()
      ? call<CapturedScreenshot | null>("take_pending_screenshot")
      : Promise.resolve(null),
  getSystemTheme: (): Promise<"dark" | "light" | null> =>
    isTauriRuntime() ? call<"dark" | "light" | null>("get_system_theme") : Promise.resolve(null),
  setActiveThread: (threadId: string | null): Promise<void> =>
    isTauriRuntime() ? call<void>("set_active_thread", { threadId }) : Promise.resolve(),
  onScreenshotCaptured(handler: (payload: CapturedScreenshot) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<CapturedScreenshot>("screenshot-captured", (ev) => handler(ev.payload));
  },
  onScreenshotError(handler: (message: string) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<string>("screenshot-error", (ev) => handler(ev.payload));
  },
  onScreenshotSaved(handler: (savedPath: string) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<string>("screenshot-saved", (ev) => handler(ev.payload));
  },
  captureRegionScreenshot: (): Promise<CapturedScreenshot | null> =>
    call<CapturedScreenshot | null>("capture_region_screenshot"),
  setScreenshotSilentSave: (enabled: boolean): Promise<void> =>
    isTauriRuntime() ? call<void>("set_screenshot_silent_save", { enabled }) : Promise.resolve(),
  getScreenshotShortcutInfo: (): Promise<ScreenshotShortcutInfo> =>
    isTauriRuntime()
      ? call<ScreenshotShortcutInfo>("get_screenshot_shortcut_info")
      : Promise.resolve({
          global_shortcut_active: true,
          is_wayland: false,
          compositor: null,
          cli_command: "alolite-desktop --screenshot",
        }),
  extractTextFromImage: (bytesBase64: string): Promise<OcrResult> =>
    call<OcrResult>("extract_text_from_image", { bytesBase64 }),
  cancelOcrExtraction: (): Promise<void> =>
    isTauriRuntime() ? call<void>("cancel_ocr_extraction") : Promise.resolve(),
  listenOcrProgress: (cb: (progress: OcrProgressDto) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<OcrProgressDto>(OCR_PROGRESS_EVENT, (event) => cb(event.payload))
      : Promise.resolve(() => undefined),

  bootstrapState: () => call<CoreBootstrapSnapshot>("bootstrap_state"),
  requestQr: () => dispatch({ type: "RequestQr" }),
  loginPassword: (phone: string, pass: string, captchaToken?: string, captchaAnswer?: string) =>
    dispatch({
      type: "LoginPassword",
      payload: {
        phone,
        pass,
        captcha_token: captchaToken ?? null,
        captcha_answer: captchaAnswer ?? null,
      },
    }),
  refreshCaptcha: () => dispatch({ type: "RefreshCaptcha" }),
  logout: () => dispatch({ type: "Logout" }),
  switchAccount: (targetUin: string) =>
    dispatch({ type: "SwitchAccount", payload: { target_uin: targetUin } }),
  addNewAccount: () => dispatch({ type: "AddNewAccount" }),
  listSavedAccounts: () => call<AccountProfile[]>("get_saved_accounts"),
  deleteSavedAccount: (uin: string) => dispatch({ type: "DeleteSavedAccount", payload: { uin } }),
  wipeLocalData: () => dispatch({ type: "WipeLocalData" }),
  resetAppData: () => dispatch({ type: "ResetAppData" }),
  refreshThreads: (manual = false) => dispatch({ type: "RefreshThreads", payload: { manual } }),
  loadGroupHistory: (
    groupId: string,
    isGroup: boolean,
    have: number,
    fetchOlderCloud = false,
    cursor?: { beforeTs?: number | null; beforeMsgId?: string | null; limit?: number | null },
  ) =>
    dispatch({
      type: "LoadGroupHistory",
      payload: {
        group_id: groupId,
        is_group: isGroup,
        have,
        fetch_older_cloud: fetchOlderCloud,
        ...(cursor?.beforeTs != null ? { before_ts: cursor.beforeTs } : {}),
        ...(cursor?.beforeMsgId ? { before_msg_id: cursor.beforeMsgId } : {}),
        ...(cursor?.limit != null ? { limit: cursor.limit } : {}),
      },
    }),
  syncHistory: (threads: [string, string, boolean][]) =>
    dispatch({ type: "SyncHistory", payload: { threads } }),
  cancelCloudSync: () => dispatch({ type: "CancelCloudSync" }),
  syncPhoneMessages: (sendPhonePrompt: boolean) =>
    dispatch({
      type: "SyncPhoneMessages",
      payload: { send_phone_prompt: sendPhonePrompt },
    }),
  cancelPhoneSync: () => dispatch({ type: "CancelPhoneSync" }),
  sendMessage: (toId: string, text: string, isGroup: boolean, mentions?: OutgoingMention[]) =>
    dispatch({
      type: "SendMessage",
      payload: {
        to_id: toId,
        text,
        is_group: isGroup,
        ...(mentions && mentions.length > 0 ? { mentions } : {}),
      },
    }),
  sendQuote: (
    toId: string,
    text: string,
    quoted: ChatMessage,
    isGroup: boolean,
    mentions?: OutgoingMention[],
  ) =>
    dispatch({
      type: "SendQuote",
      payload: {
        to_id: toId,
        text,
        quoted,
        is_group: isGroup,
        ...(mentions && mentions.length > 0 ? { mentions } : {}),
      },
    }),
  forwardMessage: (targetId: string, targetIsGroup: boolean, msg: ChatMessage) =>
    dispatchStrict({
      type: "ForwardMessage",
      payload: { target_id: targetId, target_is_group: targetIsGroup, msg },
    }),
  reactMessage: (toId: string, isGroup: boolean, msg: ChatMessage, reaction: string) =>
    dispatch({
      type: "ReactMessage",
      payload: { to_id: toId, is_group: isGroup, msg, reaction },
    }),
  deleteForMe: (toId: string, isGroup: boolean, msg: ChatMessage) =>
    dispatchStrict({
      type: "DeleteForMe",
      payload: { to_id: toId, is_group: isGroup, msg },
    }),
  deleteMessage: (toId: string, isGroup: boolean, msg: ChatMessage, target: MessageDeleteTarget) =>
    dispatchStrict({
      type: "DeleteMessage",
      payload: { to_id: toId, is_group: isGroup, msg, target },
    }),
  recallMessage: (toId: string, isGroup: boolean, msg: ChatMessage) =>
    dispatch({
      type: "RecallMessage",
      payload: { to_id: toId, is_group: isGroup, msg },
    }),
  createPoll: (request: CreatePollRequest) =>
    dispatchStrict({ type: "CreatePoll", payload: { request } }),
  getPollDetail: (pollId: number) =>
    dispatchStrict({ type: "GetPollDetail", payload: { poll_id: pollId } }),
  votePoll: (pollId: number, optionIds: number[]) =>
    dispatchStrict({ type: "VotePoll", payload: { poll_id: pollId, option_ids: optionIds } }),
  addPollOption: (pollId: number, newOptions: string[], votedOptionIds?: number[]) =>
    dispatchStrict({
      type: "AddPollOption",
      payload: {
        poll_id: pollId,
        new_options: newOptions,
        ...(votedOptionIds ? { voted_option_ids: votedOptionIds } : {}),
      },
    }),
  sharePoll: (pollId: number) =>
    dispatchStrict({ type: "SharePoll", payload: { poll_id: pollId } }),
  lockPoll: (pollId: number) => dispatchStrict({ type: "LockPoll", payload: { poll_id: pollId } }),
  listGroupBoard: (request: ListGroupBoardRequest) =>
    dispatchStrict({ type: "ListGroupBoard", payload: { request } }),
  listGroupReminders: (request: ListGroupBoardRequest) =>
    dispatchStrict({ type: "ListGroupReminders", payload: { request } }),
  saveGroupTopic: (request: SaveGroupTopicRequest) =>
    dispatchStrict({ type: "SaveGroupTopic", payload: { request } }),
  removeGroupTopic: (groupId: string, topicId: string) =>
    dispatchStrict({ type: "RemoveGroupTopic", payload: { group_id: groupId, topic_id: topicId } }),
  updateGroupPins: (request: UpdateGroupPinsRequest) =>
    dispatchStrict({ type: "UpdateGroupPins", payload: { request } }),
  listReminderResponses: (eventId: string) =>
    dispatchStrict({ type: "ListReminderResponses", payload: { event_id: eventId } }),
  respondToReminder: (groupId: string, eventId: string, responseType: 1 | 2) =>
    dispatchStrict({
      type: "RespondToReminder",
      payload: { group_id: groupId, event_id: eventId, response_type: responseType },
    }),
  pinMessage: (threadId: string, isGroup: boolean, msg: ChatMessage) =>
    dispatchStrict({
      type: "PinMessage",
      payload: { thread_id: threadId, is_group: isGroup, msg },
    }),
  unpinMessage: (threadId: string, isGroup: boolean, msg: ChatMessage) =>
    dispatchStrict({
      type: "UnpinMessage",
      payload: { thread_id: threadId, is_group: isGroup, msg },
    }),
  listOneOnOneReminders: (threadId: string) =>
    dispatchStrict({ type: "ListOneOnOneReminders", payload: { thread_id: threadId } }),
  saveOneOnOneReminder: (request: SaveOneOnOneReminderRequest) =>
    dispatchStrict({ type: "SaveOneOnOneReminder", payload: { request } }),
  removeOneOnOneReminder: (threadId: string, reminderId: string) =>
    dispatchStrict({
      type: "RemoveOneOnOneReminder",
      payload: { thread_id: threadId, reminder_id: reminderId },
    }),
  listPersonalTodos: () => dispatchStrict({ type: "ListPersonalTodos" }),
  savePersonalTodo: (request: SavePersonalTodoRequest) =>
    dispatchStrict({ type: "SavePersonalTodo", payload: { request } }),
  updatePersonalTodoStatus: (taskId: string, status: number) =>
    dispatchStrict({
      type: "UpdatePersonalTodoStatus",
      payload: { task_id: taskId, status },
    }),
  deletePersonalTodo: (taskId: string) =>
    dispatchStrict({ type: "DeletePersonalTodo", payload: { task_id: taskId } }),
  sendSticker: (
    toId: string,
    stickerId: number,
    cateId: number,
    stickerType: number,
    isGroup: boolean,
  ) =>
    dispatch({
      type: "SendSticker",
      payload: {
        to_id: toId,
        sticker_id: stickerId,
        cate_id: cateId,
        sticker_type: stickerType,
        is_group: isGroup,
      },
    }),
  sendGif: (toId: string, gif: GifItem, isGroup: boolean) =>
    dispatch({
      type: "SendGif",
      payload: {
        to_id: toId,
        gif,
        is_group: isGroup,
      },
    }),
  sendBankCard: (threadId: string, isGroup: boolean, bankCard: BankCardPayload) =>
    dispatchStrict({
      type: "SendBankCard",
      payload: {
        thread_id: threadId,
        is_group: isGroup,
        bank_card: bankCard,
      },
    }),
  sendContactCard: (threadId: string, isGroup: boolean, contactCard: ContactCardPayload) =>
    dispatchStrict({
      type: "SendContactCard",
      payload: {
        thread_id: threadId,
        is_group: isGroup,
        contact_card: contactCard,
      },
    }),
  sendAttachmentFile: (toId: string, isGroup: boolean, path: string, caption: string) =>
    dispatch({
      type: "SendAttachmentFile",
      payload: { to_id: toId, is_group: isGroup, path, caption },
    }),
  sendAttachmentBytes: (
    toId: string,
    isGroup: boolean,
    fileName: string,
    bytes: Uint8Array | number[],
    caption: string,
  ) =>
    dispatch({
      type: "SendAttachmentBytes",
      payload: {
        to_id: toId,
        is_group: isGroup,
        file_name: fileName,
        bytes: bytes instanceof Uint8Array ? Array.from(bytes) : bytes,
        caption,
      },
    }),
  fetchStickerStore: () => dispatch({ type: "FetchStickerStore" }),
  fetchOwnedStickerPacks: () => dispatch({ type: "FetchOwnedStickerPacks" }),
  fetchStickerPack: (cateId: number, name: string) =>
    dispatch({ type: "FetchStickerPack", payload: { cate_id: cateId, name } }),
  fetchStickerDetail: (stickerId: number) =>
    dispatch({ type: "FetchStickerDetail", payload: { sticker_id: stickerId } }),
  searchStickers: (keyword: string) => dispatch({ type: "SearchStickers", payload: { keyword } }),
  suggestComposerStickers: (keyword: string) =>
    dispatch({ type: "SuggestComposerStickers", payload: { keyword } }),
  fetchTrendingGifs: (offset = 0, limit = 24) =>
    dispatch({ type: "FetchTrendingGifs", payload: { offset, limit } }),
  searchGifs: (keyword: string, offset = 0, limit = 24) =>
    dispatch({ type: "SearchGifs", payload: { keyword, offset, limit } }),
  fetchGifCategories: () => dispatch({ type: "FetchGifCategories" }),
  fetchGifsByCategory: (cateId: number, offset = 0, limit = 24) =>
    dispatch({
      type: "FetchGifsByCategory",
      payload: { cate_id: cateId, offset, limit },
    }),
  parseLinkPreview: (url: string) => dispatch({ type: "ParseLinkPreview", payload: { url } }),
  sendTyping: (threadId: string, isGroup: boolean) =>
    dispatch({
      type: "SendTyping",
      payload: { thread_id: threadId, is_group: isGroup },
    }),
  markThreadReadLocal: async (threadId: string): Promise<void> => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      await invoke<void>("mark_thread_read_local", { threadId });
    } catch {
      // Best-effort tray badge sync; ignore when running outside desktop host.
    }
  },
  sendSeen: (threadId: string, isGroup: boolean, lastMsgId: string) =>
    dispatch({
      type: "SendSeen",
      payload: { thread_id: threadId, is_group: isGroup, last_msg_id: lastMsgId },
    }),
  sendReactSeen: (threadId: string, isGroup: boolean, reactionIds: string[]) =>
    dispatch({
      type: "SendReactSeen",
      payload: { thread_id: threadId, is_group: isGroup, reaction_ids: reactionIds },
    }),
  pinThread: (threadId: string, isGroup: boolean, pin: boolean) =>
    dispatchStrict({
      type: "PinThread",
      payload: { thread_id: threadId, is_group: isGroup, pin },
    }),
  createGroup: (name: string, memberIds: string[]) =>
    dispatchStrict({
      type: "CreateGroup",
      payload: { name, member_ids: memberIds },
    }),
  inviteGroupMembers: (groupId: string, memberIds: string[]) =>
    dispatchStrict({
      type: "InviteGroupMembers",
      payload: { group_id: groupId, member_ids: memberIds },
    }),
  removeGroupMember: (groupId: string, memberId: string) =>
    dispatchStrict({
      type: "RemoveGroupMember",
      payload: { group_id: groupId, member_id: memberId },
    }),
  updateGroupName: (groupId: string, name: string) =>
    dispatchStrict({
      type: "UpdateGroupName",
      payload: { group_id: groupId, name },
    }),
  updateGroupSettings: (groupId: string, settings: GroupSettings) =>
    dispatchStrict({
      type: "UpdateGroupSettings",
      payload: { group_id: groupId, settings },
    }),
  addGroupAdmin: (groupId: string, memberId: string) =>
    dispatchStrict({
      type: "AddGroupAdmin",
      payload: { group_id: groupId, member_id: memberId },
    }),
  removeGroupAdmin: (groupId: string, memberId: string) =>
    dispatchStrict({
      type: "RemoveGroupAdmin",
      payload: { group_id: groupId, member_id: memberId },
    }),
  changeGroupOwner: (groupId: string, newOwnerId: string) =>
    dispatchStrict({
      type: "ChangeGroupOwner",
      payload: { group_id: groupId, new_owner_id: newOwnerId },
    }),
  leaveGroup: (groupId: string, silent = false) =>
    dispatchStrict({
      type: "LeaveGroup",
      payload: { group_id: groupId, silent },
    }),
  disperseGroup: (groupId: string) =>
    dispatchStrict({
      type: "DisperseGroup",
      payload: { group_id: groupId },
    }),
  markThreadUnread: (threadId: string, isGroup: boolean, unread: boolean) =>
    dispatch({
      type: "MarkThreadUnread",
      payload: { thread_id: threadId, is_group: isGroup, unread },
    }),
  muteThread: (threadId: string, isGroup: boolean, durationSec: number, mute: boolean) =>
    dispatchStrict({
      type: "MuteThread",
      payload: {
        thread_id: threadId,
        is_group: isGroup,
        duration_sec: durationSec,
        mute,
      },
    }),
  hideThread: (threadId: string, isGroup: boolean, hide: boolean) =>
    dispatchStrict({
      type: "HideThread",
      payload: { thread_id: threadId, is_group: isGroup, hide },
    }),
  archiveThread: (threadId: string, isGroup: boolean, archived: boolean) =>
    dispatchStrict({
      type: "ArchiveThread",
      payload: { thread_id: threadId, is_group: isGroup, archived },
    }),
  setHiddenChatPin: (pin: string) =>
    dispatchStrict({
      type: "SetHiddenChatPin",
      payload: { pin },
    }),
  resetHiddenChatPin: () => dispatchStrict({ type: "ResetHiddenChatPin" }),
  verifyHiddenChatPin: (pin: string) =>
    dispatchStrict({
      type: "VerifyHiddenChatPin",
      payload: { pin },
    }),
  deleteThread: (threadId: string, isGroup: boolean, lastCliMsgId: string) =>
    dispatchStrict({
      type: "DeleteThread",
      payload: {
        thread_id: threadId,
        is_group: isGroup,
        last_cli_msg_id: lastCliMsgId,
      },
    }),
  lookupPhone: (phone: string) => dispatchStrict({ type: "LookupPhone", payload: { phone } }),
  addFriend: (userId: string, userName: string) =>
    dispatchStrict({
      type: "AddFriend",
      payload: { user_id: userId, user_name: userName },
    }),
  checkFriendStatus: (userId: string) =>
    dispatch({ type: "CheckFriendStatus", payload: { user_id: userId } }),
  acceptFriend: (userId: string, userName: string) =>
    dispatch({
      type: "AcceptFriend",
      payload: { user_id: userId, user_name: userName },
    }),
  rejectFriend: (userId: string, userName: string) =>
    dispatch({
      type: "RejectFriend",
      payload: { user_id: userId, user_name: userName },
    }),
  undoFriend: (userId: string, userName: string) =>
    dispatch({
      type: "UndoFriend",
      payload: { user_id: userId, user_name: userName },
    }),
  getFriendRequests: () => dispatch({ type: "GetFriendRequests" }),
  setContactAlias: (friendId: string, alias: string) =>
    dispatchStrict({
      type: "SetContactAlias",
      payload: { friend_id: friendId, alias },
    }),
  syncConversationLabels: () => dispatchStrict({ type: "SyncConversationLabels" }),
  setThreadLabel: (threadId: string, isGroup: boolean, labelId: number | null) =>
    dispatchStrict({
      type: "SetThreadLabel",
      payload: { thread_id: threadId, is_group: isGroup, label_id: labelId },
    }),
  saveLabelDefinition: (id: number | null, text: string, emoji: string, color: string) =>
    dispatchStrict({
      type: "SaveLabelDefinition",
      payload: { id, text, emoji, color },
    }),
  deleteLabelDefinition: (id: number) =>
    dispatchStrict({
      type: "DeleteLabelDefinition",
      payload: { id },
    }),
  dismissRecommendation: (userId: string) =>
    dispatch({ type: "DismissRecommendation", payload: { user_id: userId } }),
  saveSettings: (settings: AppSettings) => call<AppSettings>("save_settings", { settings }),
  downloadFile: (url: string, fileName: string, downloadDir: string) =>
    dispatchStrict({
      type: "DownloadFile",
      payload: { url, file_name: fileName, download_dir: downloadDir },
    }),
  copyImageToClipboard: (url: string) => call<void>("copy_image_to_clipboard", { url }),
  fetchRecentSearches: (version: number) =>
    call<RecentSearchState>("fetch_recent_searches", { version }),
  updateRecentSearches: (items: RecentSearchEntry[], version: number) =>
    call<RecentSearchState>("update_recent_searches", { items, version }),
  fetchUserProfile: (userId: string) => call<UserProfileDetail>("fetch_user_profile", { userId }),
  updateMyProfile: (name: string, gender: number, dob: string, status?: string) =>
    dispatchStrict({
      type: "UpdateMyProfile",
      payload: { name, gender, dob, status: status ?? null },
    }),
  fetchMediaImage: (key: string, url: string) => call<boolean>("fetch_media_image", { key, url }),
  blockUser: (userId: string) =>
    dispatchStrict({ type: "BlockUser", payload: { user_id: userId } }),
  unblockUser: (userId: string) =>
    dispatchStrict({ type: "UnblockUser", payload: { user_id: userId } }),
  removeFriend: (userId: string) =>
    dispatchStrict({ type: "RemoveFriend", payload: { user_id: userId } }),
  reportUser: (userId: string, reason: number, content?: string) =>
    dispatchStrict({
      type: "ReportUser",
      payload: { user_id: userId, reason, content: content ?? null },
    }),
  importLocalHistory: (path: string) => call<ImportSummaryDto>("import_local_history", { path }),
  autoDetectImportHistory: () => call<ImportSummaryDto>("auto_detect_import_history"),
  checkForUpdates: (silent: boolean) => dispatch({ type: "CheckForUpdates", payload: { silent } }),
  downloadAndApplyUpdate: (
    downloadUrl: string,
    assetName: string,
    targetVersion: string,
    expectedSha256: string | null,
  ) =>
    dispatch({
      type: "DownloadAndApplyUpdate",
      payload: {
        download_url: downloadUrl,
        asset_name: assetName,
        target_version: targetVersion,
        expected_sha256: expectedSha256,
      },
    }),
  exportCustomStickersTemplate: () => call<string>("export_custom_stickers_tpl"),
  exportDiagnosticReport: () => call<string>("export_diagnostic_report"),
  getStorageUsage: () =>
    call<{
      database_bytes: number;
      media_cache_bytes: number;
      rendered_cache_bytes: number;
      logs_bytes: number;
    }>("get_storage_usage"),
  clearStorageCache: () => call<number>("clear_storage_cache"),
  exportChatHistory: (args: {
    threadId?: string | null;
    format: "json" | "csv" | "md";
    destPath: string;
  }) =>
    call<number>("export_chat_history", {
      threadId: args.threadId ?? null,
      format: args.format,
      destPath: args.destPath,
    }),
  openDiagnosticsDir: () => dispatchStrict({ type: "OpenDiagnosticsDir" }),
  openLogsDir: () => dispatchStrict({ type: "OpenLogsDir" }),
  previewLogCleanup: (request: LogCleanupRequest) =>
    call<LogCleanupSummary>("preview_log_cleanup", { request }),
  clearLogs: (request: LogCleanupRequest) => call<LogCleanupSummary>("clear_logs", { request }),
  getAutoreplyRules: () => call<AutoReplyRule[]>("get_autoreply_rules"),
  saveAutoreplyRules: (rules: AutoReplyRule[]) =>
    dispatchStrict({ type: "SaveAutoreplyRules", payload: { rules } }),
  syncQuickMessages: (forceFull = false) =>
    dispatchStrict({ type: "SyncQuickMessages", payload: { force_full: forceFull } }),
  createQuickMessage: (draft: QuickMessageCreateDraft) =>
    dispatchStrict({ type: "CreateQuickMessage", payload: { draft } }),
  updateQuickMessage: (itemId: number, draft: QuickMessageUpdateDraft) =>
    dispatchStrict({ type: "UpdateQuickMessage", payload: { item_id: itemId, draft } }),
  deleteQuickMessages: (itemIds: number[]) =>
    dispatchStrict({ type: "DeleteQuickMessages", payload: { item_ids: itemIds } }),
  syncServerAutoReplyRules: () => dispatchStrict({ type: "SyncServerAutoReplyRules" }),
  createServerAutoReplyRule: (draft: ServerAutoReplyDraft) =>
    dispatchStrict({ type: "CreateServerAutoReplyRule", payload: { draft } }),
  updateServerAutoReplyRule: (id: number, draft: ServerAutoReplyDraft) =>
    dispatchStrict({ type: "UpdateServerAutoReplyRule", payload: { id, draft } }),
  deleteServerAutoReplyRule: (id: number) =>
    dispatchStrict({ type: "DeleteServerAutoReplyRule", payload: { id } }),
  dispatchBusinessCommand: (cmd: BusinessCommand) =>
    dispatchStrict({ type: "Business", payload: cmd }),
  getDevDiagnostics: () => call<DevDiagnosticsSnapshot>("get_dev_diagnostics"),
  openPathInOs: (path: string) => dispatchStrict({ type: "OpenPathInOs", payload: { path } }),
  spawnMultiProfile: (profile: string) => call<void>("spawn_multi_profile", { profile }),
  startCall: (peerId: string, peerName?: string | null, peerAvatar?: string | null) =>
    dispatchStrict({
      type: "StartCall",
      payload: {
        peer_id: peerId,
        peer_name: peerName ?? null,
        peer_avatar: peerAvatar ?? null,
      },
    }),
  startVideoCall: (peerId: string, peerName?: string | null, peerAvatar?: string | null) =>
    dispatchStrict({
      type: "StartVideoCall",
      payload: {
        peer_id: peerId,
        peer_name: peerName ?? null,
        peer_avatar: peerAvatar ?? null,
      },
    }),
  answerCall: (accept: boolean) => dispatchStrict({ type: "AnswerCall", payload: { accept } }),
  endCall: () => dispatchStrict({ type: "EndCall" }),
  startGroupCall: (groupId: string, callId: number, memberIds: string[], isVideo = false) =>
    dispatchStrict({
      type: "StartGroupCall",
      payload: {
        group_id: groupId,
        call_id: callId,
        member_ids: memberIds,
        is_video: isVideo,
      },
    }),
  leaveGroupCall: (groupId: string, callId: number) =>
    dispatchStrict({
      type: "LeaveGroupCall",
      payload: {
        group_id: groupId,
        call_id: callId,
      },
    }),
  setCallMuted: (muted: boolean) => dispatchStrict({ type: "SetCallMuted", payload: { muted } }),
  setCallHeld: (held: boolean) => dispatch({ type: "SetCallHeld", payload: { held } }),
  setCallCameraEnabled: (enabled: boolean) =>
    dispatchStrict({ type: "SetCallCameraEnabled", payload: { enabled } }),
  setCallScreenShareEnabled: (enabled: boolean) =>
    dispatchStrict({ type: "SetCallScreenShareEnabled", payload: { enabled } }),
  setCallCameraDevice: (cameraId: string | null) =>
    dispatchStrict({ type: "SetCallCameraDevice", payload: { camera_id: cameraId } }),
  setCallVideoPassthrough: (enabled: boolean) =>
    dispatchStrict({ type: "SetCallVideoPassthrough", payload: { enabled } }),
  async subscribeCallVideoStream(
    preferH264Passthrough: boolean,
    onFrame: (bytes: Uint8Array) => void,
  ): Promise<() => void> {
    if (!isTauriRuntime()) {
      return () => undefined;
    }
    let active = true;
    const channel = new Channel<ArrayBuffer | Uint8Array | number[]>();
    channel.onmessage = (payload) => {
      if (!active) {
        return;
      }
      if (payload instanceof Uint8Array) {
        onFrame(payload);
      } else if (payload instanceof ArrayBuffer) {
        onFrame(new Uint8Array(payload));
      } else if (Array.isArray(payload)) {
        onFrame(new Uint8Array(payload));
      }
    };
    await invoke<void>("subscribe_call_video_stream", {
      preferH264Passthrough,
      onFrame: channel,
    });
    return () => {
      active = false;
      channel.onmessage = () => undefined;
    };
  },
  listAudioDevices: () => call<AudioDeviceList>("list_audio_devices"),
  listCameraDevices: () => call<CameraDeviceInfo[]>("list_camera_devices"),
  openCallPipWindow: (videoMode: boolean) => call<void>("open_call_pip_window", { videoMode }),
  closeCallPipWindow: () => call<void>("close_call_pip_window"),
  resizeCallPipWindow: (width: number, height: number) =>
    call<void>("resize_call_pip_window", { width, height }),
  returnFromCallPip: () => call<void>("return_from_call_pip"),
  getCallPipSnapshot: () => call<CallPipSnapshotDto>("get_call_pip_snapshot"),
  onCallPipClosed(handler: (restoreInApp: boolean) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => undefined);
    }
    return listen<boolean>("call-pip-closed", (ev) => handler(Boolean(ev.payload)));
  },
  async startCurrentWindowDragging(): Promise<void> {
    if (!isTauriRuntime()) {
      return;
    }
    await getCurrentWindow().startDragging();
  },
  setCallDevices: (micId: string | null, speakerId: string | null) =>
    dispatchStrict({
      type: "SetCallDevices",
      payload: { mic_id: micId, speaker_id: speakerId },
    }),
  setCallVolume: (micPct: number, speakerPct: number) =>
    dispatch({
      type: "SetCallVolume",
      payload: { mic_pct: micPct, speaker_pct: speakerPct },
    }),
  setCallAudioConfig: (
    autoMic: boolean,
    autoSpeaker: boolean,
    micPct: number,
    speakerPct: number,
  ) =>
    dispatchStrict({
      type: "SetCallAudioConfig",
      payload: {
        auto_mic: autoMic,
        auto_speaker: autoSpeaker,
        mic_pct: micPct,
        speaker_pct: speakerPct,
      },
    }),
  startCallMicTest: (micId: string | null, autoMic: boolean, micPct: number) =>
    dispatchStrict({
      type: "StartCallMicTest",
      payload: { mic_id: micId, auto_mic: autoMic, mic_pct: micPct },
    }),
  stopCallMicTest: () => dispatchStrict({ type: "StopCallMicTest" }),
  fetchAccountSettings: () => call<AccountPrivacySettings>("fetch_account_settings"),
  updateAccountPrivacySetting: (patch: AccountPrivacyPatch) =>
    call<AppSettings>("update_account_privacy_setting", { patch }),
  updateTwoFactorSetting: (enabled: boolean, otp?: string | null) =>
    call<TwoFactorUpdateOutcome>("update_two_factor_setting", { enabled, otp: otp ?? null }),

  async openExternalUrl(url: string): Promise<void> {
    if (isTauriRuntime()) {
      await openUrl(url);
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  },

  scanUrlSafety(url: string): Promise<UrlSafetyCheckResult> {
    if (!isTauriRuntime()) {
      return Promise.resolve({ url, verdict: "fallback_open" });
    }
    return call<UrlSafetyCheckResult>("scan_url_safety", { url });
  },

  async pickFile(options?: {
    imagesOnly?: boolean;
    gifOnly?: boolean;
    directory?: boolean;
    title?: string;
  }): Promise<string | null> {
    if (!isTauriRuntime()) {
      throw new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite.");
    }
    const filters = options?.gifOnly
      ? [{ name: "Ảnh GIF", extensions: ["gif"] }]
      : options?.imagesOnly
        ? [
            {
              name: "Hình ảnh",
              extensions: ["png", "jpg", "jpeg", "gif", "webp"],
            },
          ]
        : undefined;
    const res = await openDialog({
      multiple: false,
      directory: Boolean(options?.directory),
      title: options?.title,
      filters,
    });
    return typeof res === "string" ? res : null;
  },
  async pickSaveFile(options: {
    defaultPath: string;
    title?: string;
    filterName: string;
    extensions: string[];
  }): Promise<string | null> {
    if (!isTauriRuntime()) {
      throw new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite.");
    }
    const res = await saveDialog({
      defaultPath: options.defaultPath,
      title: options.title,
      filters: [{ name: options.filterName, extensions: options.extensions }],
    });
    return typeof res === "string" ? res : null;
  },
  getAutostartEnabled: (): Promise<boolean> => call<boolean>("get_autostart_enabled"),
  setAutostartEnabled: (enabled: boolean, startHidden: boolean): Promise<boolean> =>
    call<boolean>("set_autostart_enabled", { enabled, startHidden }),
};

const defaultIpcClient: IpcClient = {
  ...ipc,
  isTauriRuntime,
};

let activeIpcClient: IpcClient = defaultIpcClient;

export function getIpcClient(): IpcClient {
  return activeIpcClient;
}

export function setIpcClient(client: IpcClient): void {
  activeIpcClient = client;
}

export function resetIpcClient(): void {
  activeIpcClient = defaultIpcClient;
}
