use std::sync::atomic::Ordering;

use super::transport::SyncTransport;
use super::{
    hydrate_missing_unreads, merge_known_threads, seed_threads_from_known, snapshot_known_threads,
    MessageSyncPipeline, PollTickOutcome, SyncPollContext,
};
use crate::core::engine::store_handle::StoreError;
use crate::protocol::session::SessionStatus;

impl MessageSyncPipeline {
    pub(in crate::core::engine) async fn poll_tick<T: SyncTransport>(
        transport: &T,
        ctx: SyncPollContext<'_>,
    ) -> PollTickOutcome {
        let SyncPollContext {
            store,
            cursor_gate,
            poll_state,
            poll_failures,
            poll_paused_until,
            uin,
            known_threads,
            now_secs,
        } = ctx;
        if now_secs < poll_paused_until.load(Ordering::Relaxed) {
            return PollTickOutcome::Paused;
        }

        let epoch = store.current_epoch();
        if !store.matches_account_epoch(uin, epoch) {
            return PollTickOutcome::StaleEpoch;
        }
        let stored_unreads = store.load_thread_unreads_for(uin).await;
        let mut temp_threads =
            seed_threads_from_known(snapshot_known_threads(known_threads), &stored_unreads, "");

        let mut poll_err: Option<anyhow::Error> = None;
        let mut saw_reset = false;
        let mut has_alias_sync = false;
        let mut has_label_sync = false;
        let mut sync_controls = Vec::new();
        let mut mute_events = Vec::new();
        let mut hidden_chat_events = Vec::new();
        let mut pinned_events = Vec::new();
        let mut archived_chat_events = Vec::new();
        let mut poll_updates = Vec::new();

        // Narrow cursor gate: serialize only `get_chat_from_polling` + monotonic `PollState` commit
        // so slow preview/name-resolution catch-up never starves concurrent polls (INV-6).
        {
            let _cursor_guard = cursor_gate.lock().await;
            for _ in 0..3 {
                if !store.matches_account_epoch(uin, epoch) {
                    return PollTickOutcome::StaleEpoch;
                }
                let mut ps_local = poll_state.lock().await.clone();
                let poll_res = transport.get_chat_from_polling(&mut ps_local).await;
                if poll_res.is_ok() && store.matches_account_epoch(uin, epoch) {
                    poll_state.lock().await.merge_monotonic(&ps_local);
                }
                match poll_res {
                    Ok(batch) => {
                        batch.merge_into(&mut temp_threads);
                        hydrate_missing_unreads(&mut temp_threads, &stored_unreads);
                        batch.merge_read_points_into(&mut temp_threads);
                        if batch.has_reset {
                            saw_reset = true;
                            crate::logger::log_error(
                                "core::poll_once",
                                "getChatFromPolling returned has_reset; running preview sync",
                            );
                        }
                        has_alias_sync |= batch.has_alias_sync;
                        has_label_sync |= batch.has_label_sync;
                        sync_controls.extend(batch.sync_controls);
                        mute_events.extend(batch.mute_events);
                        hidden_chat_events.extend(batch.hidden_chat_events);
                        pinned_events.extend(batch.pinned_events);
                        archived_chat_events.extend(batch.archived_chat_events);
                        poll_updates.extend(batch.poll_updates);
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
        }

        if poll_err.is_none() && saw_reset {
            if let Ok(preview_batch) = transport.get_last_msgs(&[]).await {
                preview_batch.merge_into(&mut temp_threads);
                hydrate_missing_unreads(&mut temp_threads, &stored_unreads);
                preview_batch.merge_read_points_into(&mut temp_threads);
            }
        }

        match poll_err {
            Some(e) => {
                if SessionStatus::from_error(&e) == SessionStatus::Expired {
                    poll_failures.store(0, Ordering::Relaxed);
                    poll_paused_until.store(0, Ordering::Relaxed);
                    PollTickOutcome::SessionExpired
                } else {
                    let failures = poll_failures.fetch_add(1, Ordering::Relaxed) + 1;
                    let msg = e.to_string();
                    crate::logger::log_error("core::poll_messages", &msg);
                    if failures >= 3 {
                        let backoff_secs = 5u64 << (failures.saturating_sub(3)).min(1);
                        let pause_until = now_secs + backoff_secs.min(10);
                        poll_paused_until.store(pause_until, Ordering::Relaxed);
                    }
                    PollTickOutcome::TransientError {
                        message: msg,
                        first_failure: failures == 1,
                    }
                }
            }
            None => {
                poll_failures.store(0, Ordering::Relaxed);
                poll_paused_until.store(0, Ordering::Relaxed);
                Self::observe_unreads(&mut temp_threads, uin);
                if !temp_threads.is_empty() {
                    transport.resolve_thread_names(&mut temp_threads).await;
                }
                let ps_snap = poll_state.lock().await.clone();
                let temp_threads = match store
                    .persist_poll_batch_for(uin, epoch, temp_threads, ps_snap)
                    .await
                {
                    Ok(returned) => returned,
                    Err(StoreError::StaleEpoch) => return PollTickOutcome::StaleEpoch,
                    Err(StoreError::Storage(_)) => Vec::new(),
                };
                merge_known_threads(known_threads, &temp_threads);
                PollTickOutcome::Updated {
                    threads: temp_threads,
                    mute_events,
                    hidden_chat_events,
                    pinned_events,
                    archived_chat_events,
                    poll_updates,
                    sync_controls,
                    has_reset: saw_reset,
                    has_alias_sync,
                    has_label_sync,
                }
            }
        }
    }
}
