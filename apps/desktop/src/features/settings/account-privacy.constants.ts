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
