import type { IpcClient } from "./ipc.types";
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
export { OCR_PROGRESS_EVENT } from "./ipc.constants";
import type { AutoReplyRule, ChatMessage, MessageDeleteTarget } from "@/shared/types/ipc.generated";
import {
  dispatch,
  dispatchStrict,
  formatIpcError,
  isTauriRuntime,
  setIpcErrorHandler,
} from "./ipc/runtime";
import { eventsAndCaptureIpc } from "./ipc/events-and-capture";
import { messagingIpc } from "./ipc/messaging";
import { socialAndSettingsIpc } from "./ipc/social-and-settings";
import { callsAndPlatformIpc } from "./ipc/calls-and-platform";

export { formatIpcError, isTauriRuntime, setIpcErrorHandler };

export const ipc = {
  dispatch,
  ...eventsAndCaptureIpc,
  ...messagingIpc,
  ...socialAndSettingsIpc,
  ...callsAndPlatformIpc,
  // Kept directly in ipc.ts so check:arch's ipc-strict-dispatch rule inspects them in place.
  forwardMessage: (targetId: string, targetIsGroup: boolean, msg: ChatMessage) =>
    dispatchStrict({
      type: "ForwardMessage",
      payload: { target_id: targetId, target_is_group: targetIsGroup, msg },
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
  pinThread: (threadId: string, isGroup: boolean, pin: boolean) =>
    dispatchStrict({
      type: "PinThread",
      payload: { thread_id: threadId, is_group: isGroup, pin },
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
  setContactAlias: (friendId: string, alias: string) =>
    dispatchStrict({
      type: "SetContactAlias",
      payload: { friend_id: friendId, alias },
    }),
  downloadFile: (url: string, fileName: string, downloadDir: string) =>
    dispatchStrict({
      type: "DownloadFile",
      payload: { url, file_name: fileName, download_dir: downloadDir },
    }),
  saveAutoreplyRules: (rules: AutoReplyRule[]) =>
    dispatchStrict({ type: "SaveAutoreplyRules", payload: { rules } }),
  startCall: (peerId: string, peerName?: string | null, peerAvatar?: string | null) =>
    dispatchStrict({
      type: "StartCall",
      payload: {
        peer_id: peerId,
        peer_name: peerName ?? null,
        peer_avatar: peerAvatar ?? null,
      },
    }),
  setCallDevices: (micId: string | null, speakerId: string | null) =>
    dispatchStrict({
      type: "SetCallDevices",
      payload: { mic_id: micId, speaker_id: speakerId },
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
