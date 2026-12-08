export interface StickerSpriteMetadata {
  spriteUrl: string | null;
  thumbUrl: string | null;
  totalFrames: number;
  durationMs: number;
  fps: number;
  fkey: number;
  ext: number;
  isAnimated: boolean;
  isNativeAnimatedWebp: boolean;
  isSpriteStrip: boolean;
}

export interface SpriteFrameStepResult {
  frameIndex: number;
  completedLoops: number;
  stopped: boolean;
}

export interface SpriteStripBackgroundStyle {
  backgroundImage: string;
  backgroundSize: string;
  backgroundPosition: string;
  backgroundRepeat: "no-repeat";
}
