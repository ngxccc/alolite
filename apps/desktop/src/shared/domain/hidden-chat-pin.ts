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

const PIN_PATTERN = /^\d{4}$/;

export function isValidHiddenChatPin(raw: string): boolean {
  return PIN_PATTERN.test(raw.trim());
}

export function getHiddenChatPinCopy(mode: HiddenChatPinMode): HiddenChatPinCopy {
  switch (mode) {
    case "verify_open":
      return {
        title: "Nhập mã PIN để mở trò chuyện",
        description: "Hội thoại này đang được ẩn. Nhập mã PIN 4 chữ số để tiếp tục.",
        confirmLabel: "Xác nhận",
        destructive: false,
        needsCurrentPin: false,
        needsNewPin: true,
        newPinLabel: null,
      };
    case "verify_reveal":
      return {
        title: "Nhập mã PIN để xem hội thoại ẩn",
        description: "Nhập mã PIN 4 chữ số để hiển thị các hội thoại đã ẩn.",
        confirmLabel: "Xác nhận",
        destructive: false,
        needsCurrentPin: false,
        needsNewPin: true,
        newPinLabel: null,
      };
    case "verify_hide":
      return {
        title: "Nhập mã PIN ẩn trò chuyện",
        description: "Nhập mã PIN 4 chữ số để ẩn hội thoại này.",
        confirmLabel: "Xác nhận",
        destructive: false,
        needsCurrentPin: false,
        needsNewPin: true,
        newPinLabel: null,
      };
    case "set":
      return {
        title: "Đặt mã PIN ẩn trò chuyện",
        description: "Nhập mã PIN gồm 4 chữ số để bảo vệ các hội thoại đã ẩn.",
        confirmLabel: "Lưu",
        destructive: false,
        needsCurrentPin: false,
        needsNewPin: true,
        newPinLabel: "Mã PIN 4 chữ số",
      };
    case "change":
      return {
        title: "Đổi mã PIN ẩn trò chuyện",
        description: "Nhập mã PIN hiện tại và mã PIN mới gồm 4 chữ số.",
        confirmLabel: "Lưu",
        destructive: false,
        needsCurrentPin: true,
        needsNewPin: true,
        newPinLabel: "Mã PIN mới",
      };
    case "reset":
      return {
        title: "Xoá mã PIN ẩn trò chuyện",
        description: "Nhập mã PIN hiện tại để xác nhận xoá.",
        confirmLabel: "Xoá PIN",
        destructive: true,
        needsCurrentPin: true,
        needsNewPin: false,
        newPinLabel: null,
      };
  }
}

export async function executeHiddenChatPinAction(
  mode: HiddenChatPinMode,
  input: HiddenChatPinInput,
  ports: HiddenChatPinPorts,
): Promise<HiddenChatPinResult> {
  if (mode === "change" || mode === "reset") {
    const currentPin = (input.currentPin ?? "").trim();
    if (!isValidHiddenChatPin(currentPin)) {
      return { ok: false, error: "Mã PIN hiện tại phải gồm đúng 4 chữ số." };
    }
    try {
      await ports.verifyPin(currentPin);
    } catch {
      return { ok: false, error: "Mã PIN hiện tại không đúng." };
    }
    if (mode === "reset") {
      try {
        await ports.resetPin();
        return { ok: true };
      } catch {
        return { ok: false, error: "Không thể xoá mã PIN." };
      }
    }
  }

  const pin = (input.pin ?? "").trim();
  if (!isValidHiddenChatPin(pin)) {
    return {
      ok: false,
      error:
        mode === "change" ? "Mã PIN mới phải gồm đúng 4 chữ số." : "Mã PIN phải gồm đúng 4 chữ số.",
    };
  }

  if (mode === "set" || mode === "change") {
    try {
      await ports.setPin(pin);
      return { ok: true };
    } catch {
      return { ok: false, error: "Không thể lưu mã PIN." };
    }
  }

  try {
    await ports.verifyPin(pin);
    return { ok: true };
  } catch {
    return { ok: false, error: "Mã PIN không đúng." };
  }
}
