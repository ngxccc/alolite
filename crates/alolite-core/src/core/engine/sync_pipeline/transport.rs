use std::collections::HashMap;
use std::future::Future;

use alolite_protocol::messaging::polling::{
    get_chat_from_polling, get_cloud_messages, get_last_msgs, get_last_seen, CloudMessagesPage,
    PollBatch, PollState,
};
use alolite_protocol::messaging::threads::{get_pinned_refs, PinnedThreadRef};
use alolite_protocol::messaging::unread::{get_mute_snapshot, MuteSnapshot};
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::Session;
use alolite_protocol::social::friends::get_friends;
use alolite_protocol::social::groups::{get_groups, resolve_thread_names};
use alolite_protocol::LastMsgsBatch;

pub(in crate::core::engine) trait SyncTransport: Send + Sync {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send;

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send;

    fn get_last_seen(
        &self,
        group_ids: &[String],
        user_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<serde_json::Value>> + Send;

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send;

    fn get_friends(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send;

    fn get_groups(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send;

    fn get_cloud_messages(
        &self,
        conv_id: &str,
        global_msg_id: &str,
        is_old: bool,
        count: u32,
    ) -> impl Future<Output = anyhow::Result<CloudMessagesPage>> + Send;

    fn get_mute_snapshot(
        &self,
        now_unix: i64,
    ) -> impl Future<Output = anyhow::Result<MuteSnapshot>> + Send;

    fn get_pinned_refs(&self) -> impl Future<Output = anyhow::Result<Vec<PinnedThreadRef>>> + Send;

    fn get_contact_aliases(
        &self,
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send;
}

pub(in crate::core::engine) struct SessionSyncTransport<'a>(
    pub(in crate::core::engine) &'a Session,
);

impl SyncTransport for SessionSyncTransport<'_> {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send {
        get_chat_from_polling(self.0, ps)
    }

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send {
        get_last_msgs(self.0, thread_ids)
    }

    fn get_last_seen(
        &self,
        group_ids: &[String],
        user_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<serde_json::Value>> + Send {
        get_last_seen(self.0, group_ids, user_ids)
    }

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send {
        resolve_thread_names(self.0, threads)
    }

    fn get_friends(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send {
        get_friends(self.0)
    }

    fn get_groups(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send {
        get_groups(self.0)
    }

    fn get_cloud_messages(
        &self,
        conv_id: &str,
        global_msg_id: &str,
        is_old: bool,
        count: u32,
    ) -> impl Future<Output = anyhow::Result<CloudMessagesPage>> + Send {
        get_cloud_messages(self.0, conv_id, global_msg_id, is_old, count)
    }

    fn get_mute_snapshot(
        &self,
        now_unix: i64,
    ) -> impl Future<Output = anyhow::Result<MuteSnapshot>> + Send {
        get_mute_snapshot(self.0, now_unix)
    }

    fn get_pinned_refs(&self) -> impl Future<Output = anyhow::Result<Vec<PinnedThreadRef>>> + Send {
        get_pinned_refs(self.0)
    }

    fn get_contact_aliases(
        &self,
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send {
        alolite_protocol::social::aliases::fetch_contact_aliases(self.0, 7)
    }
}
