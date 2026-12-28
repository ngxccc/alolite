//! Background loops for startup hydration, polling, local HTTP server, WebSocket, and updates.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::lifecycle::wait_cancelled;
use super::CoreEngine;
use alolite_protocol::session::Session;
use alolite_services::updater::fetch_github_latest_release;

mod autoreply;
mod sync_control;
mod ws_events;

pub(super) use autoreply::AutoreplySeenCache;

impl CoreEngine {
    pub fn start_background_loops(self: &Arc<Self>, api_port: Option<u16>) {
        if self.lifecycle.is_shutdown() {
            return;
        }
        if self
            .background_loops_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        {
            let engine = Arc::clone(self);
            let mut root_rx = self.lifecycle.root_rx();
            self.lifecycle.spawn_background(async move {
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => return,
                    _ = engine.load_startup_session() => {}
                }
                let has_credentials = engine.lock_session().has_live_credentials();
                if !has_credentials || *root_rx.borrow() {
                    return;
                }
                let mut backoff_secs = 2u64;
                loop {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => return,
                        _ = engine.refresh_threads(false) => {}
                    }
                    if engine.is_session_verified() || *root_rx.borrow() {
                        break;
                    }
                    let should_retry = {
                        let s = engine.lock_session();
                        s.has_live_credentials() && !s.is_expired_marked()
                    };
                    if !should_retry {
                        return;
                    }
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => return,
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs.saturating_mul(2)).min(10);
                }
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => return,
                    _ = engine.fetch_and_apply_server_info_unlocked() => {}
                }
                if !engine.sink.is_headless() {
                    let (s, uin, epoch) = engine.session_rpc_context();
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => {}
                        _ = engine.prefetch_stickers_for_session(&s, &uin, epoch) => {}
                    }
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => {}
                        _ = engine.sync_conversation_labels_for_session(&s, &uin, epoch) => {}
                    }
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => {}
                        _ = engine.sync_quick_messages_for_session(&s, &uin, epoch) => {}
                    }
                }
            });
        }

        {
            let engine = Arc::clone(self);
            let mut root_rx = self.lifecycle.root_rx();
            self.lifecycle.spawn_background(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(1200));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => break,
                        _ = tick.tick() => {
                            tokio::select! {
                                _ = wait_cancelled(&mut root_rx) => break,
                                _ = engine.poll_once() => {}
                            }
                        }
                    }
                }
            });
        }

        if let Some(port) = api_port.filter(|&p| p > 0) {
            if let Some(starter) = self.local_http_server.clone() {
                let engine = Arc::clone(self);
                let mut root_rx = self.lifecycle.root_rx();
                self.lifecycle.spawn_background(async move {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => {}
                        _ = async move {
                            engine.load_startup_session().await;
                            if let Err(err) = starter(engine, port).await {
                                alolite_common::logger::log_error(
                                    "mcp",
                                    &format!("run_local_http_server: {err}"),
                                );
                            }
                        } => {}
                    }
                });
            } else {
                alolite_common::logger::log_tag(
                    "mcp",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "api_port={port} requested without a registered local_http_server starter; skipping local HTTP server"
                    ),
                );
            }
        }

        {
            let engine = Arc::clone(self);
            let mut root_rx = self.lifecycle.root_rx();
            let mut account_rx = self.lifecycle.account_rx();
            self.lifecycle.spawn_background(async move {
                let mut ws_rx: Option<
                    tokio::sync::mpsc::Receiver<alolite_protocol::socket::WsEvent>,
                > = None;
                let mut ws_cancel_tx: Option<tokio::sync::watch::Sender<bool>> = None;
                let mut ws_sek = String::new();
                let mut ws_epoch = 0u64;
                let mut ws_gen = 0u64;
                let mut ws_session: Option<Session> = None;
                let cancel_active_ws = |tx: &mut Option<tokio::sync::watch::Sender<bool>>,
                                        rx: &mut Option<tokio::sync::mpsc::Receiver<alolite_protocol::socket::WsEvent>>,
                                        sek: &mut String,
                                        sess: &mut Option<Session>,
                                        epoch: &mut u64| {
                    if let Some(c) = tx.take() {
                        let _ = c.send_replace(true);
                    }
                    *rx = None;
                    sek.clear();
                    *sess = None;
                    *epoch = 0;
                };
                loop {
                    if *root_rx.borrow() {
                        cancel_active_ws(
                            &mut ws_cancel_tx,
                            &mut ws_rx,
                            &mut ws_sek,
                            &mut ws_session,
                            &mut ws_epoch,
                        );
                        break;
                    }
                    if *account_rx.borrow() {
                        cancel_active_ws(
                            &mut ws_cancel_tx,
                            &mut ws_rx,
                            &mut ws_sek,
                            &mut ws_session,
                            &mut ws_epoch,
                        );
                        account_rx = engine.lifecycle.account_rx();
                    }
                    // The socket authenticates with the same cookie, so it must not be opened
                    // before the server accepted the credentials; a restored-but-dead
                    // `zpw_sek` otherwise produces a rejected handshake on every reconnect.
                    let (has_creds, needs_reconnect, cur_epoch, reconnect_snap) = if engine
                        .is_session_verified()
                    {
                        let cur_epoch = engine.store.current_epoch();
                        let cur_ws_gen = engine.ws_reconnect_gen.load(Ordering::Acquire);
                        let s = engine.lock_session();
                        if s.has_live_credentials() {
                            let sek_ref = s.zpw_sek.as_deref().unwrap_or_default();
                            let need = !sek_ref.is_empty()
                                && (ws_rx.is_none()
                                    || ws_sek != sek_ref
                                    || ws_epoch != cur_epoch
                                    || ws_gen != cur_ws_gen);
                            let snap = need.then(|| {
                                let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
                                (sek_ref.to_string(), uin, s.clone())
                            });
                            (true, need, cur_epoch, snap)
                        } else {
                            (false, false, cur_epoch, None)
                        }
                    } else {
                        (false, false, 0, None)
                    };
                    if has_creds {
                        if needs_reconnect {
                            if let Some((cur_sek, uin, s_snap)) = reconnect_snap {
                                if engine.store.matches_account_epoch(&uin, cur_epoch) {
                                    cancel_active_ws(
                                        &mut ws_cancel_tx,
                                        &mut ws_rx,
                                        &mut ws_sek,
                                        &mut ws_session,
                                        &mut ws_epoch,
                                    );
                                    ws_sek = cur_sek;
                                    ws_epoch = cur_epoch;
                                    ws_gen = engine.ws_reconnect_gen.load(Ordering::Acquire);
                                    ws_session = Some(s_snap.clone());
                                    let initial_ws =
                                        engine.store.load_ws_queue_state_for(&uin).await;
                                    let ws_state = Arc::new(std::sync::Mutex::new(initial_ws));
                                    let (conn_tx, conn_rx) = tokio::sync::watch::channel(false);
                                    ws_cancel_tx = Some(conn_tx);
                                    engine.outbox_dirty.store(true, Ordering::Release);
                                    ws_rx = Some(alolite_protocol::socket::spawn_cancellable(
                                        s_snap,
                                        ws_state,
                                        conn_rx,
                                    ));
                                } else {
                                    cancel_active_ws(
                                        &mut ws_cancel_tx,
                                        &mut ws_rx,
                                        &mut ws_sek,
                                        &mut ws_session,
                                        &mut ws_epoch,
                                    );
                                }
                            }
                        }
                        if let Some(rx) = ws_rx.as_mut() {
                            tokio::select! {
                                _ = wait_cancelled(&mut root_rx) => {
                                    cancel_active_ws(
                                        &mut ws_cancel_tx,
                                        &mut ws_rx,
                                        &mut ws_sek,
                                        &mut ws_session,
                                        &mut ws_epoch,
                                    );
                                    break;
                                }
                                _ = wait_cancelled(&mut account_rx) => {
                                    cancel_active_ws(
                                        &mut ws_cancel_tx,
                                        &mut ws_rx,
                                        &mut ws_sek,
                                        &mut ws_session,
                                        &mut ws_epoch,
                                    );
                                    account_rx = engine.lifecycle.account_rx();
                                }
                                recv = tokio::time::timeout(Duration::from_millis(1500), rx.recv()) => {
                                    match recv {
                                        Ok(Some(ev)) => {
                                            if engine.store.current_epoch() != ws_epoch {
                                                cancel_active_ws(
                                                    &mut ws_cancel_tx,
                                                    &mut ws_rx,
                                                    &mut ws_sek,
                                                    &mut ws_session,
                                                    &mut ws_epoch,
                                                );
                                                continue;
                                            }
                                            if let Some(ref ws_sess) = ws_session {
                                                engine
                                                    .handle_ws_event_at_epoch(ws_sess, ws_epoch, ev)
                                                    .await;
                                            }
                                        }
                                        Ok(None) => {
                                            cancel_active_ws(
                                                &mut ws_cancel_tx,
                                                &mut ws_rx,
                                                &mut ws_sek,
                                                &mut ws_session,
                                                &mut ws_epoch,
                                            );
                                            tokio::select! {
                                                _ = wait_cancelled(&mut root_rx) => break,
                                                _ = wait_cancelled(&mut account_rx) => {
                                                    account_rx = engine.lifecycle.account_rx();
                                                }
                                                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                                            }
                                        }
                                        Err(_) => {}
                                    }
                                }
                            }
                        } else {
                            tokio::select! {
                                _ = wait_cancelled(&mut root_rx) => break,
                                _ = wait_cancelled(&mut account_rx) => {
                                    account_rx = engine.lifecycle.account_rx();
                                }
                                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                            }
                        }
                    } else {
                        cancel_active_ws(
                            &mut ws_cancel_tx,
                            &mut ws_rx,
                            &mut ws_sek,
                            &mut ws_session,
                            &mut ws_epoch,
                        );
                        tokio::select! {
                            _ = wait_cancelled(&mut root_rx) => break,
                            _ = wait_cancelled(&mut account_rx) => {
                                account_rx = engine.lifecycle.account_rx();
                            }
                            _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                        }
                    }
                }
            });
        }

        if !self.sink.is_headless() {
            let engine = Arc::clone(self);
            let mut root_rx = self.lifecycle.root_rx();
            self.lifecycle.spawn_background(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(30 * 60));
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => break,
                        _ = ticker.tick() => {
                            if !engine.settings().auto_check_updates {
                                continue;
                            }
                            let res = tokio::select! {
                                _ = wait_cancelled(&mut root_rx) => break,
                                r = fetch_github_latest_release() => r,
                            };
                            engine.handle_update_check_result(res, true).await;
                        }
                    }
                }
            });
        }
    }
}
