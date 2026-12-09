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

export function setCallCameraDevice(cameraId: string | null): Promise<void> {
  return getIpcClient().setCallCameraDevice(cameraId);
}

export function setCallVideoPassthrough(enabled: boolean): Promise<void> {
  return getIpcClient().setCallVideoPassthrough(enabled);
}

export function subscribeCallVideoStream(
  preferH264Passthrough: boolean,
  onFrame: (bytes: Uint8Array) => void,
): Promise<() => void> {
  return getIpcClient().subscribeCallVideoStream(preferH264Passthrough, onFrame);
}

export function listAudioDevices(): Promise<AudioDeviceList> {
  return getIpcClient().listAudioDevices();
}

export function listCameraDevices(): Promise<CameraDeviceInfo[]> {
  return getIpcClient().listCameraDevices();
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
