import { useEffect, useState } from "react";
import {
  ExternalLink,
  Mic,
  MicOff,
  Monitor,
  PhoneCall,
  PhoneOff,
  PictureInPicture2,
  SlidersHorizontal,
  Video,
  VideoOff,
} from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import type { AudioDeviceList, CallPhase, CameraDeviceInfo } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { CallAudioControls } from "@/shared/ui/call-audio-controls";
import {
  Popover,
  PopoverContent,
  PopoverHeader,
  PopoverTitle,
  PopoverTrigger,
} from "@/shared/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { formatCallDuration } from "@/shared/utils/text";
import { useCallStore, useMediaCacheStore, useUIStore } from "@/stores";
import { GroupCallGrid, type GroupCallParticipant } from "./group-call-grid";
import { VideoCallPip, isVideoCallPipVisible } from "./video-call-pip";

export function getCallStatusText(phase: CallPhase, elapsedSecs: number, isMuted = false): string {
  if (phase === "outgoing_ringing") {
    return "Đang đổ chuông…";
  }
  if (phase === "connecting") {
    return "Đang kết nối…";
  }
  if (phase === "ending") {
    return "Đang kết thúc…";
  }
  const duration = formatCallDuration(elapsedSecs);
  if (phase === "active" && isMuted) {
    return `Mic đang tắt · ${duration}`;
  }
  return `Đang trò chuyện · ${duration}`;
}

function CallAudioMeters({ devices }: { devices: AudioDeviceList }) {
  const selectedMicId = useCallStore((s) => s.selectedMicId);
  const selectedSpeakerId = useCallStore((s) => s.selectedSpeakerId);
  const autoMic = useCallStore((s) => s.autoMic);
  const autoSpeaker = useCallStore((s) => s.autoSpeaker);
  const micVolume = useCallStore((s) => s.micVolume);
  const speakerVolume = useCallStore((s) => s.speakerVolume);
  const micLevel = useCallStore((s) => s.micLevel);
  const speakerLevel = useCallStore((s) => s.speakerLevel);
  const micGainPct = useCallStore((s) => s.micGainPct);
  const speakerGainPct = useCallStore((s) => s.speakerGainPct);
  const setSelectedDevices = useCallStore((s) => s.setSelectedDevices);
  const setAudioConfig = useCallStore((s) => s.setAudioConfig);
  const showToast = useUIStore((s) => s.showToast);

  const handleMicChange = async (micId: string | null) => {
    const nextMic = micId ?? null;
    setSelectedDevices(nextMic, selectedSpeakerId);
    try {
      await useCallStore.getState().setCallDevices(nextMic, selectedSpeakerId);
    } catch (err) {
      console.error("Failed to change microphone:", err);
      showToast("Không thể đổi micro", "error");
    }
  };

  const handleSpeakerChange = async (speakerId: string | null) => {
    const nextSpeaker = speakerId ?? null;
    setSelectedDevices(selectedMicId, nextSpeaker);
    try {
      await useCallStore.getState().setCallDevices(selectedMicId, nextSpeaker);
    } catch (err) {
      console.error("Failed to change speaker:", err);
      showToast("Không thể đổi loa", "error");
    }
  };

  const handleAudioConfigChange = async (
    nextAutoMic: boolean,
    nextAutoSpeaker: boolean,
    nextMic: number,
    nextSpeaker: number,
  ) => {
    setAudioConfig(nextAutoMic, nextAutoSpeaker, nextMic, nextSpeaker);
    try {
      await useCallStore
        .getState()
        .setCallAudioConfig(nextAutoMic, nextAutoSpeaker, nextMic, nextSpeaker);
    } catch (err) {
      console.error("Failed to update call audio config:", err);
    }
  };

  const selectedMicDev =
    devices.inputs.find((d) => d.id === selectedMicId) ??
    devices.inputs.find((d) => d.is_default) ??
    devices.inputs[0];
  const selectedSpeakerDev =
    devices.outputs.find((d) => d.id === selectedSpeakerId) ??
    devices.outputs.find((d) => d.is_default) ??
    devices.outputs[0];

  const activeMicValue = selectedMicDev?.id ?? "default";
  const activeSpeakerValue = selectedSpeakerDev?.id ?? "default";

  return (
    <CallAudioControls
      devices={devices}
      micValue={activeMicValue}
      speakerValue={activeSpeakerValue}
      autoMic={autoMic}
      autoSpeaker={autoSpeaker}
      micPct={micVolume}
      speakerPct={speakerVolume}
      micGainPct={micGainPct}
      speakerGainPct={speakerGainPct}
      micLevel={micLevel}
      speakerLevel={speakerLevel}
      showSpeakerLevel
      idPrefix="active-call"
      onMicChange={(val) => void handleMicChange(val)}
      onSpeakerChange={(val) => void handleSpeakerChange(val)}
      onAutoMicChange={(checked) =>
        void handleAudioConfigChange(checked, autoSpeaker, micVolume, speakerVolume)
      }
      onAutoSpeakerChange={(checked) =>
        void handleAudioConfigChange(autoMic, checked, micVolume, speakerVolume)
      }
      onMicPctChange={(next) =>
        void handleAudioConfigChange(autoMic, autoSpeaker, next, speakerVolume)
      }
      onSpeakerPctChange={(next) =>
        void handleAudioConfigChange(autoMic, autoSpeaker, micVolume, next)
      }
    />
  );
}

function CallAudioSettingsPopover() {
  const showToast = useUIStore((s) => s.showToast);
  const selectedCameraId = useCallStore((s) => s.selectedCameraId);
  const [devicesOpen, setDevicesOpen] = useState(false);
  const [loadingDevices, setLoadingDevices] = useState(false);
  const [devices, setDevices] = useState<AudioDeviceList>({ inputs: [], outputs: [] });
  const [cameras, setCameras] = useState<CameraDeviceInfo[]>([]);

  const handleDevicesPopoverChange = async (open: boolean) => {
    setDevicesOpen(open);
    if (!open) {
      return;
    }
    setLoadingDevices(true);
    try {
      const [list, camList] = await Promise.all([
        getIpcClient().listAudioDevices(),
        getIpcClient().listCameraDevices(),
      ]);
      setDevices(list);
      setCameras(camList);
    } catch (err) {
      console.error("Failed to list call devices:", err);
      showToast("Không thể tải danh sách thiết bị cuộc gọi", "error");
    } finally {
      setLoadingDevices(false);
    }
  };

  const handleCameraChange = async (cameraId: string | null) => {
    try {
      await useCallStore.getState().setCallCameraDevice(cameraId);
    } catch (err) {
      console.error("Failed to change camera device:", err);
      showToast("Không thể đổi camera", "error");
    }
  };

  return (
    <Popover open={devicesOpen} onOpenChange={(open) => void handleDevicesPopoverChange(open)}>
      <PopoverTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label="Chọn thiết bị cuộc gọi"
            title="Thiết bị cuộc gọi"
            className="h-8 w-8"
          />
        }
      >
        <SlidersHorizontal className="h-4 w-4" aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent
        align="end"
        className="w-auto max-w-[min(36rem,calc(100vw-2rem))] min-w-80 gap-3 p-3.5"
      >
        <PopoverHeader>
          <PopoverTitle className="text-xs font-semibold">Thiết bị cuộc gọi</PopoverTitle>
        </PopoverHeader>
        {loadingDevices ? (
          <p className="text-xs text-muted-foreground">Đang tải thiết bị…</p>
        ) : devicesOpen ? (
          <>
            <CallAudioMeters devices={devices} />
            {cameras.length > 0 ? (
              <div className="flex flex-col gap-1 border-t border-border pt-2">
                <span className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
                  <Video className="h-3 w-3" aria-hidden="true" />
                  Camera
                </span>
                <Select
                  value={selectedCameraId ?? cameras[0]?.id ?? ""}
                  onValueChange={(val) => void handleCameraChange(val ? String(val) : null)}
                >
                  <SelectTrigger size="sm" className="w-full min-w-0" aria-label="Chọn camera">
                    <SelectValue placeholder="Camera mặc định">
                      {cameras.find((c) => c.id === (selectedCameraId ?? cameras[0]?.id))?.name ??
                        "Camera mặc định"}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent
                    align="start"
                    className="w-max max-w-[min(36rem,calc(100vw-2rem))] min-w-(--anchor-width)"
                  >
                    {cameras.map((cam) => (
                      <SelectItem key={cam.id} value={cam.id} title={cam.name}>
                        {cam.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            ) : null}
          </>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}

export function ActiveCallBar({
  groupParticipants,
}: {
  groupParticipants?: GroupCallParticipant[];
} = {}) {
  const phase = useCallStore((s) => s.phase);
  const peerId = useCallStore((s) => s.peerId);
  const peerName = useCallStore((s) => s.peerName);
  const peerAvatar = useCallStore((s) => s.peerAvatar);
  const isIncoming = useCallStore((s) => s.isIncoming);
  const isMuted = useCallStore((s) => s.isMuted);
  const isVideo = useCallStore((s) => s.isVideo);
  const isCameraEnabled = useCallStore((s) => s.isCameraEnabled);
  const isScreenSharing = useCallStore((s) => s.isScreenSharing);
  const isPip = useCallStore((s) => s.isPip);
  const pipDismissed = useCallStore((s) => s.pipDismissed);
  const nativePipOpen = useCallStore((s) => s.nativePipOpen);
  const setPip = useCallStore((s) => s.setPip);
  const setNativePipOpen = useCallStore((s) => s.setNativePipOpen);
  const peerMuted = useCallStore((s) => s.peerMuted);
  const groupScreenShareSharerId = useCallStore(
    (s) => s.groupScreenShare?.active_sharer_id ?? null,
  );
  const startedAtMs = useCallStore((s) => s.startedAtMs);
  const showToast = useUIStore((s) => s.showToast);

  const [elapsedSecs, setElapsedSecs] = useState(0);

  useEffect(() => {
    if (phase === "idle" || phase === "incoming_ringing") {
      return;
    }
    let active = true;
    let unlisten: (() => void) | null = null;
    void getIpcClient()
      .onCallPipClosed((restoreInApp) => {
        if (!active) {
          return;
        }
        const st = useCallStore.getState();
        st.setNativePipOpen(false);
        if (restoreInApp && (st.isVideo || st.isCameraEnabled)) {
          st.setPip(true);
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => undefined);

    return () => {
      active = false;
      unlisten?.();
    };
  }, [phase]);

  useEffect(() => {
    if (phase !== "active" || startedAtMs == null) {
      setElapsedSecs(0);
      return;
    }
    const update = () => {
      setElapsedSecs(Math.max(0, Math.floor((Date.now() - startedAtMs) / 1000)));
    };
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [phase, startedAtMs]);

  const avatarSrc = useMediaCacheStore((s) =>
    peerAvatar ? (s.mediaCache[peerAvatar] ?? peerAvatar) : null,
  );

  if (phase === "idle" || phase === "incoming_ringing") {
    return null;
  }

  const directionHint = isIncoming ? "Cuộc gọi đến" : "Cuộc gọi đi";
  const displayName = peerName || peerId || "Người dùng Zalo";
  const statusText = getCallStatusText(phase, elapsedSecs, isMuted);
  const pipVisible = isVideoCallPipVisible({
    phase,
    isPip,
    pipDismissed,
    isVideo,
    isCameraEnabled,
    nativePipOpen,
  });

  const handleToggleMute = async () => {
    try {
      await getIpcClient().setCallMuted(!isMuted);
    } catch (err) {
      console.error("Failed to toggle call mute:", err);
      showToast("Không thể đổi trạng thái mic", "error");
    }
  };

  const handleToggleScreenShare = async () => {
    try {
      await getIpcClient().setCallScreenShareEnabled(!isScreenSharing);
    } catch (err) {
      console.error("Failed to toggle screen share:", err);
      showToast("Không thể bật/tắt chia sẻ màn hình", "error");
    }
  };

  const handleToggleCamera = async () => {
    try {
      await getIpcClient().setCallCameraEnabled(!isCameraEnabled);
    } catch (err) {
      console.error("Failed to toggle camera:", err);
      showToast("Không thể bật/tắt camera", "error");
    }
  };

  const handleToggleNativePip = async () => {
    try {
      if (nativePipOpen) {
        await getIpcClient().closeCallPipWindow();
        setNativePipOpen(false);
      } else {
        await getIpcClient().openCallPipWindow(isVideo || isCameraEnabled);
        setNativePipOpen(true);
      }
    } catch (err) {
      console.error("Failed to toggle native call PiP window:", err);
      showToast("Không thể mở cửa sổ cuộc gọi nổi", "error");
    }
  };

  const handleEndCall = async () => {
    try {
      await getIpcClient().endCall();
    } catch (err) {
      console.error("Failed to end call:", err);
      showToast("Không thể kết thúc cuộc gọi", "error");
    }
  };

  return (
    <>
      <div
        role="region"
        aria-label="Thanh cuộc gọi đang hoạt động"
        title={directionHint}
        className="flex w-full shrink-0 items-center justify-between gap-3 border-b border-border bg-card px-4 py-2"
      >
        <div className="flex min-w-0 items-center gap-2.5">
          <UserAvatar
            id={peerId ?? "active-peer"}
            name={displayName}
            avatarUrl={avatarSrc}
            isGroup={false}
            size={36}
          />
          <div className="min-w-0">
            <div className="max-w-56 truncate text-xs font-semibold whitespace-nowrap text-foreground">
              {displayName}
            </div>
            <div
              className={`flex items-center gap-1.5 text-[11px] font-medium whitespace-nowrap tabular-nums ${
                isMuted ? "text-destructive" : "text-online"
              }`}
            >
              <PhoneCall className="h-3 w-3 shrink-0" aria-hidden="true" />
              <span>{statusText}</span>
              {peerMuted ? (
                <Badge
                  variant="secondary"
                  className="h-auto rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground"
                >
                  <MicOff className="h-2.5 w-2.5" aria-hidden="true" />
                  Đối phương tắt mic
                </Badge>
              ) : null}
            </div>
          </div>
        </div>

        <div className="ml-2 flex shrink-0 items-center gap-1.5">
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={isMuted ? "secondary" : "ghost"}
                  size="sm"
                  aria-label={isMuted ? "Bật mic" : "Tắt mic"}
                  aria-pressed={isMuted}
                  className="h-8 gap-1.5 px-2.5 text-xs"
                  disabled={phase !== "active" && phase !== "connecting"}
                  onClick={() => void handleToggleMute()}
                >
                  {isMuted ? (
                    <MicOff className="h-3.5 w-3.5 text-destructive" aria-hidden="true" />
                  ) : (
                    <Mic className="h-3.5 w-3.5" aria-hidden="true" />
                  )}
                  <span className="hidden md:inline">{isMuted ? "Bật mic" : "Tắt mic"}</span>
                </Button>
              }
            />
            <TooltipContent>{isMuted ? "Bật mic" : "Tắt mic"}</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={isCameraEnabled ? "secondary" : "ghost"}
                  size="icon"
                  aria-label={isCameraEnabled ? "Tắt camera" : "Bật camera"}
                  aria-pressed={isCameraEnabled}
                  className="h-8 w-8"
                  disabled={phase !== "active" && phase !== "connecting"}
                  onClick={() => void handleToggleCamera()}
                >
                  {isCameraEnabled ? (
                    <Video className="h-4 w-4 text-primary" aria-hidden="true" />
                  ) : (
                    <VideoOff className="h-4 w-4" aria-hidden="true" />
                  )}
                </Button>
              }
            />
            <TooltipContent>{isCameraEnabled ? "Tắt camera" : "Bật camera"}</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={nativePipOpen ? "secondary" : "ghost"}
                  size="icon"
                  aria-label={
                    nativePipOpen ? "Đóng cửa sổ cuộc gọi nổi" : "Tách ra cửa sổ nổi ngoài ứng dụng"
                  }
                  aria-pressed={nativePipOpen}
                  className="h-8 w-8"
                  onClick={() => void handleToggleNativePip()}
                >
                  <ExternalLink className="h-4 w-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>
              {nativePipOpen
                ? "Thu cửa sổ cuộc gọi nổi về ứng dụng"
                : "Tách ra cửa sổ nổi ngoài ứng dụng"}
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={isScreenSharing ? "secondary" : "ghost"}
                  size="icon"
                  aria-label={isScreenSharing ? "Dừng chia sẻ màn hình" : "Chia sẻ màn hình"}
                  aria-pressed={isScreenSharing}
                  className="h-8 w-8"
                  onClick={() => void handleToggleScreenShare()}
                >
                  <Monitor className="h-4 w-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>
              {isScreenSharing ? "Dừng chia sẻ màn hình" : "Chia sẻ màn hình"}
            </TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={pipVisible ? "secondary" : "ghost"}
                  size="icon"
                  aria-label={pipVisible ? "Ẩn cửa sổ video nổi" : "Hiện cửa sổ video nổi"}
                  aria-pressed={pipVisible}
                  className="h-8 w-8"
                  onClick={() => setPip(!pipVisible)}
                >
                  <PictureInPicture2 className="h-4 w-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>
              {pipVisible ? "Ẩn cửa sổ video nổi" : "Hiện cửa sổ video nổi"}
            </TooltipContent>
          </Tooltip>

          <CallAudioSettingsPopover />

          <Button
            type="button"
            variant="destructive"
            size="sm"
            aria-label="Kết thúc cuộc gọi"
            className="h-8 gap-1.5 px-3"
            onClick={() => void handleEndCall()}
          >
            <PhoneOff className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Kết thúc</span>
          </Button>
        </div>
      </div>
      {groupParticipants && groupParticipants.length > 0 && (
        <GroupCallGrid participants={groupParticipants} activeSharerId={groupScreenShareSharerId} />
      )}
      <VideoCallPip elapsedSecs={elapsedSecs} />
    </>
  );
}
