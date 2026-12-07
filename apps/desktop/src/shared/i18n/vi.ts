import type {
  AuthFailureReason,
  CoreErrorCode,
  CoreErrorReason,
  PhoneSyncStage,
} from "@/shared/types/ipc.generated";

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

export const VI_CORE_ERROR_REASONS: Record<CoreErrorReason, string> = {
  invalid_catalog_id: "ID danh mục không hợp lệ.",
  invalid_product_id: "ID sản phẩm không hợp lệ.",
  invalid_product_id_list: "Danh sách ID sản phẩm không hợp lệ.",
  invalid_product_name: "Tên sản phẩm không hợp lệ (không được để trống).",
  product_photo_limit_exceeded: "Danh sách ảnh sản phẩm không hợp lệ (tối đa {max} ảnh).",
  invalid_product_photo_account_id: "Định danh tài khoản không hợp lệ để tải ảnh sản phẩm.",
  invalid_product_photo_path: "Đường dẫn ảnh sản phẩm không hợp lệ (chỉ chấp nhận tệp thường).",
  invalid_product_photo_size:
    "Kích thước ảnh sản phẩm không hợp lệ (rỗng hoặc vượt quá {max_mb} MiB).",
  invalid_product_photo_format: "Định dạng ảnh không hợp lệ (chỉ hỗ trợ JPEG, PNG, WebP).",
  product_response_missing_data: "Lỗi giao thức: phản hồi sản phẩm từ máy chủ thiếu dữ liệu.",
  product_photo_upload_missing_url: "Lỗi giao thức: máy chủ không trả về URL ảnh sản phẩm.",
  product_photo_metadata_read_failed: "Không thể đọc thông tin tệp ảnh sản phẩm.",
  product_photo_read_failed: "Không thể đọc tệp ảnh sản phẩm.",
};

export function formatCoreErrorReason(
  reason: CoreErrorReason,
  params?: Record<string, string> | null,
): string {
  const template = VI_CORE_ERROR_REASONS[reason];
  if (!params) {
    return template;
  }
  return template.replace(/\{(\w+)\}/g, (match, key: string) =>
    Object.hasOwn(params, key) && typeof params[key] === "string" ? params[key] : match,
  );
}
