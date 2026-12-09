import { useCallback, useEffect, useState } from "react";
import { AlertCircle, RefreshCw } from "lucide-react";
import {
  fetchAccountSettings,
  formatIpcError,
  updateAccountPrivacySetting,
  updateTwoFactorSetting,
} from "@/shared/commands";
import { formatAntiPeekingShortcut } from "@/shared/domain/anti-peeking";
import type { HiddenChatPinMode } from "@/shared/domain/hidden-chat-pin";
import type { AccountPrivacyPatch } from "@/shared/types/ipc.generated";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
import { HiddenChatPinDialog } from "@/shared/ui/hidden-chat-pin-dialog";
import { Switch } from "@/shared/ui/switch";
import { useUIStore } from "@/stores";
import { cn } from "cn";
import {
  ALLOW_CALL_OPTIONS,
  ALLOW_MESSAGE_OPTIONS,
  BIRTHDAY_OPTIONS,
  labelToAllowStrangerCallCode,
  labelToAllowStrangerMessage,
  labelToBirthdayCode,
  normalizeSelectValue,
} from "../../account-privacy";
import { RowDivider, SectionHeading, SelectRow, SettingCard, SwitchRow } from "../primitives";
import { type TwoFactorOtpChallenge, TwoFactorOtpDialog } from "../two-factor-otp-dialog";
import type { SettingsTabProps } from "../types";

export function PrivacyTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const antiPeekingBlur = useUIStore((s) => s.antiPeekingBlur);
  const setAntiPeekingBlur = useUIStore((s) => s.setAntiPeekingBlur);
  const antiPeekingAutoOnUnfocus = useUIStore((s) => s.antiPeekingAutoOnUnfocus);
  const setAntiPeekingAutoOnUnfocus = useUIStore((s) => s.setAntiPeekingAutoOnUnfocus);
  const [pinDialogMode, setPinDialogMode] = useState<HiddenChatPinMode | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [pendingPatch, setPendingPatch] = useState<Partial<typeof settings>>({});
  const [syncError, setSyncError] = useState<string | null>(null);
  const [twoFactorEnabled, setTwoFactorEnabled] = useState<boolean | null>(null);
  const [twoFactorPending, setTwoFactorPending] = useState(false);
  const [otpChallenge, setOtpChallenge] = useState<TwoFactorOtpChallenge | null>(null);

  const effectiveSettings = { ...settings, ...pendingPatch };

  const syncFromServer = useCallback(
    async (manual: boolean) => {
      setSyncing(true);
      setSyncError(null);
      try {
        const remote = await fetchAccountSettings();
        if (remote.two_factor_enabled !== undefined && remote.two_factor_enabled !== null) {
          setTwoFactorEnabled(remote.two_factor_enabled);
        }
        if (manual) {
          showToast("Đã đồng bộ cài đặt quyền riêng tư từ máy chủ", "success");
        }
      } catch (err) {
        setSyncError(formatIpcError(err));
      } finally {
        setSyncing(false);
      }
    },
    [showToast],
  );

  useEffect(() => {
    void syncFromServer(false);
  }, [syncFromServer]);

  const applyServerPatch = async (
    patch: AccountPrivacyPatch,
    optimistic?: Partial<typeof settings>,
  ) => {
    setSyncError(null);
    if (optimistic) {
      setPendingPatch((prev) => ({ ...prev, ...optimistic }));
    }
    try {
      await updateAccountPrivacySetting(patch);
    } catch (err) {
      const msg = formatIpcError(err);
      setSyncError(msg);
      showToast(msg, "error");
    } finally {
      if (optimistic) {
        setPendingPatch((prev) => {
          const next = { ...prev };
          for (const k of Object.keys(optimistic) as (keyof typeof settings)[]) {
            delete next[k];
          }
          return next;
        });
      }
    }
  };

  const handleToggleTwoFactor = async (nextEnabled: boolean) => {
    if (twoFactorPending) return;
    setTwoFactorPending(true);
    setSyncError(null);
    try {
      const outcome = await updateTwoFactorSetting(nextEnabled, null);
      if (outcome.status === "completed") {
        setTwoFactorEnabled(outcome.enabled);
        showToast(
          outcome.enabled ? "Đã bật bảo mật hai lớp (2FA)" : "Đã tắt bảo mật hai lớp (2FA)",
          "success",
        );
      } else {
        setOtpChallenge({
          targetEnabled: outcome.target_enabled,
          message: outcome.message,
          maskedTarget: outcome.masked_target,
          expiresInSec: outcome.expires_in_sec,
        });
      }
    } catch (err) {
      const msg = formatIpcError(err);
      setSyncError(msg);
      showToast(msg, "error");
    } finally {
      setTwoFactorPending(false);
    }
  };

  return (
    <>
      <div className="mb-3 flex items-center justify-between gap-2 pr-4">
        <div className="text-base font-medium text-foreground">Trạng thái hoạt động</div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={syncing}
          onClick={() => void syncFromServer(true)}
        >
          <RefreshCw className={cn("h-3.5 w-3.5", syncing && "animate-spin")} aria-hidden="true" />
          <span>{syncing ? "Đang đồng bộ…" : "Đồng bộ máy chủ"}</span>
        </Button>
      </div>

      {syncError ? (
        <Alert variant="destructive" className="mb-3">
          <AlertCircle className="h-4 w-4" aria-hidden="true" />
          <AlertDescription>{syncError}</AlertDescription>
        </Alert>
      ) : null}

      <SettingCard>
        <SwitchRow
          label="Hiển thị trạng thái truy cập"
          checked={effectiveSettings.show_online_status}
          onChange={(v) =>
            void applyServerPatch({ show_online_status: v }, { show_online_status: v })
          }
        />
      </SettingCard>

      <SectionHeading>Tin nhắn & Cuộc gọi</SectionHeading>
      <SettingCard>
        <SwitchRow
          label='Hiển thị trạng thái "Đã xem"'
          checked={effectiveSettings.show_seen_status}
          onChange={(v) => void applyServerPatch({ show_seen_status: v }, { show_seen_status: v })}
        />
        <RowDivider />
        <SwitchRow
          label='Ẩn trạng thái "Đã xem" (cục bộ)'
          desc="Chặn gửi gói xác nhận đã xem đến người khác mà không đổi cài đặt trên máy chủ Zalo."
          checked={effectiveSettings.block_seen}
          disabled={!effectiveSettings.show_seen_status}
          onChange={(v) => updateSettings({ block_seen: v })}
        />
        <RowDivider />
        <SwitchRow
          label='Ẩn trạng thái "Đang soạn tin"'
          desc="Chặn gửi gói typing đến người khác (cục bộ)."
          checked={settings.block_typing}
          onChange={(v) => updateSettings({ block_typing: v })}
        />
        <RowDivider />
        <SwitchRow
          label='Ẩn trạng thái "Đã nhận"'
          desc="Chặn gửi xác nhận đã nhận tin (cục bộ)."
          checked={settings.block_delivered}
          onChange={(v) => updateSettings({ block_delivered: v })}
        />

        <RowDivider />
        <SwitchRow
          label="Hiển thị người khác đang soạn tin"
          desc="Hiển thị trạng thái khi đối phương hoặc thành viên nhóm đang nhập tin nhắn."
          checked={settings.show_typing_indicator}
          onChange={(v) => updateSettings({ show_typing_indicator: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Tự động xóa tham số theo dõi trong liên kết gửi đi"
          desc="Gọt bỏ utm_*, fbclid, gclid, si… khỏi các link Facebook, YouTube, TikTok, Shopee trước khi gửi (xử lý hoàn toàn cục bộ)."
          checked={settings.clean_outgoing_links}
          onChange={(v) => updateSettings({ clean_outgoing_links: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Ẩn danh tên tệp đính kèm khi gửi"
          desc="Thay tên tệp gốc bằng mã ngẫu nhiên (giữ nguyên phần mở rộng) trước khi tải lên."
          checked={settings.anonymise_file_names}
          onChange={(v) => updateSettings({ anonymise_file_names: v })}
        />
        <RowDivider />
        <SelectRow
          label="Cho phép nhắn tin từ"
          value={normalizeSelectValue(settings.allow_message_from, ALLOW_MESSAGE_OPTIONS)}
          onChange={(v) =>
            void applyServerPatch({
              allow_stranger_message: labelToAllowStrangerMessage(v),
            })
          }
          options={ALLOW_MESSAGE_OPTIONS}
        />
        <RowDivider />
        <SwitchRow
          label="Hiển thị tin nhắn từ người lạ trực tiếp"
          desc="Hiển thị ngay trong danh sách trò chuyện thay vì gom vào tin nhắn chờ."
          checked={effectiveSettings.show_stranger_msg_directly}
          onChange={(v) =>
            void applyServerPatch(
              { show_stranger_msg_directly: v },
              { show_stranger_msg_directly: v },
            )
          }
        />
        <RowDivider />
        <SelectRow
          label="Cho phép gọi điện từ"
          value={normalizeSelectValue(settings.allow_call_from, ALLOW_CALL_OPTIONS)}
          onChange={(v) =>
            void applyServerPatch({
              allow_stranger_call: labelToAllowStrangerCallCode(v),
            })
          }
          options={ALLOW_CALL_OPTIONS}
        />
        <RowDivider />
        <SwitchRow
          label="Hiển thị mục Trò chuyện lưu trữ"
          desc="Đồng bộ trạng thái lưu trữ hội thoại với tài khoản Zalo."
          checked={effectiveSettings.archived_chat_status}
          onChange={(v) =>
            void applyServerPatch({ archived_chat_status: v }, { archived_chat_status: v })
          }
        />
        <RowDivider />
        <SwitchRow
          label="Bật tin nhắn nhanh"
          desc="Đồng bộ trạng thái tính năng tin nhắn nhanh với tài khoản Zalo."
          checked={effectiveSettings.quick_messages_enabled}
          onChange={(v) =>
            void applyServerPatch({ quick_message_status: v }, { quick_messages_enabled: v })
          }
        />
        <RowDivider />
        <div className="flex min-h-11 items-center justify-between gap-4 px-4 py-3">
          <div className="min-w-0 flex-1">
            <div className="text-sm text-foreground">Mã PIN ẩn trò chuyện</div>
            <div className="mt-0.5 text-xs text-muted-foreground">
              {settings.hidden_chat_pin_configured
                ? "Đã thiết lập mã PIN 4 chữ số."
                : "Chưa thiết lập mã PIN."}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {settings.hidden_chat_pin_configured && (
              <Button variant="destructive" size="sm" onClick={() => setPinDialogMode("reset")}>
                Xoá PIN
              </Button>
            )}
            <Button
              variant={settings.hidden_chat_pin_configured ? "outline" : "default"}
              size="sm"
              onClick={() =>
                setPinDialogMode(settings.hidden_chat_pin_configured ? "change" : "set")
              }
            >
              {settings.hidden_chat_pin_configured ? "Đổi PIN" : "Đặt PIN"}
            </Button>
          </div>
        </div>
      </SettingCard>

      <SectionHeading>Cá nhân & Nguồn kết bạn</SectionHeading>
      <SettingCard>
        <SelectRow
          label="Hiển thị ngày sinh"
          value={normalizeSelectValue(settings.show_birthday, BIRTHDAY_OPTIONS)}
          onChange={(v) =>
            void applyServerPatch({
              show_birthday: labelToBirthdayCode(v),
            })
          }
          options={BIRTHDAY_OPTIONS}
        />
        <RowDivider />
        <SwitchRow
          label="Cho phép tìm kiếm qua số điện thoại"
          checked={effectiveSettings.allow_search_by_phone}
          onChange={(v) =>
            void applyServerPatch({ allow_search_by_phone: v }, { allow_search_by_phone: v })
          }
        />
        <RowDivider />
        <SwitchRow
          label="Cho phép kết bạn qua mã QR"
          checked={effectiveSettings.friend_src_qr}
          onChange={(v) => void applyServerPatch({ friend_src_qr: v }, { friend_src_qr: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Cho phép kết bạn qua nhóm chung"
          checked={effectiveSettings.friend_src_group}
          onChange={(v) => void applyServerPatch({ friend_src_group: v }, { friend_src_group: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Cho phép kết bạn qua danh thiếp"
          checked={effectiveSettings.friend_src_card}
          onChange={(v) => void applyServerPatch({ friend_src_card: v }, { friend_src_card: v })}
        />
        <RowDivider />
        <SwitchRow
          label='Cho phép hiển thị trong mục "Có thể bạn quen"'
          checked={effectiveSettings.display_on_recommend_friend}
          onChange={(v) =>
            void applyServerPatch(
              { display_on_recommend_friend: v },
              { display_on_recommend_friend: v },
            )
          }
        />
      </SettingCard>

      <SectionHeading>Chống nhìn trộm</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Làm mờ nội dung chống nhìn trộm"
          desc={`Làm mờ danh sách hội thoại và bong bóng tin nhắn; di chuột vào để xem rõ (${formatAntiPeekingShortcut()}).`}
          checked={antiPeekingBlur}
          onChange={setAntiPeekingBlur}
        />
        <RowDivider />
        <SwitchRow
          label="Tự động làm mờ khi rời cửa sổ"
          desc="Tự động làm mờ nội dung khi cửa sổ AloLite mất tiêu điểm, khóa màn hình hoặc không thao tác sau 3 phút."
          checked={antiPeekingAutoOnUnfocus}
          onChange={setAntiPeekingAutoOnUnfocus}
        />
      </SettingCard>

      <SectionHeading>Bảo mật tài khoản</SectionHeading>
      <SettingCard>
        <div className="flex min-h-11 items-center justify-between gap-4 px-4 py-3">
          <div className="min-w-0 flex-1">
            <div className="text-sm text-foreground">Bảo mật hai lớp (2FA)</div>
            <div className="mt-0.5 text-xs text-muted-foreground">
              Yêu cầu mã OTP xác thực khi đăng nhập trên thiết bị mới.
            </div>
          </div>
          <Switch
            size="lg"
            checked={twoFactorEnabled === true}
            disabled={twoFactorPending || syncing}
            onCheckedChange={(v) => void handleToggleTwoFactor(v)}
          />
        </div>
      </SettingCard>

      <HiddenChatPinDialog
        mode={pinDialogMode}
        onOpenChange={(open) => {
          if (!open) setPinDialogMode(null);
        }}
        onSuccess={(completedMode) => {
          if (completedMode === "reset") {
            showToast("Đã xoá mã PIN ẩn trò chuyện", "info");
          } else {
            showToast("Đã cập nhật mã PIN ẩn trò chuyện", "success");
          }
        }}
      />

      <TwoFactorOtpDialog
        challenge={otpChallenge}
        onOpenChange={(open) => {
          if (!open) setOtpChallenge(null);
        }}
        onCompleted={(enabled) => {
          setTwoFactorEnabled(enabled);
          showToast(
            enabled ? "Đã bật bảo mật hai lớp (2FA)" : "Đã tắt bảo mật hai lớp (2FA)",
            "success",
          );
        }}
      />
    </>
  );
}
