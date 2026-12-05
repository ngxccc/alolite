export const BIRTHDAY_OPTIONS: { value: string; label: string; code: number }[] = [
  { value: "Không hiện", label: "Không hiện", code: 0 },
  {
    value: "Hiện đầy đủ ngày, tháng, năm",
    label: "Hiện đầy đủ ngày, tháng, năm",
    code: 1,
  },
  { value: "Chỉ hiện ngày, tháng", label: "Chỉ hiện ngày, tháng", code: 2 },
];

export const ALLOW_MESSAGE_OPTIONS: { value: string; label: string; allowStranger: boolean }[] = [
  { value: "Tất cả mọi người", label: "Tất cả mọi người", allowStranger: true },
  { value: "Chỉ bạn bè", label: "Chỉ bạn bè", allowStranger: false },
];

export const ALLOW_CALL_OPTIONS: { value: string; label: string; code: number }[] = [
  { value: "Chỉ bạn bè", label: "Chỉ bạn bè", code: 2 },
  {
    value: "Bạn bè và người lạ từng liên hệ",
    label: "Bạn bè và người lạ từng liên hệ",
    code: 3,
  },
  { value: "Tất cả mọi người", label: "Tất cả mọi người", code: 4 },
];

export function labelToBirthdayCode(label: string): number {
  const match = BIRTHDAY_OPTIONS.find((item) => item.value === label);
  return match ? match.code : 0;
}

export function labelToAllowStrangerMessage(label: string): boolean {
  const match = ALLOW_MESSAGE_OPTIONS.find((item) => item.value === label);
  return match ? match.allowStranger : true;
}

export function labelToAllowStrangerCallCode(label: string): number {
  const match = ALLOW_CALL_OPTIONS.find((item) => item.value === label);
  return match ? match.code : 3;
}

export function normalizeSelectValue(
  current: string,
  options: readonly { value: string }[],
): string {
  if (options.some((item) => item.value === current)) {
    return current;
  }
  return options[0]?.value ?? current;
}

export function validateTwoFactorOtp(
  raw: string,
): { ok: true; code: string } | { ok: false; error: string } {
  const code = raw.trim();
  if (!code) {
    return { ok: false, error: "Vui lòng nhập mã OTP." };
  }
  if (!/^\d{4,8}$/.test(code)) {
    return { ok: false, error: "Mã OTP phải gồm từ 4 đến 8 chữ số." };
  }
  return { ok: true, code };
}

export function formatTwoFactorOtpPrompt(
  targetEnabled: boolean,
  maskedTarget: string | null,
  serverMessage: string | null,
): string {
  if (serverMessage && serverMessage.trim().length > 0) {
    return serverMessage.trim();
  }
  const action = targetEnabled ? "bật" : "tắt";
  if (maskedTarget && maskedTarget.trim().length > 0) {
    return `Nhập mã OTP được gửi tới ${maskedTarget.trim()} để ${action} bảo mật hai lớp (2FA).`;
  }
  return `Nhập mã OTP xác thực để ${action} bảo mật hai lớp (2FA).`;
}
