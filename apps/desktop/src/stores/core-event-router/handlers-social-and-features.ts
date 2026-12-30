import { formatBoardErrorMessage } from "@/shared/domain/board";
import { formatPollErrorMessage } from "@/shared/domain/polls";
import { resolveGroupThread } from "@/shared/domain/threads";
import { formatCoreErrorReason } from "@/shared/i18n/vi";
import type { CoreEventDto } from "@/shared/types/ipc.generated";
import { formatClockNow } from "@/shared/utils/text";
import { consumePendingDeepLinkPhoneLookup, navigateToThreadIfAllowed } from "../deep-link";
import { useAuthStore } from "../use-auth-store";
import { useBoardStore } from "../use-board-store";
import { useBusinessStore } from "../use-business-store";
import { useCallStore } from "../use-call-store";
import { useChatStore } from "../use-chat-store";
import { useContactsStore } from "../use-contacts-store";
import { fetchPollDetailOnce, usePollStore } from "../use-poll-store";
import { useUIStore } from "../use-ui-store";

export function handleSocialAndFeatureEvent(event: CoreEventDto): void {
  const ui = useUIStore.getState();
  const chat = useChatStore.getState();
  const contacts = useContactsStore.getState();

  switch (event.type) {
    case "PhoneLookupSuccess": {
      const profile = event.payload.profile;
      contacts.setPhoneLookupResult(profile);
      if (profile.friendship) {
        contacts.setFriendStatus(profile.user_id, profile.friendship);
      }
      if (consumePendingDeepLinkPhoneLookup(profile.phone)) {
        const existingThread = chat.threads.find((t) => !t.is_group && t.id === profile.user_id);
        if (
          existingThread &&
          (profile.friendship === "Friend" || existingThread.messages.length > 0)
        ) {
          navigateToThreadIfAllowed(existingThread);
        } else {
          ui.setProfileModalUser({
            userId: profile.user_id,
            name: profile.display_name || profile.zalo_name,
            avatar: profile.avatar,
          });
        }
      }
      return;
    }

    case "PhoneLookupFailed": {
      const msg = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.error;
      contacts.setPhoneLookupError(msg);
      if (consumePendingDeepLinkPhoneLookup()) {
        ui.showToast(msg, "error");
      }
      return;
    }

    case "FriendStatusChecked":
      contacts.setFriendStatus(event.payload.user_id, event.payload.status);
      if (event.payload.status !== "IncomingPending") {
        contacts.removeFriendRequest(event.payload.user_id);
      }
      if (event.payload.online) {
        contacts.setUserOnline(event.payload.user_id, event.payload.online);
      }
      return;

    case "FriendRequestsLoaded":
      contacts.setFriendRequests(event.payload);
      return;

    case "ContactAliasesSynced":
      contacts.setContactAliases(event.payload.aliases);
      return;

    case "ConversationLabelsSynced":
      chat.setConversationLabels(event.payload.snapshot);
      return;

    case "QuickMessagesSynced":
      useBusinessStore.getState().setQuickMessages(event.payload.snapshot);
      return;

    case "ServerAutoReplyRulesSynced":
      useBusinessStore.getState().setServerAutoReplyRules(event.payload.snapshot);
      return;

    case "Business": {
      const bizStore = useBusinessStore.getState();
      const bizEv = event.payload;
      switch (bizEv.type) {
        case "BizAccountLoaded": {
          const ownUin = useAuthStore.getState().uin;
          if (ownUin && bizEv.payload.profile.user_id === ownUin) {
            bizStore.setOwnBizProfile(bizEv.payload.profile, ownUin);
          }
          return;
        }
        case "CatalogsLoaded":
          bizStore.setCatalogs(bizEv.payload.page);
          return;
        case "CatalogMutated":
          bizStore.upsertCatalog(
            bizEv.payload.result.item,
            bizEv.payload.result.version_ls_catalog,
          );
          return;
        case "CatalogDeleted":
          bizStore.removeCatalog(bizEv.payload.catalog_id);
          return;
        case "ProductsLoaded":
          bizStore.setCatalogProducts(bizEv.payload.catalog_id, bizEv.payload.page);
          return;
        case "ProductMutated":
          bizStore.upsertProduct(bizEv.payload.result.item);
          return;
        case "ProductsDeleted":
          bizStore.removeProducts(bizEv.payload.catalog_id, bizEv.payload.result.deleted_ids);
          return;
        default:
          return;
      }
    }

    case "CallStateChanged":
      useCallStore.getState().applyCallState(event.payload);
      return;

    case "CallAudioLevels":
      useCallStore.getState().applyAudioLevels(event.payload);
      return;
    case "GroupScreenShareChanged":
      useCallStore.getState().applyGroupScreenShare(event.payload);
      return;
    case "GroupCallStateChanged":
      useCallStore.getState().applyGroupCallState(event.payload);
      return;

    case "PollCreated": {
      const { poll } = event.payload;
      usePollStore.getState().upsertPoll(poll);
      const targetThread = resolveGroupThread(chat.threadsById, poll.group_id);
      if (targetThread) {
        const now = formatClockNow();
        chat.reconcileSentMessageInThread(targetThread.id, {
          id: `poll_${poll.poll_id}`,
          kind: "poll",
          poll_id: poll.poll_id,
          sender: "Tôi",
          text: poll.question || "[Bình chọn]",
          time: now,
          is_outgoing: true,
          ts: poll.created_time > 0 ? poll.created_time : Date.now(),
        });
      }
      ui.showToast("Đã tạo bình chọn", "success");
      return;
    }

    case "PollDetailLoaded":
    case "PollUpdated":
      usePollStore.getState().upsertPoll(event.payload.poll);
      return;

    case "PollRealtimeUpdated": {
      const { update } = event.payload;
      usePollStore.getState().applyRealtimeUpdate(update);
      if (!update.detail && update.poll_id > 0) {
        void fetchPollDetailOnce(update.poll_id);
      }
      return;
    }

    case "PollLocked":
      usePollStore.getState().markPollLocked(event.payload.poll_id);
      ui.showToast("Đã khóa bình chọn", "info");
      return;

    case "PollShared":
      usePollStore.getState().setPending(event.payload.poll_id, false);
      ui.showToast("Đã chia sẻ bình chọn", "success");
      return;

    case "PollActionFailed": {
      const friendly = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : formatPollErrorMessage(event.payload.error);
      usePollStore.getState().recordActionFailure(event.payload.poll_id ?? null, friendly);
      if (event.payload.action !== "create_poll") {
        ui.showToast(friendly, "error");
      }
      return;
    }

    case "GroupBoardLoaded": {
      const { thread_id, topics, pinned_topics, board_version, total_count } = event.payload;
      useBoardStore
        .getState()
        .setGroupBoardLoaded(thread_id, topics, pinned_topics, board_version, total_count);
      return;
    }

    case "GroupRemindersLoaded":
      useBoardStore
        .getState()
        .mergeGroupReminders(event.payload.thread_id, event.payload.reminders);
      return;

    case "ReminderResponsesLoaded":
      useBoardStore.getState().setReminderResponses(event.payload.responses);
      return;

    case "OneOnOneRemindersLoaded":
      useBoardStore
        .getState()
        .setOneOnOneRemindersLoaded(event.payload.thread_id, event.payload.reminders);
      return;

    case "PersonalTodosLoaded":
      useBoardStore
        .getState()
        .setPersonalTodosLoaded(
          event.payload.todos,
          event.payload.scroll_id,
          event.payload.feature_disabled,
        );
      return;

    case "BoardActionFailed": {
      const friendly = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : formatBoardErrorMessage(event.payload.error);
      useBoardStore.getState().recordActionFailure(event.payload.scope_id ?? null, friendly);
      ui.showToast(friendly, "error");
      return;
    }

    default:
      return;
  }
}
