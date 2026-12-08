import type {
  AuthFailureReason,
  CoreErrorCode,
  CoreErrorReason,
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

export const VI_CORE_ERROR_REASONS: Record<CoreErrorReason, string> = {
  invalid_catalog_id: "ID danh mục không hợp lệ.",
  invalid_catalog_name: "Tên danh mục không hợp lệ (không được để trống).",
  catalog_response_missing_data: "Lỗi giao thức: phản hồi danh mục từ máy chủ thiếu dữ liệu.",
  invalid_product_id: "ID sản phẩm không hợp lệ.",
  invalid_product_id_list: "Danh sách ID sản phẩm không hợp lệ.",
  invalid_product_name: "Tên sản phẩm không hợp lệ (không được để trống).",
  product_photo_limit_exceeded: "Danh sách ảnh sản phẩm không hợp lệ (tối đa {max} ảnh).",
  invalid_product_photo_account_id: "Định danh tài khoản không hợp lệ để tải ảnh sản phẩm.",
  invalid_product_photo_path: "Đường dẫn ảnh sản phẩm không hợp lệ (chỉ chấp nhận tệp thường).",
  invalid_product_photo_size:
    "Kích thước ảnh sản phẩm không hợp lệ (rỗng hoặc vượt quá {max_mb} MiB).",
  invalid_product_photo_format: "Định dạng ảnh không hợp lệ (chỉ hỗ trợ JPEG, PNG, WebP).",
  invalid_product_photo_url: "URL ảnh sản phẩm không hợp lệ.",
  invalid_product_photo_cdn_url:
    "URL ảnh sản phẩm không hợp lệ (chỉ chấp nhận HTTPS trên CDN ảnh Zalo).",
  product_response_missing_data: "Lỗi giao thức: phản hồi sản phẩm từ máy chủ thiếu dữ liệu.",
  product_photo_upload_missing_url: "Lỗi giao thức: máy chủ không trả về URL ảnh sản phẩm.",
  product_photo_metadata_read_failed: "Không thể đọc thông tin tệp ảnh sản phẩm.",
  product_photo_read_failed: "Không thể đọc tệp ảnh sản phẩm.",
  invalid_auto_reply_rule_id: "ID quy tắc trả lời tự động không hợp lệ.",
  auto_reply_content_empty: "Nội dung trả lời tự động không được để trống.",
  auto_reply_time_negative: "Thời gian bắt đầu và kết thúc không được âm.",
  auto_reply_time_range_invalid:
    "Khoảng thời gian phải để 0/0 (luôn bật) hoặc start_time < end_time.",
  invalid_auto_reply_scope: "Phạm vi áp dụng (scope) không hợp lệ.",
  auto_reply_recurrence_entry_empty: "Lịch lặp lại (recurrence) không được chứa mục trống.",
  auto_reply_uid_empty: "Danh sách người nhận (uids) không được chứa ID trống.",
  auto_reply_scope_requires_uids: "Phạm vi người nhận đã chọn yêu cầu ít nhất một UID.",
  auto_reply_scope_forbids_uids: "Phạm vi áp dụng này không hỗ trợ danh sách UID cụ thể.",
  auto_reply_response_missing_id: "Phản hồi tạo quy tắc trả lời tự động không chứa ID hợp lệ.",
  invalid_quick_message_keyword: "Từ khóa tin nhắn nhanh không hợp lệ (không được để trống).",
  invalid_quick_message_title: "Nội dung tin nhắn nhanh không hợp lệ (không được để trống).",
  invalid_quick_message_id: "ID tin nhắn nhanh không hợp lệ.",
  invalid_quick_message_id_list: "Danh sách ID tin nhắn nhanh không hợp lệ (không được để trống).",
  invalid_quick_message_media_json: "Định dạng media_json của tin nhắn nhanh không hợp lệ.",
  invalid_quick_message_sync_version: "Phiên bản đồng bộ tin nhắn nhanh không hợp lệ.",
  quick_message_response_missing_id: "Phản hồi máy chủ không chứa ID tin nhắn nhanh hợp lệ.",
  invalid_user_id: "ID người dùng không hợp lệ.",
  invalid_uid_list: "Danh sách UID không hợp lệ.",
  attachment_file_empty: "Tập tin rỗng (0 byte).",
  attachment_chunk_upload_failed: "Tải lên phần {chunk_id}/{total_chunks} thất bại.",
  invalid_conversation_id: "ID hội thoại không hợp lệ.",
  invalid_contact_card_id: "ID danh thiếp không hợp lệ.",
  invalid_bank_card_info: "Thông tin thẻ ngân hàng không hợp lệ.",
  gif_preview_encode_failed: "Không thể tạo ảnh xem trước GIF.",
  invalid_history_cursor: "Yêu cầu con trỏ lịch sử tin nhắn hợp lệ.",
  session_missing_credentials: "Phiên đăng nhập thiếu thông tin xác thực.",
  invalid_poll_group_id: "Mã nhóm không hợp lệ.",
  invalid_poll_question: "Câu hỏi bình chọn không hợp lệ.",
  poll_options_too_few: "Phương án bình chọn không hợp lệ: cần ít nhất {min} lựa chọn.",
  poll_options_too_many: "Phương án bình chọn không hợp lệ: tối đa {max} lựa chọn.",
  invalid_poll_expiry: "Thời hạn bình chọn không hợp lệ.",
  poll_group_inaccessible: "Nhóm không hợp lệ hoặc không thể truy cập (mã {code}).",
  invalid_poll_id: "Mã bình chọn không hợp lệ.",
  invalid_poll_new_option: "Phương án mới không hợp lệ.",
  forward_oa_unsupported: "Không hỗ trợ chuyển tiếp tin nhắn Official Account (OA).",
  group_admin_delete_requires_group: "Xóa tin nhắn với quyền quản trị chỉ áp dụng cho nhóm.",
  group_admin_delete_recalled_unsupported: "Không thể xóa tin nhắn đã thu hồi bằng quyền quản trị.",
  invalid_delete_thread_anchor: "Xóa hội thoại yêu cầu thông tin tin nhắn neo hợp lệ.",
  not_logged_in: "Chưa đăng nhập tài khoản Zalo.",
  invalid_otp_code: "Mã OTP không được để trống.",
  invalid_phone_number: "Số điện thoại không hợp lệ (cần ít nhất 9 chữ số).",
  phone_lookup_blocked_or_unregistered:
    "Số điện thoại chưa đăng ký Zalo hoặc người dùng đã chặn tìm kiếm qua SĐT (mã 216).",
  phone_lookup_server_error: "Tìm kiếm số điện thoại thất bại (mã {code}).",
  phone_lookup_not_found: "Không tìm thấy tài khoản Zalo ứng với số điện thoại này.",
  user_profile_server_error: "Không tải được thông tin người dùng (mã {code}).",
  invalid_profile_dob: "Ngày sinh không hợp lệ (cần YYYY-MM-DD hoặc DD/MM/YYYY).",
  profile_name_empty: "Tên hiển thị không được để trống.",
  invalid_profile_gender: "Giới tính không hợp lệ.",
  contact_alias_empty: "Biệt danh không được để trống.",
  alias_limit_reached: "Danh sách biệt danh đã đạt giới hạn tối đa.",
  alias_rate_limited: "Thao tác quá nhanh, vui lòng thử lại sau.",
  alias_stranger_forbidden: "Không thể đặt biệt danh cho người lạ.",
  alias_update_failed: "Cập nhật biệt danh thất bại (mã {code}).",
  alias_remove_failed: "Xóa biệt danh thất bại (mã {code}).",
  sync_keys_missing: "Không tìm thấy khóa RSA cho phiên đồng bộ hiện tại.",
  sync_container_decompress_failed: "Không thể giải nén gói dữ liệu đồng bộ.",
  sync_chunk_decode_failed: "Không thể giải mã cấu trúc dữ liệu đồng bộ.",
  phone_sync_confirmation_timeout:
    "Hết thời gian chờ xác nhận trên điện thoại (90s) — không nhận được phản hồi từ thiết bị di động.",
  auto_reply_rule_fields_required: "Từ khóa và nội dung trả lời không được để trống.",
  call_mic_test_blocked_during_call: "Không thể kiểm tra micro trong khi đang có cuộc gọi.",
  voice_call_unsupported: "Gọi thoại hiện chưa hỗ trợ trên nền tảng này.",
  call_already_active: "Đang có một cuộc gọi khác đang diễn ra.",
  call_server_missing_id: "Máy chủ không trả về mã cuộc gọi hợp lệ.",
  no_incoming_call_ringing: "Không có cuộc gọi đến nào đang đổ chuông.",
  backup_archive_not_found: "Tệp sao lưu không tồn tại: {path}",
  import_path_not_found: "Đường dẫn không tồn tại: {path}",
  default_zalo_dir_not_found:
    "Không tìm thấy thư mục Zalo mặc định. Vui lòng nhập đường dẫn thủ công.",
  file_download_network_error: "Không thể kết nối tải tệp.",
  file_download_http_error: "Máy chủ trả về mã lỗi HTTP {status}",
  file_download_read_error: "Lỗi nhận dữ liệu tệp.",
  file_download_write_error: "Lỗi lưu tệp xuống máy.",
  label_name_empty: "Tên nhãn không được để trống.",
  invalid_hidden_chat_pin: "Mã PIN phải gồm đúng 4 chữ số.",
  multi_profile_name_empty: "Tên profile không được để trống.",
  image_path_empty: "Đường dẫn ảnh trống.",
  invalid_image_file_path: "Đường dẫn tệp ảnh không hợp lệ.",
  unsupported_image_source_scheme: "Không hỗ trợ nguồn ảnh '{scheme}:'.",
  clipboard_image_read_failed: "Không thể đọc tệp ảnh.",
  clipboard_image_download_failed: "Không thể tải ảnh để sao chép.",
  clipboard_image_http_error: "Máy chủ trả về mã lỗi HTTP {status}.",
  clipboard_image_decode_failed: "Không thể giải mã hình ảnh.",
  clipboard_write_failed: "Không thể sao chép ảnh vào clipboard.",
  block_user_failed: "Không thể chặn người dùng.",
  unblock_user_failed: "Không thể bỏ chặn người dùng.",
  remove_friend_failed: "Không thể xóa kết bạn.",
  report_user_failed: "Không thể gửi báo cáo.",
  session_changed: "Phiên đăng nhập đã thay đổi.",
  hidden_pin_update_failed: "Không thể cập nhật mã PIN.",
  hidden_pin_save_failed: "Không thể lưu mã PIN.",
  hidden_pin_reset_failed: "Không thể đặt lại mã PIN.",
  incorrect_hidden_chat_pin: "Mã PIN không đúng.",
  invalid_board_topic_id: "Mã nhóm hoặc mã mục bảng tin không hợp lệ.",
  invalid_reminder_id: "Mã nhắc hẹn không hợp lệ.",
  invalid_one_on_one_thread_id: "Mã hội thoại 1:1 không hợp lệ.",
  invalid_todo_id: "Mã việc cần làm không hợp lệ.",
  invalid_todo_status: "Trạng thái việc cần làm không hợp lệ.",
  quick_messages_load_failed: "Không thể tải danh sách tin nhắn nhanh.",
};

export function formatCoreErrorReason(
  reason: CoreErrorReason,
  params?: Record<string, string> | null,
): string {
  if (!Object.hasOwn(VI_CORE_ERROR_REASONS, reason)) {
    return VI_CORE_ERRORS.Internal;
  }
  const template = VI_CORE_ERROR_REASONS[reason];
  if (!params) {
    return template;
  }
  return template.replace(/\{(\w+)\}/g, (match, key: string) => {
    const value = Object.hasOwn(params, key) ? params[key] : undefined;
    return typeof value === "string" && value.trim().length > 0 ? value : match;
  });
}
