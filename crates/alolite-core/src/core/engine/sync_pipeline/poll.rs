use std::sync::atomic::Ordering;

use super::transport::SyncTransport;
use super::{
    hydrate_missing_unreads, merge_known_threads, seed_threads_from_known, snapshot_known_threads,
    MessageSyncPipeline, PollTickOutcome, SyncPollContext,
};
use crate::core::engine::store_handle::StoreError;
use alolite_protocol::session::SessionStatus;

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
        let initial_ps = poll_state.lock().await.clone();
        let mut poll_batches = Vec::new();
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
                    Ok(mut batch) => {
                        let more = batch.more;
                        let has_reset = batch.has_reset;
                        if has_reset {
                            saw_reset = true;
                            alolite_common::logger::log_error(
                                "core::poll_once",
                                "getChatFromPolling returned has_reset; running preview sync",
                            );
                        }
                        has_alias_sync |= batch.has_alias_sync;
                        has_label_sync |= batch.has_label_sync;
                        sync_controls.extend(std::mem::take(&mut batch.sync_controls));
                        mute_events.extend(std::mem::take(&mut batch.mute_events));
                        hidden_chat_events.extend(std::mem::take(&mut batch.hidden_chat_events));
                        pinned_events.extend(std::mem::take(&mut batch.pinned_events));
                        archived_chat_events
                            .extend(std::mem::take(&mut batch.archived_chat_events));
                        poll_updates.extend(std::mem::take(&mut batch.poll_updates));
                        if batch.may_have_thread_updates() {
                            poll_batches.push(batch);
                        }
                        if !more && !has_reset {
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

        let preview_batch = if poll_err.is_none() && saw_reset {
            transport.get_last_msgs(&[]).await.ok()
        } else {
            None
        };

        let mut temp_threads = if poll_err.is_none()
            && (!poll_batches.is_empty() || preview_batch.is_some())
        {
            let stored_unreads = store.load_thread_unreads_for(uin).await;
            let mut seeded =
                seed_threads_from_known(snapshot_known_threads(known_threads), &stored_unreads, "");
            for batch in &poll_batches {
                batch.merge_into(&mut seeded);
                hydrate_missing_unreads(&mut seeded, &stored_unreads);
                batch.merge_read_points_into(&mut seeded);
            }
            if let Some(preview) = &preview_batch {
                preview.merge_into(&mut seeded);
                hydrate_missing_unreads(&mut seeded, &stored_unreads);
                preview.merge_read_points_into(&mut seeded);
            }
            seeded
        } else {
            Vec::new()
        };

        match poll_err {
            Some(e) => Self::handle_poll_error(e, poll_failures, poll_paused_until, now_secs),
            None => {
                poll_failures.store(0, Ordering::Relaxed);
                poll_paused_until.store(0, Ordering::Relaxed);
                Self::observe_unreads(&mut temp_threads, uin);
                if !temp_threads.is_empty() {
                    transport.resolve_thread_names(&mut temp_threads).await;
                }
                let ps_snap = poll_state.lock().await.clone();
                let temp_threads = if temp_threads.is_empty() && ps_snap == initial_ps {
                    Vec::new()
                } else {
                    match store
                        .persist_poll_batch_for(uin, epoch, temp_threads, ps_snap)
                        .await
                    {
                        Ok(returned) => returned,
                        Err(StoreError::StaleEpoch) => return PollTickOutcome::StaleEpoch,
                        Err(StoreError::Storage(_)) => Vec::new(),
                    }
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

    fn handle_poll_error(
        e: anyhow::Error,
        poll_failures: &std::sync::atomic::AtomicU32,
        poll_paused_until: &std::sync::atomic::AtomicU64,
        now_secs: u64,
    ) -> PollTickOutcome {
        if SessionStatus::from_error(&e) == SessionStatus::Expired {
            poll_failures.store(0, Ordering::Relaxed);
            poll_paused_until.store(0, Ordering::Relaxed);
            return PollTickOutcome::SessionExpired;
        }
        let failures = poll_failures.fetch_add(1, Ordering::Relaxed) + 1;
        let msg = e.to_string();
        alolite_common::logger::log_error("core::poll_messages", &msg);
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
