import { invoke } from "@tauri-apps/api/core";
import type {
  AccountProfile,
  BankCardPayload,
  ChatMessage,
  ContactCardPayload,
  CoreBootstrapSnapshot,
  CreatePollRequest,
  GifItem,
  ListGroupBoardRequest,
  OutgoingMention,
  SaveGroupTopicRequest,
  SaveOneOnOneReminderRequest,
  SavePersonalTodoRequest,
  UpdateGroupPinsRequest,
} from "@/shared/types/ipc.generated";
import { call, dispatch, dispatchStrict, isTauriRuntime } from "./runtime";

export const messagingIpc = {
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
  reactMessage: (toId: string, isGroup: boolean, msg: ChatMessage, reaction: string) =>
    dispatch({
      type: "ReactMessage",
      payload: { to_id: toId, is_group: isGroup, msg, reaction },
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
      payload: { to_id: toId, gif, is_group: isGroup },
    }),
  sendBankCard: (threadId: string, isGroup: boolean, bankCard: BankCardPayload) =>
    dispatchStrict({
      type: "SendBankCard",
      payload: { thread_id: threadId, is_group: isGroup, bank_card: bankCard },
    }),
  sendContactCard: (threadId: string, isGroup: boolean, contactCard: ContactCardPayload) =>
    dispatchStrict({
      type: "SendContactCard",
      payload: { thread_id: threadId, is_group: isGroup, contact_card: contactCard },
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
};
