import type { PhoneSyncStage } from "@/shared/types/ipc.generated";

export {
  formatCoreErrorReason,
  VI_AUTH_ERRORS,
  VI_CORE_ERROR_REASONS,
  VI_CORE_ERRORS,
} from "./error-dictionary";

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
