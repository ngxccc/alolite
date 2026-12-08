import type { RingtoneOptions } from "./ringtone.types";
export type { RingtoneOptions } from "./ringtone.types";
const noop = (): void => undefined;

function getAudioContextCtor(): typeof AudioContext | undefined {
  if (typeof window === "undefined") {
    return undefined;
  }
  const win = window as unknown as {
    AudioContext?: typeof AudioContext;
    webkitAudioContext?: typeof AudioContext;
  };
  const ctor = win.AudioContext ?? win.webkitAudioContext;
  return typeof ctor === "function" ? ctor : undefined;
}

export function startIncomingRingtone(options?: RingtoneOptions): () => void {
  if (options?.enabled === false) {
    return noop;
  }
  const clampedVol = Math.max(0, Math.min(100, options?.volumePct ?? 80));
  if (clampedVol === 0) {
    return noop;
  }
  const AudioCtx = getAudioContextCtor();
  if (!AudioCtx) {
    return noop;
  }

  let ctx: AudioContext;
  try {
    ctx = new AudioCtx();
  } catch {
    return noop;
  }

  let stopped = false;
  const peakGain = 0.12 * (clampedVol / 100);
  const notes = [
    { freq: 783.99, offset: 0.0, dur: 0.2 },
    { freq: 659.25, offset: 0.18, dur: 0.2 },
    { freq: 783.99, offset: 0.36, dur: 0.2 },
    { freq: 1046.5, offset: 0.54, dur: 0.42 },
  ];
  const playBurst = () => {
    if (stopped || ctx.state === "closed") {
      return;
    }
    try {
      const base = ctx.currentTime;
      for (const n of notes) {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        const t0 = base + n.offset;
        osc.type = "triangle";
        osc.frequency.setValueAtTime(n.freq, t0);

        gain.gain.setValueAtTime(0.0001, t0);
        gain.gain.exponentialRampToValueAtTime(Math.max(0.0002, peakGain), t0 + 0.025);
        gain.gain.exponentialRampToValueAtTime(0.0001, t0 + n.dur);

        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(t0);
        osc.stop(t0 + n.dur + 0.02);
      }
    } catch {}
  };

  playBurst();
  if (options?.singleBurst) {
    const closeTimer = window.setTimeout(() => {
      stopped = true;
      if (ctx.state !== "closed") {
        void ctx.close().catch(noop);
      }
    }, 1100);
    return () => {
      stopped = true;
      window.clearTimeout(closeTimer);
      if (ctx.state !== "closed") {
        void ctx.close().catch(noop);
      }
    };
  }
  const intervalId = window.setInterval(playBurst, 2500);

  return () => {
    stopped = true;
    window.clearInterval(intervalId);
    if (ctx.state !== "closed") {
      void ctx.close().catch(noop);
    }
  };
}
