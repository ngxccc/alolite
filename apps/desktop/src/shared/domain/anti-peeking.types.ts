export interface AntiPeekingPrefs {
  blurEnabled: boolean;
  autoOnUnfocus: boolean;
}

export interface AntiPeekingState extends AntiPeekingPrefs {
  windowBlurred: boolean;
  systemIdle?: boolean;
}
