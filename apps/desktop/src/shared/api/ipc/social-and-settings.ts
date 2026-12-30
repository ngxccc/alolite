import type {
  AppSettings,
  AutoReplyRule,
  BusinessCommand,
  DevDiagnosticsSnapshot,
  GroupSettings,
  ImportSummaryDto,
  LogCleanupRequest,
  LogCleanupSummary,
  QuickMessageCreateDraft,
  QuickMessageUpdateDraft,
  ServerAutoReplyDraft,
} from "@/shared/types/ipc.generated";
import type { RecentSearchEntry, RecentSearchState, UserProfileDetail } from "../ipc.types";
import { call, dispatch, dispatchStrict } from "./runtime";

export const socialAndSettingsIpc = {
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
  archiveThread: (threadId: string, isGroup: boolean, archived: boolean) =>
    dispatchStrict({
      type: "ArchiveThread",
      payload: { thread_id: threadId, is_group: isGroup, archived },
    }),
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
};
