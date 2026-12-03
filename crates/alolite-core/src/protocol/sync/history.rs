use std::future::Future;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;

use super::{next_cursor, SyncState};
use crate::protocol::messaging::polling::get_cloud_messages;
use crate::protocol::messaging::threads::Thread;
use crate::protocol::session::Session;

pub const PAGE: u32 = 50;
pub const MAX_PAGES: usize = 20;
pub const PAUSE: Duration = Duration::from_millis(400);

pub async fn fetch_thread_history<F, Fut>(
    s: &Session,
    sync_state: &SyncState,
    t: &mut Thread,
    initial_cursor: &str,
    mut on_page: F,
) -> Result<usize>
where
    F: FnMut(&Thread) -> Fut,
    Fut: Future<Output = Result<usize>>,
{
    let mut cursor = initial_cursor.to_string();
    let mut added = 0;
    for _ in 0..MAX_PAGES {
        if sync_state.cloud_cancel.load(Ordering::Relaxed) {
            break;
        }
        let page = get_cloud_messages(s, &t.id, &cursor, true, PAGE).await?;
        let before = t.messages.len();
        page.merge_into_thread(t);
        if t.messages.len() == before {
            break;
        }
        added += on_page(t).await?;
        match next_cursor(t, &cursor) {
            Some(c) => cursor = c,
            None => break,
        }
        tokio::time::sleep(PAUSE).await;
    }
    Ok(added)
}
