import type { CoreErrorCode } from "@/shared/types/ipc.generated";

export type PhoneSyncStage =
  | "waiting_confirmation"
  | "confirmed"
  | "compressing"
  | "uploading"
  | "downloading"
  | "decrypting"
  | "completed"
  | "rejected"
  | "failed";

export const VI_CORE_ERRORS: Record<CoreErrorCode, string> = {
  NotLoggedIn: "Bạn chưa đăng nhập.",
  CallAlreadyActive: "Đang có cuộc gọi khác.",
  InvalidInput: "Dữ liệu đầu vào không hợp lệ.",
  NotFound: "Không tìm thấy dữ liệu.",
  RateLimited: "Thao tác quá nhanh, vui lòng thử lại sau.",
  Network: "Lỗi kết nối mạng.",
  Protocol: "Lỗi giao thức với máy chủ.",
  Storage: "Lỗi lưu trữ cục bộ.",
  Internal: "Lỗi hệ thống nội bộ.",
};

export const VI_PHONE_SYNC_STAGES: Record<PhoneSyncStage, string> = {
  waiting_confirmation: "Đang chờ xác nhận trên điện thoại…",
  confirmed: "Đã xác nhận trên điện thoại!",
  compressing: "Đang nén dữ liệu tin nhắn…",
  uploading: "Đang tải dữ liệu lên…",
  downloading: "Đang tải gói đồng bộ…",
  decrypting: "Đang giải mã tin nhắn…",
  completed: "Đồng bộ hoàn tất.",
  rejected: "Bạn đã từ chối đồng bộ trên điện thoại.",
  failed: "Đồng bộ từ điện thoại thất bại.",
};
