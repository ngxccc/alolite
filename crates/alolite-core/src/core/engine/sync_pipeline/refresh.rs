use super::transport::SyncTransport;
use super::{
    apply_pinned_refs_to_threads, merge_known_threads, MessageSyncPipeline, RefreshOutcome,
    SyncRefreshContext,
};
use crate::core::engine::merge_thread_headers;
use crate::core::engine::store_handle::{StoreError, StoreHandle};
use alolite_protocol::messaging::polling::{
    collect_cloud_refresh_group_ids, collect_known_preview_ids, finalize_bootstrap_threads,
    snapshot_newest_numeric_ids,
};
use alolite_protocol::messaging::threads::is_generic_thread_name;
use alolite_protocol::messaging::unread::merge_read_points;
use alolite_protocol::messaging::Thread;
use std::collections::HashMap;

fn stale_refresh_outcome(errors: Vec<String>) -> RefreshOutcome {
    RefreshOutcome {
        threads: Vec::new(),
        errors,
        mutes: None,
        mute_snapshot: None,
        pinned: None,
        aliases: None,
        mute_events: Vec::new(),
        hidden_chat_events: Vec::new(),
        pinned_events: Vec::new(),
        archived_chat_events: Vec::new(),
        sync_controls: Vec::new(),
        stale_epoch: true,
    }
}

struct RefreshPollPass {
    saw_reset: bool,
    poll_err: Option<anyhow::Error>,
    mute_events: Vec<alolite_protocol::messaging::unread::MuteControlEvent>,
    hidden_chat_events: Vec<alolite_protocol::messaging::threads::HiddenChatControlEvent>,
    pinned_events: Vec<alolite_protocol::messaging::threads::PinnedControlEvent>,
    archived_chat_events: Vec<alolite_protocol::messaging::threads::ArchivedChatControlEvent>,
    sync_controls: Vec<alolite_protocol::sync::MobileSyncControlEvent>,
}

impl MessageSyncPipeline {
    #[allow(
        clippy::too_many_arguments,
        reason = "borrows refresh sync primitives under the narrow cursor gate"
    )]
    async fn run_refresh_poll_passes<T: SyncTransport>(
        transport: &T,
        store: &StoreHandle,
        cursor_gate: &tokio::sync::Mutex<()>,
        poll_state: &tokio::sync::Mutex<alolite_protocol::messaging::polling::PollState>,
        uin: &str,
        epoch: u64,
        reload_poll_state_always: bool,
        list: &mut Vec<Thread>,
    ) -> Option<RefreshPollPass> {
        let mut saw_reset = false;
        let mut poll_err: Option<anyhow::Error> = None;
        let mut mute_events = Vec::new();
        let mut hidden_chat_events = Vec::new();
        let mut pinned_events = Vec::new();
        let mut archived_chat_events = Vec::new();
        let mut sync_controls = Vec::new();
        // Narrow cursor gate: released before slow `get_last_msgs` / `get_cloud_messages` /
        // `resolve_thread_names` catch-up so live `poll_once` ticks are never starved (INV-6).
        let _cursor_guard = cursor_gate.lock().await;
        let mut fresh_ps = if reload_poll_state_always {
            let mut loaded = store.load_poll_state_for(uin).await.unwrap_or_default();
            let current = poll_state.lock().await.clone();
            loaded.merge_monotonic(&current);
            loaded
        } else {
            let mut ps = poll_state.lock().await.clone();
            if ps.last_action_id == "1" {
                if let Some(loaded) = store.load_poll_state_for(uin).await {
                    ps.merge_monotonic(&loaded);
                }
            }
            ps
        };
        for _ in 0..3 {
            if !store.matches_account_epoch(uin, epoch) {
                return None;
            }
            let mut ps_local = fresh_ps.clone();
            match transport.get_chat_from_polling(&mut ps_local).await {
                Ok(batch) => {
                    fresh_ps.merge_monotonic(&ps_local);
                    batch.merge_into(list);
                    batch.merge_read_points_into(list);
                    if batch.has_reset {
                        saw_reset = true;
                        alolite_common::logger::log_error(
                            "polling::poll_new_messages",
                            "getChatFromPolling returned has_reset; using preview sync fallback",
                        );
                    }
                    sync_controls.extend(batch.sync_controls);
                    mute_events.extend(batch.mute_events);
                    hidden_chat_events.extend(batch.hidden_chat_events);
                    pinned_events.extend(batch.pinned_events);
                    archived_chat_events.extend(batch.archived_chat_events);
                    if !batch.more && !batch.has_reset {
                        break;
                    }
                }
                Err(e) => {
                    poll_err = Some(e);
                    break;
                }
            }
        }
        if poll_err.is_none() && store.matches_account_epoch(uin, epoch) {
            poll_state.lock().await.merge_monotonic(&fresh_ps);
        }
        Some(RefreshPollPass {
            saw_reset,
            poll_err,
            mute_events,
            hidden_chat_events,
            pinned_events,
            archived_chat_events,
            sync_controls,
        })
    }
    pub(in crate::core::engine) async fn refresh_threads<T: SyncTransport>(
        transport: &T,
        ctx: SyncRefreshContext<'_>,
        mut on_progress: impl FnMut(&str),
    ) -> RefreshOutcome {
        let SyncRefreshContext {
            store,
            cursor_gate,
            poll_state,
            known_threads,
            uin,
            send2me_id,
            now_unix,
            reload_poll_state_always,
        } = ctx;
        let epoch = store.current_epoch();
        if !store.matches_account_epoch(uin, epoch) {
            return stale_refresh_outcome(Vec::new());
        }
        on_progress("⏳ Đang làm mới danh bạ & nhóm từ máy chủ Zalo (1/3)…");
        let start_delete_seq = store.delete_seq();
        let mut list = store.load_cached_threads_for(uin).await;
        let mut errors = Vec::new();

        match transport.get_friends().await {
            Ok(friends) => merge_thread_headers(&mut list, friends, false),
            Err(e) => {
                alolite_common::logger::log_error("core::refresh_friends", &e.to_string());
                errors.push(format!("Danh bạ: {e}"));
            }
        }

        on_progress("⏳ Đang tải danh sách nhóm Zalo (2/3)…");
        match transport.get_groups().await {
            Ok(groups) => merge_thread_headers(&mut list, groups, true),
            Err(e) => {
                alolite_common::logger::log_error("core::refresh_groups", &e.to_string());
                errors.push(format!("Nhóm: {e}"));
            }
        }

        store
            .preload_account_history_for(uin, &mut list, StoreHandle::PRELOAD_MSGS)
            .await;

        on_progress(&format!(
            "⏳ Đang làm mới tin nhắn cho {} hội thoại (3/3)…",
            list.len()
        ));

        let Some(poll_pass) = Self::run_refresh_poll_passes(
            transport,
            store,
            cursor_gate,
            poll_state,
            uin,
            epoch,
            reload_poll_state_always,
            &mut list,
        )
        .await
        else {
            return stale_refresh_outcome(errors);
        };
        let RefreshPollPass {
            saw_reset,
            poll_err,
            mute_events,
            hidden_chat_events,
            pinned_events,
            archived_chat_events,
            sync_controls,
        } = poll_pass;

        if let Some(ref e) = poll_err {
            alolite_common::logger::log_error("core::refresh_poll", &e.to_string());
            errors.push(format!("Tin nhắn: {e}"));
        }

        Self::hydrate_previews_and_cloud(transport, &mut list, send2me_id, saw_reset).await;
        transport.resolve_thread_names(&mut list).await;
        Self::sync_unread_read_points(transport, &mut list, send2me_id).await;
        finalize_bootstrap_threads(&mut list, uin);
        let aliases = Self::fetch_and_apply_aliases(transport, &mut list, send2me_id).await;

        let (mutes, mute_snapshot) = match transport.get_mute_snapshot(now_unix).await {
            Ok(mute_snap) => {
                mute_snap.merge_into(&mut list);
                let mutes = mute_snap.authoritative.then(|| mute_snap.mutes.clone());
                (mutes, Some(mute_snap))
            }
            Err(e) => {
                alolite_common::logger::log_error("core::get_mute_snapshot", &e.to_string());
                (None, None)
            }
        };
        let pinned = match transport.get_pinned_refs().await {
            Ok(pinned_refs) => {
                apply_pinned_refs_to_threads(&pinned_refs, &mut list);
                Some(pinned_refs)
            }
            Err(e) => {
                alolite_common::logger::log_error("core::refresh_pinned", &e.to_string());
                None
            }
        };

        Self::strip_in_flight_deletions(store, start_delete_seq, &mut list);

        let ps_to_persist = if poll_err.is_none() && store.matches_account_epoch(uin, epoch) {
            Some(poll_state.lock().await.clone())
        } else {
            None
        };
        let list = match store
            .persist_refresh_for(uin, epoch, list, ps_to_persist)
            .await
        {
            Ok(returned) => returned,
            Err(StoreError::StaleEpoch) => return stale_refresh_outcome(errors),
            Err(StoreError::Storage(_)) => Vec::new(),
        };

        // Monotonic merge preserves threads added concurrently via `handle_ws_event_at_epoch` (INV-6).
        merge_known_threads(known_threads, &list);

        RefreshOutcome {
            threads: list,
            errors,
            mutes,
            mute_snapshot,
            pinned,
            aliases,
            mute_events,
            hidden_chat_events,
            pinned_events,
            archived_chat_events,
            sync_controls,
            stale_epoch: false,
        }
    }

    async fn hydrate_previews_and_cloud<T: SyncTransport>(
        transport: &T,
        list: &mut Vec<Thread>,
        send2me_id: &str,
        saw_reset: bool,
    ) {
        let pre_preview_newest = snapshot_newest_numeric_ids(list);
        if let Ok(preview_batch) = transport.get_last_msgs(&[]).await {
            preview_batch.merge_into(list);
            preview_batch.merge_read_points_into(list);
        }
        let known_ids = collect_known_preview_ids(list);
        for chunk in known_ids.chunks(25) {
            if let Ok(preview_batch) = transport.get_last_msgs(chunk).await {
                preview_batch.merge_into(list);
                preview_batch.merge_read_points_into(list);
            }
        }

        if !send2me_id.is_empty()
            && (saw_reset
                || list
                    .iter()
                    .find(|t| t.id == send2me_id)
                    .is_none_or(|t| t.messages.is_empty()))
        {
            if let Ok(cm_page) = transport
                .get_cloud_messages(send2me_id, "0", false, 50)
                .await
            {
                if let Some(t) = list.iter_mut().find(|t| t.id == send2me_id) {
                    cm_page.merge_into_thread(t);
                } else {
                    cm_page.merge_into_threads(list);
                }
            }
        }

        let target_group_ids =
            collect_cloud_refresh_group_ids(list, saw_reset, &pre_preview_newest);
        for gid in target_group_ids {
            if let Ok(cm_page) = transport.get_cloud_messages(&gid, "0", false, 50).await {
                if let Some(t) = list.iter_mut().find(|t| t.id == gid) {
                    cm_page.merge_into_thread(t);
                }
            }
        }
    }

    async fn sync_unread_read_points<T: SyncTransport>(
        transport: &T,
        list: &mut [Thread],
        send2me_id: &str,
    ) {
        for t in list.iter_mut() {
            t.unread.observe(&t.messages);
        }
        let mut unread_group_ids = Vec::new();
        let mut unread_user_ids = Vec::new();
        for t in list.iter() {
            if !t.unread.has_badge() {
                continue;
            }
            if t.is_group {
                let bare = alolite_protocol::wire::strip_group_prefix(&t.id);
                if !bare.is_empty() {
                    unread_group_ids.push(bare.to_string());
                }
            } else if t.id != send2me_id && !t.id.is_empty() {
                unread_user_ids.push(t.id.clone());
            }
        }
        if unread_group_ids.is_empty() && unread_user_ids.is_empty() {
            return;
        }
        let g_chunks: Vec<&[String]> = unread_group_ids.chunks(50).collect();
        let u_chunks: Vec<&[String]> = unread_user_ids.chunks(50).collect();
        let batch_count = g_chunks.len().max(u_chunks.len());
        for idx in 0..batch_count {
            let g_slice = g_chunks.get(idx).copied().unwrap_or(&[]);
            let u_slice = u_chunks.get(idx).copied().unwrap_or(&[]);
            match transport.get_last_seen(g_slice, u_slice).await {
                Ok(raw) => merge_read_points(list, &raw),
                Err(e) => {
                    alolite_common::logger::log_error("core::get_last_seen", &e.to_string());
                }
            }
        }
    }

    async fn fetch_and_apply_aliases<T: SyncTransport>(
        transport: &T,
        list: &mut [Thread],
        send2me_id: &str,
    ) -> Option<HashMap<String, String>> {
        match transport.get_contact_aliases().await {
            Ok(map) => {
                alolite_protocol::social::aliases::apply_contact_aliases_to_threads(
                    list, &map, send2me_id,
                );
                for t in list.iter_mut() {
                    let is_cloud = !send2me_id.is_empty() && t.id == send2me_id;
                    if !t.is_group
                        && !is_cloud
                        && !t.name.contains("Cloud của tôi")
                        && !map.contains_key(&t.id)
                        && !t.name.is_empty()
                        && !is_generic_thread_name(&t.name)
                    {
                        if !t.presentation.last_outgoing
                            && (t.presentation.last_sender_id.is_empty()
                                || t.presentation.last_sender_id == t.id)
                        {
                            t.presentation.last_sender = t.name.clone();
                        }
                        for msg in &mut t.messages {
                            if !msg.is_outgoing && msg.sender_id.as_deref() == Some(t.id.as_str()) {
                                msg.sender = t.name.clone();
                            }
                        }
                    }
                }
                Some(map)
            }
            Err(e) => {
                alolite_common::logger::log_error("core::refresh_aliases", &e.to_string());
                None
            }
        }
    }

    fn strip_in_flight_deletions(
        store: &StoreHandle,
        start_delete_seq: u64,
        list: &mut Vec<Thread>,
    ) {
        let deleted_in_flight = store.deleted_aliases_since(start_delete_seq);
        if !deleted_in_flight.is_empty() {
            list.retain(|t| !deleted_in_flight.iter().any(|alias| alias == &t.id));
        }
        let deleted_msgs_in_flight = store.deleted_messages_since(start_delete_seq);
        if !deleted_msgs_in_flight.is_empty() {
            for t in list.iter_mut() {
                for (alias, msg_id, ts) in &deleted_msgs_in_flight {
                    if alias == &t.id {
                        alolite_storage::thread_cache::strip_message_from_thread(t, msg_id, *ts);
                    }
                }
            }
        }
    }
}
