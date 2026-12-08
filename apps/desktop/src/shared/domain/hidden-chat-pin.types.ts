export type HiddenChatPinMode =
  | "verify_open"
  | "verify_reveal"
  | "verify_hide"
  | "set"
  | "change"
  | "reset";

export interface HiddenChatPinCopy {
  title: string;
  description: string;
  confirmLabel: string;
  destructive: boolean;
  needsCurrentPin: boolean;
  needsNewPin: boolean;
  newPinLabel: string | null;
}

export interface HiddenChatPinInput {
  currentPin?: string;
  pin?: string;
}

export interface HiddenChatPinPorts {
  verifyPin: (pin: string) => Promise<void>;
  setPin: (pin: string) => Promise<void>;
  resetPin: () => Promise<void>;
}

export type HiddenChatPinResult = { ok: true } | { ok: false; error: string };
