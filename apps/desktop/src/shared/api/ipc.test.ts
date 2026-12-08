import { describe, expect, it } from "bun:test";
import { formatIpcError } from "@/shared/api/ipc";
import { VI_CORE_ERROR_REASONS, VI_CORE_ERRORS } from "@/shared/i18n/error-dictionary";

describe("formatIpcError", () => {
  it("formats typed CoreErrorReason with parameter interpolation before raw message", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "product_photo_limit_exceeded",
        params: { max: "5" },
        message: "product photo limit exceeded",
      }),
    ).toBe("Danh sách ảnh sản phẩm không hợp lệ (tối đa 5 ảnh).");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_product_photo_size",
        params: { max_mb: "10" },
        message: "invalid product photo size",
      }),
    ).toBe("Kích thước ảnh sản phẩm không hợp lệ (rỗng hoặc vượt quá 10 MiB).");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_catalog_id",
        message: "invalid catalog id",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_catalog_id);
  });

  it("falls back to message when reason is unknown and ignores malformed params", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "unknown_future_reason",
        message: "Lỗi cụ thể từ server",
      }),
    ).toBe("Lỗi cụ thể từ server");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_catalog_id",
        params: ["not-a-record"],
        message: "invalid catalog id",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_catalog_id);
  });

  it("preserves non-empty message on structured CoreErrorDto without reason", () => {
    expect(formatIpcError({ code: "Network", message: "Mất kết nối máy chủ" })).toBe(
      "Mất kết nối máy chủ",
    );
  });

  it("falls back to VI_CORE_ERRORS when CoreErrorDto message is empty", () => {
    expect(formatIpcError({ code: "NotLoggedIn", message: "   " })).toBe(
      VI_CORE_ERRORS.NotLoggedIn,
    );
    expect(formatIpcError({ code: "BusinessAccountRequired" })).toBe(
      VI_CORE_ERRORS.BusinessAccountRequired,
    );
    expect(formatIpcError({ code: "RateLimited", message: "" })).toBe(VI_CORE_ERRORS.RateLimited);
  });

  it("falls back to VI_CORE_ERRORS.Internal for unrecognized plain objects", () => {
    expect(formatIpcError({})).toBe(VI_CORE_ERRORS.Internal);
    expect(formatIpcError({ code: "UnknownCode", message: "" })).toBe(VI_CORE_ERRORS.Internal);
  });

  it("maps newly migrated business CoreErrorReason variants from error-dictionary", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "auto_reply_time_range_invalid",
        message: "auto-reply time range must be 0/0 or start_time < end_time",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.auto_reply_time_range_invalid);
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_quick_message_media_json",
        message: "invalid quick message media_json: EOF",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_quick_message_media_json);
    expect(
      formatIpcError({
        code: "Protocol",
        reason: "catalog_response_missing_data",
        message: "protocol error: catalog mutation response missing item data",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.catalog_response_missing_data);
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_uid_list",
        message: "invalid UID list",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_uid_list);
  });

  it("preserves template placeholder when param value is blank", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "product_photo_limit_exceeded",
        params: { max: "   " },
        message: "too many photos",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.product_photo_limit_exceeded);
  });

  it("formats messaging and parameterized poll/attachment CoreErrorReason variants", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "poll_options_too_few",
        params: { min: "2" },
        message: "poll requires at least 2 options",
      }),
    ).toBe("Phương án bình chọn không hợp lệ: cần ít nhất 2 lựa chọn.");
    expect(
      formatIpcError({
        code: "Network",
        reason: "attachment_chunk_upload_failed",
        params: { chunk_id: "2", total_chunks: "5" },
        message: "chunk upload 2/5 failed",
      }),
    ).toBe("Tải lên phần 2/5 thất bại.");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "poll_group_inaccessible",
        params: { code: "161" },
        message: "poll group inaccessible",
      }),
    ).toBe("Nhóm không hợp lệ hoặc không thể truy cập (mã 161).");
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "forward_oa_unsupported",
        message: "forwarding Official Account (OA) messages is not supported",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.forward_oa_unsupported);
  });

  it("formats social, alias, session, and phone sync CoreErrorReason variants", () => {
    expect(
      formatIpcError({
        code: "Protocol",
        reason: "alias_update_failed",
        params: { code: "500" },
        message: "update contact alias failed (code=500)",
      }),
    ).toBe("Cập nhật biệt danh thất bại (mã 500).");
    expect(
      formatIpcError({
        code: "NotFound",
        reason: "phone_lookup_blocked_or_unregistered",
        message: "phone lookup blocked (code=216)",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.phone_lookup_blocked_or_unregistered);
    expect(
      formatIpcError({
        code: "Network",
        reason: "phone_sync_confirmation_timeout",
        message: "timed out waiting for phone sync confirmation (90s)",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.phone_sync_confirmation_timeout);
  });

  it("formats engine, call, maintenance, media, label, and PIN CoreErrorReason variants", () => {
    expect(
      formatIpcError({
        code: "NotFound",
        reason: "backup_archive_not_found",
        params: { path: "/tmp/backup.zl.zip" },
        message: "backup archive not found: /tmp/backup.zl.zip",
      }),
    ).toBe("Tệp sao lưu không tồn tại: /tmp/backup.zl.zip");
    expect(
      formatIpcError({
        code: "Network",
        reason: "file_download_http_error",
        params: { status: "404" },
        message: "file download failed with HTTP 404",
      }),
    ).toBe("Máy chủ trả về mã lỗi HTTP 404");
    expect(
      formatIpcError({
        code: "CallAlreadyActive",
        reason: "call_already_active",
        message: "another call is already active",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.call_already_active);
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "invalid_hidden_chat_pin",
        message: "hidden chat PIN must be exactly 4 digits",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.invalid_hidden_chat_pin);
  });

  it("formats desktop command clipboard, profile, and social moderation CoreErrorReason variants", () => {
    expect(
      formatIpcError({
        code: "InvalidInput",
        reason: "unsupported_image_source_scheme",
        params: { scheme: "ftp" },
        message: "unsupported image source scheme 'ftp:'",
      }),
    ).toBe("Không hỗ trợ nguồn ảnh 'ftp:'.");
    expect(
      formatIpcError({
        code: "Protocol",
        reason: "clipboard_image_http_error",
        params: { status: "403" },
        message: "clipboard image request failed with HTTP 403",
      }),
    ).toBe("Máy chủ trả về mã lỗi HTTP 403.");
    expect(
      formatIpcError({
        code: "Protocol",
        reason: "block_user_failed",
        message: "failed to block user",
      }),
    ).toBe(VI_CORE_ERROR_REASONS.block_user_failed);
  });

  it("handles standard Error instances and plain strings", () => {
    expect(formatIpcError(new Error("Lỗi bất ngờ"))).toBe("Lỗi bất ngờ");
    expect(formatIpcError("  Lỗi chuỗi  ")).toBe("Lỗi chuỗi");
  });
});
