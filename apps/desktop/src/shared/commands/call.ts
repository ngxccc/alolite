import { getIpcClient } from "@/shared/api/ipc";
import type { AudioDeviceList, CameraDeviceInfo } from "@/shared/types/ipc.generated";

export function answerCall(accept: boolean): Promise<void> {
  return getIpcClient().answerCall(accept);
}

export function endCall(): Promise<void> {
  return getIpcClient().endCall();
}

export function setCallMuted(muted: boolean): Promise<void> {
  return getIpcClient().setCallMuted(muted);
}

export function setCallCameraEnabled(enabled: boolean): Promise<void> {
  return getIpcClient().setCallCameraEnabled(enabled);
}

export function setCallScreenShareEnabled(enabled: boolean): Promise<void> {
  return getIpcClient().setCallScreenShareEnabled(enabled);
}

export function listCameraDevices(): Promise<CameraDeviceInfo[]> {
  return getIpcClient().listCameraDevices();
}

export function listAudioDevices(): Promise<AudioDeviceList> {
  return getIpcClient().listAudioDevices();
}

export function startCallMicTest(
  micId: string | null,
  autoMic: boolean,
  micPct: number,
): Promise<void> {
  return getIpcClient().startCallMicTest(micId, autoMic, micPct);
}

export function stopCallMicTest(): Promise<void> {
  return getIpcClient().stopCallMicTest();
}
