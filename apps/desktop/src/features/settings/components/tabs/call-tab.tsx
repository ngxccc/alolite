import { useEffect, useState } from "react";
import { Info, Mic, Volume2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { startIncomingRingtone } from "@/shared/lib/ringtone";
import type { AudioDeviceList } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { CallAudioControls } from "@/shared/ui/call-audio-controls";
import { Separator } from "@/shared/ui/separator";
import { Slider } from "@/shared/ui/slider";
import { useCallStore, useUIStore } from "@/stores";
import { SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";
import { CustomRingtoneControls } from "./call/custom-ringtone-controls";

export function CallTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const phase = useCallStore((s) => s.phase);
  const voiceCallSupported = useCallStore((s) => s.voiceCallSupported);
  const voiceCallReason = useCallStore((s) => s.voiceCallReason);
  const micLevel = useCallStore((s) => s.micLevel);
  const micGainPct = useCallStore((s) => s.micGainPct);
  const speakerGainPct = useCallStore((s) => s.speakerGainPct);
  const setCallDevices = useCallStore((s) => s.setCallDevices);
  const setCallAudioConfig = useCallStore((s) => s.setCallAudioConfig);

  const [devices, setDevices] = useState<AudioDeviceList>({ inputs: [], outputs: [] });
  const [testingMic, setTestingMic] = useState(false);

  useEffect(() => {
    void getIpcClient()
      .listAudioDevices()
      .then((list) => setDevices(list))
      .catch(() => undefined);
    return () => {
      void getIpcClient()
        .stopCallMicTest()
        .catch(() => undefined);
    };
  }, []);

  const handleMicSelect = (val: string) => {
    const nextMic = val || null;
    const nextSpk = settings.selected_speaker_device || null;
    void setCallDevices(nextMic, nextSpk).catch((err) => showToast(formatIpcError(err), "error"));
    updateSettings({ selected_mic_device: val });
    if (testingMic) {
      void getIpcClient()
        .startCallMicTest(nextMic, settings.auto_mic_agc, settings.mic_gain_percent)
        .catch(() => undefined);
    }
  };

  const handleSpeakerSelect = (val: string) => {
    const nextMic = settings.selected_mic_device || null;
    const nextSpk = val || null;
    void setCallDevices(nextMic, nextSpk).catch((err) => showToast(formatIpcError(err), "error"));
    updateSettings({ selected_speaker_device: val });
  };

  const handleToggleMicTest = async () => {
    if (testingMic) {
      setTestingMic(false);
      await getIpcClient()
        .stopCallMicTest()
        .catch(() => undefined);
      return;
    }
    try {
      await getIpcClient().startCallMicTest(
        settings.selected_mic_device || null,
        settings.auto_mic_agc,
        settings.mic_gain_percent,
      );
      setTestingMic(true);
    } catch {
      showToast("Không thể thử micro khi đang có cuộc gọi", "error");
    }
  };

  const handleAudioChange = (
    autoMic: boolean,
    autoSpk: boolean,
    micPct: number,
    spkPct: number,
  ) => {
    void setCallAudioConfig(autoMic, autoSpk, micPct, spkPct).catch((err) =>
      showToast(formatIpcError(err), "error"),
    );
    updateSettings({
      auto_mic_agc: autoMic,
      auto_speaker_agc: autoSpk,
      mic_gain_percent: micPct,
      speaker_gain_percent: spkPct,
    });
  };

  return (
    <>
      {!voiceCallSupported ? (
        <div
          role="status"
          className="mb-4 flex items-start gap-2 rounded-lg border border-border bg-muted/40 px-3 py-2.5 text-xs text-muted-foreground"
        >
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-foreground" aria-hidden="true" />
          <span>{voiceCallReason ?? "Gọi thoại hiện chưa hỗ trợ trên nền tảng này."}</span>
        </div>
      ) : null}

      <SectionHeading>Thiết bị & âm lượng cuộc gọi</SectionHeading>
      <SettingCard>
        <div className="px-4 py-3">
          <CallAudioControls
            devices={{
              inputs: [
                { id: "", name: "Mặc định hệ thống", kind: "input", is_default: true },
                ...devices.inputs,
              ],
              outputs: [
                { id: "", name: "Mặc định hệ thống", kind: "output", is_default: true },
                ...devices.outputs,
              ],
            }}
            micValue={settings.selected_mic_device}
            speakerValue={settings.selected_speaker_device}
            autoMic={settings.auto_mic_agc}
            autoSpeaker={settings.auto_speaker_agc}
            micPct={settings.mic_gain_percent}
            speakerPct={settings.speaker_gain_percent}
            micGainPct={testingMic ? micGainPct : settings.mic_gain_percent}
            speakerGainPct={speakerGainPct}
            micLevel={testingMic ? micLevel : 0}
            idPrefix="settings-call"
            onMicChange={handleMicSelect}
            onSpeakerChange={handleSpeakerSelect}
            onAutoMicChange={(checked) =>
              handleAudioChange(
                checked,
                settings.auto_speaker_agc,
                settings.mic_gain_percent,
                settings.speaker_gain_percent,
              )
            }
            onAutoSpeakerChange={(checked) =>
              handleAudioChange(
                settings.auto_mic_agc,
                checked,
                settings.mic_gain_percent,
                settings.speaker_gain_percent,
              )
            }
            onMicPctChange={(val) =>
              handleAudioChange(
                settings.auto_mic_agc,
                settings.auto_speaker_agc,
                val,
                settings.speaker_gain_percent,
              )
            }
            onSpeakerPctChange={(val) =>
              handleAudioChange(
                settings.auto_mic_agc,
                settings.auto_speaker_agc,
                settings.mic_gain_percent,
                val,
              )
            }
          />
        </div>
        <Separator />
        <SwitchRow
          label="Khử nhiễu AI"
          desc="Tự động lọc tiếng quạt, gõ phím và tạp âm nền khi gọi thoại"
          checked={settings.ai_noise_suppression}
          disabled={!voiceCallSupported}
          onChange={(v) => updateSettings({ ai_noise_suppression: v })}
        />
        <Separator />
        <div className="flex items-center justify-between gap-2 px-4 py-3">
          <div className="flex items-center gap-2 text-sm text-foreground">
            <Mic className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
            <span>Kiểm tra micro</span>
          </div>
          <Button
            type="button"
            variant={testingMic ? "secondary" : "outline"}
            size="sm"
            disabled={phase !== "idle" || !voiceCallSupported}
            onClick={() => void handleToggleMicTest()}
          >
            {testingMic ? "Dừng thử micro" : "Thử micro"}
          </Button>
        </div>
      </SettingCard>

      <SectionHeading>Nhạc chuông cuộc gọi đến</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Phát nhạc chuông khi có cuộc gọi đến"
          checked={settings.call_ringtone_enabled}
          onChange={(v) => updateSettings({ call_ringtone_enabled: v })}
        />
        <Separator />
        <div className="space-y-2 px-4 py-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm text-foreground">
              <Volume2 className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
              <span>Âm lượng chuông · {settings.call_ringtone_volume_percent}%</span>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!settings.call_ringtone_enabled}
              onClick={() =>
                void startIncomingRingtone({
                  enabled: true,
                  volumePct: settings.call_ringtone_volume_percent,
                  singleBurst: true,
                })
              }
            >
              Nghe thử
            </Button>
          </div>
          <Slider
            min={0}
            max={100}
            step={5}
            aria-label="Âm lượng nhạc chuông"
            disabled={!settings.call_ringtone_enabled}
            value={[settings.call_ringtone_volume_percent]}
            onValueChange={(v: number | readonly number[]) =>
              updateSettings({
                call_ringtone_volume_percent: Array.isArray(v) ? Number(v[0] ?? 0) : Number(v),
              })
            }
          />
        </div>
        <CustomRingtoneControls
          enabled={settings.call_ringtone_enabled}
          volumePct={settings.call_ringtone_volume_percent}
        />
      </SettingCard>
    </>
  );
}
