import type {
  CallStateSnapshot,
  GroupCallParticipant,
  GroupCallStateSnapshot,
  GroupScreenShareSnapshot,
} from "./types";
export type {
  CallStateSnapshot,
  GroupCallParticipant,
  GroupCallStateSnapshot,
  GroupScreenShareSnapshot,
} from "./types";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { CallPhase } from "@/shared/types/ipc.generated";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

interface CallStoreState {
  phase: CallPhase;
  callId: number | null;
  peerId: string | null;
  peerName: string | null;
  peerAvatar: string | null;
  isIncoming: boolean;
  isMuted: boolean;
  isHeld: boolean;
  isVideo: boolean;
  isCameraEnabled: boolean;
  isScreenSharing: boolean;
  isPip: boolean;
  pipDismissed: boolean;
  pipExpanded: boolean;
  pipFullView: boolean;
  nativePipOpen: boolean;
  hasRemoteVideo: boolean;
  hasLocalVideo: boolean;
  selectedCameraId: string | null;
  peerMuted: boolean;
  startedAtMs: number | null;
  endReason: string | null;
  selectedMicId: string | null;
  selectedSpeakerId: string | null;
  autoMic: boolean;
  autoSpeaker: boolean;
  micVolume: number;
  speakerVolume: number;
  micLevel: number;
  speakerLevel: number;
  micGainPct: number;
  speakerGainPct: number;
  voiceCallSupported: boolean;
  voiceCallReason: string | null;
  groupParticipants: GroupCallParticipant[];
  groupScreenShare: GroupScreenShareSnapshot | null;
  setGroupParticipants: (participants: GroupCallParticipant[]) => void;
  applyGroupCallState: (snapshot: GroupCallStateSnapshot) => void;
  applyGroupScreenShare: (snapshot: GroupScreenShareSnapshot) => void;
  applyCallState: (snap: CallStateSnapshot) => void;
  setVideoStreamActive: (isLocal: boolean, active: boolean) => void;
  applyAudioLevels: (levels: {
    mic_level: number;
    speaker_level: number;
    mic_gain_pct: number;
    speaker_gain_pct: number;
  }) => void;
  setVoiceCallSupport: (supported: boolean, reason: string | null) => void;
  setSelectedDevices: (micId: string | null, speakerId: string | null) => void;
  setSelectedCamera: (cameraId: string | null) => void;
  setPip: (pip: boolean) => void;
  setPipExpanded: (expanded: boolean) => void;
  setPipFullView: (fullView: boolean) => void;
  setNativePipOpen: (open: boolean) => void;
  setAudioConfig: (
    autoMic: boolean,
    autoSpeaker: boolean,
    micVolume: number,
    speakerVolume: number,
  ) => void;
  resetCall: () => void;

  startCall: (peerId: string, peerName: string | null, peerAvatar: string | null) => Promise<void>;
  startVideoCall: (
    peerId: string,
    peerName: string | null,
    peerAvatar: string | null,
  ) => Promise<void>;
  setCallCameraDevice: (cameraId: string | null) => Promise<void>;
  setCallDevices: (micId: string | null, speakerId: string | null) => Promise<void>;
  setCallAudioConfig: (
    autoMic: boolean,
    autoSpeaker: boolean,
    micPct: number,
    speakerPct: number,
  ) => Promise<void>;
}

export const useCallStore = create<CallStoreState>()(
  immer((set) => ({
    phase: "idle",
    callId: null,
    peerId: null,
    peerName: null,
    peerAvatar: null,
    isIncoming: false,
    isMuted: false,
    isHeld: false,
    isVideo: false,
    isCameraEnabled: false,
    isScreenSharing: false,
    isPip: false,
    pipDismissed: false,
    pipExpanded: false,
    pipFullView: false,
    nativePipOpen: false,
    hasRemoteVideo: false,
    hasLocalVideo: false,
    selectedCameraId: null,
    peerMuted: false,
    startedAtMs: null,
    endReason: null,
    selectedMicId: null,
    selectedSpeakerId: null,
    autoMic: true,
    autoSpeaker: true,
    micVolume: 100,
    speakerVolume: 100,
    micLevel: 0,
    speakerLevel: 0,
    micGainPct: 100,
    speakerGainPct: 100,
    voiceCallSupported: true,
    voiceCallReason: null,
    groupParticipants: [],
    groupScreenShare: null,

    setGroupParticipants: (participants) =>
      set((state) => {
        const activeSharer = state.groupScreenShare?.active_sharer_id ?? null;
        state.groupParticipants = activeSharer
          ? participants.map((p) => ({ ...p, isSharingScreen: p.id === activeSharer }))
          : participants;
      }),

    applyGroupCallState: (snapshot) =>
      set((state) => {
        if (snapshot.phase === "idle") {
          state.groupParticipants = [];
          state.groupScreenShare = null;
          return;
        }
        const activeSharer = state.groupScreenShare?.active_sharer_id ?? null;
        state.groupParticipants = snapshot.participants.map((p) => ({
          id: p.id,
          name: p.name,
          avatarUrl: p.avatar_url ?? null,
          muted: p.muted,
          isSharingScreen: activeSharer !== null ? p.id === activeSharer : p.is_sharing_screen,
        }));
      }),

    applyGroupScreenShare: (snapshot) =>
      set((state) => {
        const hasContext = Boolean(
          snapshot.group_id || snapshot.call_id || snapshot.active_sharer_id,
        );
        state.groupScreenShare = hasContext ? snapshot : null;
        const activeSharer = snapshot.active_sharer_id ?? null;
        for (const p of state.groupParticipants) {
          p.isSharingScreen = activeSharer !== null && p.id === activeSharer;
        }
      }),

    applyCallState: (snap) =>
      set((state) => {
        const callChanged = state.callId !== snap.call_id;
        state.phase = snap.phase;
        state.callId = snap.call_id ?? null;
        state.peerId = snap.peer_id ?? null;
        state.peerName = snap.peer_name ?? null;
        state.peerAvatar = snap.peer_avatar ?? null;
        state.isIncoming = snap.is_incoming;
        state.isMuted = snap.is_muted;
        state.isHeld = snap.is_held;
        state.isVideo = snap.is_video;
        state.isCameraEnabled = snap.is_camera_enabled;
        state.isScreenSharing = snap.is_screen_sharing;
        if (snap.phase === "idle" || snap.phase === "ending" || callChanged) {
          state.hasRemoteVideo = false;
          state.hasLocalVideo = false;
        } else if (!snap.is_camera_enabled && !snap.is_screen_sharing) {
          state.hasLocalVideo = false;
        }
        if (snap.phase === "idle" || callChanged) {
          state.isPip = false;
          state.pipDismissed = false;
          state.pipExpanded = false;
          state.pipFullView = false;
          state.nativePipOpen = false;
          state.groupParticipants = [];
          state.groupScreenShare = null;
        }
        state.peerMuted = snap.peer_muted;
        state.startedAtMs = snap.started_at_ms ?? null;
        state.endReason = snap.end_reason ?? null;
      }),

    setVideoStreamActive: (isLocal, active) =>
      set((state) => {
        if (active && (state.phase === "idle" || state.phase === "ending")) {
          return;
        }
        if (isLocal) {
          state.hasLocalVideo = active && (state.isCameraEnabled || state.isScreenSharing);
        } else {
          state.hasRemoteVideo = active;
        }
      }),

    applyAudioLevels: (levels) =>
      set((state) => {
        state.micLevel = levels.mic_level;
        state.speakerLevel = levels.speaker_level;
        state.micGainPct = levels.mic_gain_pct;
        state.speakerGainPct = levels.speaker_gain_pct;
      }),

    setVoiceCallSupport: (supported, reason) =>
      set((state) => {
        state.voiceCallSupported = supported;
        state.voiceCallReason = reason;
      }),

    setSelectedDevices: (micId, speakerId) =>
      set((state) => {
        state.selectedMicId = micId;
        state.selectedSpeakerId = speakerId;
      }),

    setSelectedCamera: (cameraId) =>
      set((state) => {
        state.selectedCameraId = cameraId;
      }),

    setPip: (pip) =>
      set((state) => {
        state.isPip = pip;
        state.pipDismissed = !pip;
        if (!pip) {
          state.pipFullView = false;
        }
      }),

    setPipExpanded: (expanded) =>
      set((state) => {
        state.pipExpanded = expanded;
      }),

    setPipFullView: (fullView) =>
      set((state) => {
        state.pipFullView = fullView;
      }),

    setNativePipOpen: (open) =>
      set((state) => {
        state.nativePipOpen = open;
        if (open) {
          state.pipFullView = false;
        }
      }),

    setAudioConfig: (autoMic, autoSpeaker, micVolume, speakerVolume) =>
      set((state) => {
        state.autoMic = autoMic;
        state.autoSpeaker = autoSpeaker;
        state.micVolume = micVolume;
        state.speakerVolume = speakerVolume;
      }),

    resetCall: () =>
      set((state) => {
        state.phase = "idle";
        state.callId = null;
        state.peerId = null;
        state.peerName = null;
        state.peerAvatar = null;
        state.isIncoming = false;
        state.isMuted = false;
        state.isHeld = false;
        state.isVideo = false;
        state.isCameraEnabled = false;
        state.isScreenSharing = false;
        state.isPip = false;
        state.pipDismissed = false;
        state.pipExpanded = false;
        state.pipFullView = false;
        state.nativePipOpen = false;
        state.hasRemoteVideo = false;
        state.hasLocalVideo = false;
        state.peerMuted = false;
        state.startedAtMs = null;
        state.endReason = null;
        state.micLevel = 0;
        state.speakerLevel = 0;
        state.groupParticipants = [];
        state.groupScreenShare = null;
      }),

    startCall: async (peerId, peerName, peerAvatar) => {
      try {
        await getIpcClient().startCall(peerId, peerName, peerAvatar);
      } catch (err) {
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    startVideoCall: async (peerId, peerName, peerAvatar) => {
      try {
        await getIpcClient().startVideoCall(peerId, peerName, peerAvatar);
      } catch (err) {
        useUIStore.getState().showToast(formatIpcError(err), "error");
      }
    },

    setCallCameraDevice: (cameraId) => {
      set((state) => {
        state.selectedCameraId = cameraId;
      });
      const curSettings = useSettingsStore.getState().settings;
      if (curSettings) {
        useSettingsStore.getState().setSettings({
          ...curSettings,
          selected_camera_device: cameraId ?? "",
        });
      }
      return getIpcClient().setCallCameraDevice(cameraId);
    },

    setCallDevices: (micId, speakerId) => {
      set((state) => {
        state.selectedMicId = micId;
        state.selectedSpeakerId = speakerId;
      });
      const curSettings = useSettingsStore.getState().settings;
      if (curSettings) {
        useSettingsStore.getState().setSettings({
          ...curSettings,
          selected_mic_device: micId ?? "",
          selected_speaker_device: speakerId ?? "",
        });
      }
      return getIpcClient().setCallDevices(micId, speakerId);
    },

    setCallAudioConfig: (autoMic, autoSpeaker, micPct, speakerPct) => {
      set((state) => {
        state.autoMic = autoMic;
        state.autoSpeaker = autoSpeaker;
        state.micVolume = micPct;
        state.speakerVolume = speakerPct;
      });
      const curSettings = useSettingsStore.getState().settings;
      if (curSettings) {
        useSettingsStore.getState().setSettings({
          ...curSettings,
          auto_mic_agc: autoMic,
          auto_speaker_agc: autoSpeaker,
          mic_gain_percent: micPct,
          speaker_gain_percent: speakerPct,
        });
      }
      return getIpcClient().setCallAudioConfig(autoMic, autoSpeaker, micPct, speakerPct);
    },
  })),
);
