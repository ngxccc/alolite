import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AccountPrivacyPatch,
  AccountPrivacySettings,
  AppSettings,
  AudioDeviceList,
  CameraDeviceInfo,
  TwoFactorUpdateOutcome,
  UrlSafetyCheckResult,
} from "@/shared/types/ipc.generated";
import type { CallPipSnapshotDto } from "../ipc.types";
import { call, dispatch, dispatchStrict, isTauriRuntime } from "./runtime";

export const callsAndPlatformIpc = {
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
  setCallVolume: (micPct: number, speakerPct: number) =>
    dispatch({
      type: "SetCallVolume",
      payload: { mic_pct: micPct, speaker_pct: speakerPct },
    }),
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
