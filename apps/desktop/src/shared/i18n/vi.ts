import type { AuthFailureReason, CoreErrorCode } from "@/shared/types/ipc.generated";

export const VI_AUTH_ERRORS: Record<AuthFailureReason, { title: string; detail: string }> = {
  rejected: {
    title: "Đã từ chối đăng nhập",
    detail: "Bạn đã từ chối xác nhận trên điện thoại. Nhấn Thử lại để tạo mã QR mới.",
  },
  expired: {
    title: "Mã QR đã hết hạn",
    detail: "Mã QR đã hết hiệu lực. Nhấn Thử lại để tạo mã QR mới.",
  },
  invalid_credentials: {
    title: "Sai thông tin đăng nhập",
    detail: "Số điện thoại hoặc mật khẩu không đúng.",
  },
  captcha_required: {
    title: "Cần xác thực Captcha",
    detail: "Vui lòng nhập mã Captcha để tiếp tục.",
  },
  network: {
    title: "Lỗi kết nối mạng",
    detail: "Không thể kết nối tới máy chủ Zalo. Vui lòng kiểm tra mạng và thử lại.",
  },
  protocol: {
    title: "Lỗi máy chủ",
    detail: "Máy chủ trả về lỗi không mong muốn. Vui lòng thử lại sau.",
  },
  unknown: {
    title: "Đăng nhập thất bại",
    detail: "Đã xảy ra lỗi khi đăng nhập. Vui lòng thử lại.",
  },
};

export type PhoneSyncStage =
  | "waiting_confirmation"
  | "confirmed"
  | "compressing"
  | "uploading"
  | "downloading"
  | "decrypting"
  | "fetching_queue"
  | "syncing_threads"
  | "saving_history"
  | "completed"
  | "rejected"
  | "failed";

export const VI_CORE_ERRORS: Record<CoreErrorCode, string> = {
  NotLoggedIn: "Bạn chưa đăng nhập.",
  CallAlreadyActive: "Đang có cuộc gọi khác.",
  BusinessAccountRequired: "Tính năng này yêu cầu tài khoản zBusiness.",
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
  fetching_queue: "Đang nhận tin nhắn hàng đợi…",
  syncing_threads: "Đang đồng bộ hội thoại…",
  saving_history: "Đang lưu lịch sử tin nhắn…",
  completed: "Đồng bộ hoàn tất.",
  rejected: "Bạn đã từ chối đồng bộ trên điện thoại.",
  failed: "Đồng bộ từ điện thoại thất bại.",
};
