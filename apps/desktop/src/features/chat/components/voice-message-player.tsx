import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Pause, Play } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Slider } from "@/shared/ui/slider";
import {
  claimActiveVoicePlayer,
  formatVoiceDuration,
  isSafeVoiceAudioUrl,
  nextVoicePlaybackSpeed,
  releaseActiveVoicePlayer,
} from "@/features/chat/utils/voice-player";

interface VoiceMessagePlayerProps {
  src: string;
  durationSecs?: number;
}

export function VoiceMessagePlayer({ src, durationSecs = 0 }: VoiceMessagePlayerProps) {
  const playerId = useId();
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(durationSecs);
  const [speed, setSpeed] = useState<1 | 1.5 | 2>(1);
  const speedRef = useRef<1 | 1.5 | 2>(1);
  speedRef.current = speed;

  const pauseAudio = useCallback(() => {
    const audio = audioRef.current;
    if (audio && !audio.paused) {
      audio.pause();
    }
    setPlaying(false);
    releaseActiveVoicePlayer(playerId);
  }, [playerId]);

  useEffect(() => {
    if (!isSafeVoiceAudioUrl(src)) {
      audioRef.current = null;
      return;
    }
    const audio = new Audio(src);
    audio.playbackRate = speedRef.current;
    audioRef.current = audio;

    const onLoaded = () => {
      if (Number.isFinite(audio.duration) && audio.duration > 0) {
        setDuration(audio.duration);
      }
    };
    const onTimeUpdate = () => setCurrentTime(audio.currentTime);
    const onEnded = () => {
      setPlaying(false);
      setCurrentTime(0);
      releaseActiveVoicePlayer(playerId);
    };
    const onError = () => {
      setPlaying(false);
      releaseActiveVoicePlayer(playerId);
    };

    audio.addEventListener("loadedmetadata", onLoaded);
    audio.addEventListener("timeupdate", onTimeUpdate);
    audio.addEventListener("ended", onEnded);
    audio.addEventListener("error", onError);

    return () => {
      audio.removeEventListener("loadedmetadata", onLoaded);
      audio.removeEventListener("timeupdate", onTimeUpdate);
      audio.removeEventListener("ended", onEnded);
      audio.removeEventListener("error", onError);
      audio.pause();
      releaseActiveVoicePlayer(playerId);
      audioRef.current = null;
    };
  }, [src, playerId]);

  useEffect(() => {
    if (audioRef.current) {
      audioRef.current.playbackRate = speed;
    }
  }, [speed]);

  const togglePlay = () => {
    const audio = audioRef.current;
    if (!audio) return;
    if (playing) {
      pauseAudio();
    } else {
      claimActiveVoicePlayer(playerId, pauseAudio);
      setPlaying(true);
      void audio.play().catch(() => {
        setPlaying(false);
        releaseActiveVoicePlayer(playerId);
      });
    }
  };

  const maxDuration = duration > 0 ? duration : 1;

  return (
    <div className="flex w-60 items-center gap-2 rounded-lg border border-border bg-muted/40 px-2.5 py-2">
      <Button
        type="button"
        variant="secondary"
        size="icon-sm"
        aria-label={playing ? "Tạm dừng tin nhắn thoại" : "Phát tin nhắn thoại"}
        onClick={togglePlay}
        className="shrink-0 rounded-full"
      >
        {playing ? (
          <Pause className="h-3.5 w-3.5" aria-hidden="true" />
        ) : (
          <Play className="h-3.5 w-3.5" aria-hidden="true" />
        )}
      </Button>

      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Slider
          min={0}
          max={maxDuration}
          step={0.1}
          disabled={duration <= 0}
          aria-label="Tiến độ phát tin nhắn thoại"
          value={[Math.min(currentTime, maxDuration)]}
          onValueChange={(vals: unknown) => {
            const raw: unknown = Array.isArray(vals) ? vals[0] : vals;
            const next = typeof raw === "number" ? raw : Number(raw);
            if (Number.isFinite(next) && audioRef.current) {
              audioRef.current.currentTime = next;
              setCurrentTime(next);
            }
          }}
        />
        <div className="flex items-center justify-between text-[11px] text-muted-foreground tabular-nums">
          <span>{formatVoiceDuration(playing || currentTime > 0 ? currentTime : duration)}</span>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            aria-label={`Tốc độ phát ${speed}x`}
            onClick={() => setSpeed(nextVoicePlaybackSpeed(speed))}
            className="h-4 px-1 text-[10px] font-medium tabular-nums"
          >
            {speed}x
          </Button>
        </div>
      </div>
    </div>
  );
}
