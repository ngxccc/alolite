import { getIpcClient } from "@/shared/api/ipc";
import {
  formatCoreErrorReason,
  VI_AUTH_ERRORS,
  VI_CORE_ERRORS,
  VI_PHONE_SYNC_STAGES,
} from "@/shared/i18n/vi";
import type { CoreEventDto } from "@/shared/types/ipc.generated";
import { clearPendingOpenThreadIfUnresolved } from "../deep-link";
import { resetAccountSession } from "../session-reset";
import { useAuthStore } from "../use-auth-store";
import { useChatStore } from "../use-chat-store";
import { useContactsStore } from "../use-contacts-store";
import { useMediaCacheStore } from "../use-media-cache-store";
import { usePickerCatalogStore } from "../use-picker-catalog-store";
import { useSettingsStore } from "../use-settings-store";
import { useUIStore } from "../use-ui-store";

export function handleAuthAndSyncEvent(event: CoreEventDto): boolean {
  const auth = useAuthStore.getState();
  const ui = useUIStore.getState();
  const chat = useChatStore.getState();
  const contacts = useContactsStore.getState();
  const media = useMediaCacheStore.getState();
  const catalog = usePickerCatalogStore.getState();

  switch (event.type) {
    case "QrReady":
      auth.setQrReady(event.payload.qr_data_url || null);
      return true;

    case "QrScanned":
      auth.setQrScanned(event.payload.name, event.payload.avatar);
      return true;

    case "QrExpired": {
      const copy = VI_AUTH_ERRORS[event.payload.reason];
      auth.setQrExpired(`${copy.title}: ${copy.detail}`);
      return true;
    }

    case "LoginSuccess": {
      const switchingAccount = Boolean(auth.uin && auth.uin !== event.payload.uin);
      if (switchingAccount) {
        resetAccountSession();
      }
      auth.setLoggedIn({
        uin: event.payload.uin,
        displayName: event.payload.name,
        avatar: event.payload.avatar,
      });
      chat.hydrateDrafts(event.payload.uin);
      auth.setSavedAccounts(
        auth.savedAccounts.map((a) => ({
          ...a,
          is_current: a.uin === event.payload.uin,
        })),
      );
      void auth.refreshSavedAccounts();
      ui.setStatusMessage("Đã đăng nhập");
      ui.showToast(`Chào mừng ${event.payload.name}`, "success");
      return true;
    }

    case "LoginFailed": {
      const copy = VI_AUTH_ERRORS[event.payload.reason];
      const msg = `${copy.title}: ${copy.detail}`;
      auth.setLoginProgress(false, msg);
      ui.setStatusMessage(msg);
      return true;
    }

    case "CaptchaRequired":
      auth.setCaptcha(event.payload.token, event.payload.captcha_img);
      return true;

    case "LoggedOut":
    case "SessionExpired":
      auth.setLoggedOut();
      resetAccountSession();
      ui.setStatusMessage(
        event.type === "SessionExpired"
          ? event.payload.message || VI_CORE_ERRORS[event.payload.code]
          : "Đã đăng xuất",
      );
      return true;

    case "AccountSwitched": {
      auth.setLoggedIn({
        uin: event.payload.uin,
        displayName: event.payload.name,
        avatar: event.payload.avatar,
      });
      auth.setSavedAccounts(
        auth.savedAccounts.map((a) => ({
          ...a,
          is_current: a.uin === event.payload.uin,
        })),
      );
      void auth.refreshSavedAccounts();
      resetAccountSession();
      chat.hydrateDrafts(event.payload.uin);
      contacts.setContactAliases(event.payload.contact_aliases);
      chat.setThreads(event.payload.threads);
      chat.selectThread(null);
      ui.setStatusMessage(`Đã chuyển sang tài khoản ${event.payload.name}`);
      ui.showToast(`Đã chuyển sang ${event.payload.name}`, "success");
      return true;
    }

    case "SessionUnreachable": {
      const msg = event.payload.message || VI_CORE_ERRORS[event.payload.code];
      ui.setStatusMessage(`Mất kết nối tạm thời: ${msg}`);
      ui.showToast(msg, "info");
      return true;
    }

    case "LocalDataWiped":
      chat.clearAllMessagesLocal();
      media.resetMediaCache();
      catalog.resetPickerCatalog();
      ui.showToast("Đã xóa dữ liệu tin nhắn cục bộ", "info");
      ui.setStatusMessage("Đã xóa dữ liệu tin nhắn cục bộ");
      void getIpcClient().refreshThreads(false);
      return true;

    case "AppDataReset":
      auth.setLoggedOut();
      resetAccountSession();
      ui.showToast("Đã đặt lại toàn bộ dữ liệu ứng dụng", "info");
      ui.setStatusMessage("Đã đặt lại toàn bộ dữ liệu ứng dụng");
      return true;

    case "StatusUpdate":
      ui.setStatusMessage(event.payload.message);
      return true;

    case "RefreshFinished": {
      const msg =
        event.payload.errors.length === 0
          ? `Đã làm mới ${event.payload.threads} hội thoại (${event.payload.messages} tin nhắn)`
          : `Làm mới ${event.payload.threads} hội thoại · ${event.payload.errors.length} lỗi`;
      ui.setStatusMessage(msg);
      if (event.payload.manual) ui.showToast(msg, "info");
      clearPendingOpenThreadIfUnresolved();
      return true;
    }

    case "SyncFinished": {
      const msg = event.payload.cancelled
        ? `Đã dừng đồng bộ (đã thêm ${event.payload.added} tin nhắn)`
        : `Đồng bộ hoàn tất: +${event.payload.added} tin nhắn`;
      chat.setIsSyncing(false);
      ui.setStatusMessage(msg);
      ui.showToast(msg, "info");
      return true;
    }

    case "PhoneSyncProgress":
      chat.setPhoneSyncRunning(true);
      chat.setPhoneSyncProgress({
        current: event.payload.progress,
        total: 100,
        stage: event.payload.status.trim() || VI_PHONE_SYNC_STAGES[event.payload.stage],
      });
      return true;

    case "PhoneSyncFinished": {
      const resolvedPhoneSyncErr = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.code
          ? VI_CORE_ERRORS[event.payload.code]
          : event.payload.error;
      const msg = event.payload.error
        ? `Đồng bộ điện thoại lỗi: ${resolvedPhoneSyncErr}`
        : event.payload.cancelled
          ? event.payload.added > 0
            ? `Đã dừng đồng bộ (${event.payload.added} tin nhắn)`
            : "Đã dừng đồng bộ điện thoại"
          : event.payload.added > 0
            ? `Đã đồng bộ ${event.payload.added} tin nhắn (${event.payload.active_threads} hội thoại)`
            : `Đồng bộ hoàn tất (${event.payload.active_threads} hội thoại)`;
      chat.setPhoneSyncRunning(false);
      chat.setPhoneSyncProgress({
        current: event.payload.error ? 0 : 1,
        total: 1,
        stage: msg,
      });
      if (event.payload.threads.length > 0) chat.setThreads(event.payload.threads);
      ui.showToast(msg, event.payload.error ? "error" : "info");
      return true;
    }

    case "MuteSnapshotSynced":
      useSettingsStore.getState().syncMuteSnapshot(event.payload.muted_threads);
      return true;

    case "MuteEventsReceived":
      useSettingsStore.getState().applyMuteEvents(event.payload.events);
      chat.applyMuteEvents(event.payload.events);
      return true;

    case "SettingsUpdated":
      useSettingsStore.getState().setSettings(event.payload.settings);
      if (!event.payload.settings.show_typing_indicator) {
        chat.clearAllTyping();
      }
      return true;

    case "NotificationAuthorization":
      if (event.payload.status_label ?? event.payload.error) {
        ui.setStatusMessage(event.payload.status_label ?? event.payload.error ?? "");
      }
      return true;

    case "UpdateCheckFinished":
      ui.setUpdateCheckFinished(
        event.payload.ok,
        event.payload.info ?? null,
        event.payload.error ?? null,
        event.payload.silent,
      );
      return true;

    case "UpdateDownloadStatus":
      ui.setUpdateDownloadStatus(event.payload.phase === "Downloading", event.payload.message);
      return true;

    case "UpdateDownloadProgress":
      ui.setUpdateDownloadProgress({
        downloaded: event.payload.downloaded,
        total: event.payload.total,
      });
      return true;

    case "UpdateAppliedAndRestarting":
      ui.setUpdateApplied(event.payload.version);
      return true;

    default:
      return false;
  }
}
