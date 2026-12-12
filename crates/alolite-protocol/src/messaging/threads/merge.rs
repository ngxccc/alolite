use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::contact::{
    avatar_file_key, avatar_url_time, is_generic_thread_name, should_replace_avatar,
    threads_represent_same_contact,
};
use super::entity::Thread;
use super::message::ChatMessage;

fn wire_sender(value: Option<&Value>) -> Option<Cow<'_, str>> {
    match value? {
        Value::String(value) if !value.is_empty() => Some(Cow::Borrowed(value.as_str())),
        Value::Number(value) => value.as_u64().map(|id| Cow::Owned(id.to_string())),
        _ => None,
    }
}

fn wire_identity_str(s: &str) -> Option<&str> {
    let trimmed = s.trim();
    (!trimmed.is_empty() && trimmed != "0").then_some(trimmed)
}

fn wire_identity_cow(value: Option<&Value>) -> Option<Cow<'_, str>> {
    match value? {
        Value::String(s) => wire_identity_str(s).map(Cow::Borrowed),
        Value::Number(n) => n
            .as_u64()
            .filter(|id| *id > 0)
            .map(|id| Cow::Owned(id.to_string())),
        _ => None,
    }
}

fn server_message_id(message: &ChatMessage) -> Option<Cow<'_, str>> {
    let wire_server = wire_identity_cow(message.wire_ref.server_id.as_ref());
    let wire_client = wire_identity_cow(message.wire_ref.client_id.as_ref());
    if message.id.starts_with("out_")
        || message.id.is_empty()
        || wire_client.as_deref() == Some(message.id.as_str())
    {
        wire_server
    } else {
        wire_identity_str(&message.id).map(Cow::Borrowed)
    }
}

fn client_message_id(message: &ChatMessage) -> Option<Cow<'_, str>> {
    let wire = wire_identity_cow(message.wire_ref.client_id.as_ref());
    if message.client_message_id.trim().is_empty() || message.client_message_id == "0" {
        wire
    } else if wire
        .as_deref()
        .is_some_and(|id| id != message.client_message_id.as_str())
    {
        None
    } else {
        Some(Cow::Borrowed(message.client_message_id.as_str()))
    }
}

enum RowSet {
    Single(usize),
    Multi(HashSet<usize>),
}

impl RowSet {
    fn insert(&mut self, index: usize) {
        match self {
            Self::Single(existing) if *existing == index => {}
            Self::Single(existing) => {
                let mut set = HashSet::with_capacity(2);
                set.insert(*existing);
                set.insert(index);
                *self = Self::Multi(set);
            }
            Self::Multi(set) => {
                set.insert(index);
            }
        }
    }

    fn remove(&mut self, index: usize) -> bool {
        match self {
            Self::Single(existing) => *existing == index,
            Self::Multi(set) => {
                set.remove(&index);
                set.is_empty()
            }
        }
    }

    fn single(&self) -> Option<usize> {
        match self {
            Self::Single(index) => Some(*index),
            Self::Multi(set) if set.len() == 1 => set.iter().next().copied(),
            Self::Multi(_) => None,
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Single(_) => false,
            Self::Multi(set) => set.is_empty(),
        }
    }
}

#[derive(Default)]
pub struct MessageIdentityIndex {
    buckets: [HashMap<String, RowSet>; 4],
}

impl MessageIdentityIndex {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buckets: [
                HashMap::with_capacity(capacity),
                HashMap::new(),
                HashMap::with_capacity(capacity),
                HashMap::with_capacity(capacity),
            ],
        }
    }

    fn keys<'a>(message: &'a ChatMessage) -> [Option<(usize, Cow<'a, str>)>; 3] {
        let first = if let Some(id) = server_message_id(message) {
            Some((0, id))
        } else if message.id.starts_with("out_") {
            Some((1, Cow::Borrowed(message.id.as_str())))
        } else {
            None
        };
        let second = if !message.id.starts_with("out_") {
            wire_identity_str(&message.id).map(|id| (3, Cow::Borrowed(id)))
        } else {
            None
        };
        let third = client_message_id(message).map(|id| (2, id));
        [first, second, third]
    }

    pub fn insert(&mut self, message: &ChatMessage, index: usize) {
        for (bucket, id) in Self::keys(message).into_iter().flatten() {
            let map = &mut self.buckets[bucket];
            if let Some(rows) = map.get_mut(id.as_ref()) {
                rows.insert(index);
            } else {
                map.insert(id.into_owned(), RowSet::Single(index));
            }
        }
    }

    pub fn remove(&mut self, message: &ChatMessage, index: usize) {
        for (bucket, id) in Self::keys(message).into_iter().flatten() {
            let map = &mut self.buckets[bucket];
            let remove_entry = map
                .get_mut(id.as_ref())
                .is_some_and(|rows| rows.remove(index));
            if remove_entry {
                map.remove(id.as_ref());
            }
        }
    }

    pub fn find(&self, messages: &[ChatMessage], incoming: &ChatMessage) -> Option<usize> {
        for (bucket, id) in Self::keys(incoming).into_iter().flatten() {
            let Some(rows) = self.buckets[bucket]
                .get(id.as_ref())
                .filter(|rows| !rows.is_empty())
            else {
                continue;
            };
            let index = rows.single()?;
            let existing = &messages[index];
            if existing.is_outgoing != incoming.is_outgoing {
                return None;
            }
            if let (Some(a), Some(b)) = (
                wire_sender(existing.wire_ref.sender.as_ref()),
                wire_sender(incoming.wire_ref.sender.as_ref()),
            ) {
                if a != b {
                    return None;
                }
            }
            if bucket != 2 {
                if bucket == 3 {
                    if let (Some(a), Some(b)) = (
                        wire_identity_cow(existing.wire_ref.server_id.as_ref()),
                        wire_identity_cow(incoming.wire_ref.server_id.as_ref()),
                    ) {
                        if a != b {
                            return None;
                        }
                    }
                }
                return Some(index);
            }
            let existing_server = server_message_id(existing);
            let incoming_server = server_message_id(incoming);
            let existing_local = existing.id.starts_with("out_") && existing_server.is_none();
            let incoming_local = incoming.id.starts_with("out_") && incoming_server.is_none();
            let recall_client_match = incoming.is_recalled_message()
                && match (&existing_server, &incoming_server) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                };
            let client_only_replay = existing_server.is_none()
                && incoming_server.is_none()
                && (existing.id.is_empty() || incoming.id.is_empty());
            return (recall_client_match
                || client_only_replay
                || (existing.is_outgoing
                    && ((existing_local && incoming_server.is_some())
                        || (incoming_local && existing_server.is_some()))))
            .then_some(index);
        }
        None
    }
}

/// Merge a local send acknowledgement without replacing an existing server clock.
pub fn merge_sent_message(thread: &mut Thread, mut message: ChatMessage) {
    let mut identities = MessageIdentityIndex::with_capacity(thread.messages.len());
    for (row, existing) in thread.messages.iter().enumerate() {
        identities.insert(existing, row);
    }
    if identities
        .find(&thread.messages, &message)
        .is_some_and(|row| server_message_id(&thread.messages[row]).is_some())
    {
        message.ts = 0;
        message.time.clear();
    }
    merge_thread_into_with_index(
        thread,
        Thread {
            messages: vec![message],
            ..Default::default()
        },
        false,
        identities,
    );
}

/// Merge `incoming` thread into `target` (`INV-4`).
pub fn merge_thread_into(
    target: &mut Thread,
    incoming: Thread,
    incoming_id_is_authoritative: bool,
) {
    let mut identities = MessageIdentityIndex::with_capacity(target.messages.len());
    for (index, message) in target.messages.iter().enumerate() {
        identities.insert(message, index);
    }
    merge_thread_into_with_index(target, incoming, incoming_id_is_authoritative, identities);
}

fn merge_thread_into_with_index(
    target: &mut Thread,
    incoming: Thread,
    incoming_id_is_authoritative: bool,
    mut identities: MessageIdentityIndex,
) {
    if incoming_id_is_authoritative && !incoming.id.is_empty() && incoming.id != "0" {
        target.id = incoming.id;
    }
    if !incoming.name.is_empty()
        && (!is_generic_thread_name(&incoming.name) || is_generic_thread_name(&target.name))
    {
        target.name = incoming.name;
    }
    if should_replace_avatar(target.avatar.as_deref(), incoming.avatar.as_deref()) {
        target.avatar = incoming.avatar;
    }
    if let Some(phone) = incoming.phone.filter(|p| !p.trim().is_empty()) {
        target.phone = Some(phone);
    }
    target.is_group = target.is_group || incoming.is_group;
    if !incoming.pinned_messages.is_empty() {
        target.pinned_messages = incoming.pinned_messages;
    }

    for msg in incoming.messages {
        if msg.text == "sendBubbleMessage" {
            continue;
        }
        if let Some(idx) = identities.find(&target.messages, &msg) {
            let existing_msg = &mut target.messages[idx];
            identities.remove(existing_msg, idx);
            existing_msg.reconcile_incoming(msg, false);
            identities.insert(existing_msg, idx);
        } else {
            let idx = target.messages.len();
            identities.insert(&msg, idx);
            target.messages.push(msg);
        }
    }

    target.messages.retain(|m| m.text != "sendBubbleMessage");
    target.messages.sort_by_key(|m| m.ts);

    if let Some(newest) = target.messages.last() {
        if !newest.text.is_empty() {
            target.preview = newest.text.replace('\n', " ");
            target.time = newest.time.clone();
        }
    } else if !incoming.preview.is_empty() && target.preview.is_empty() {
        target.preview = incoming.preview;
        if !incoming.time.is_empty() {
            target.time = incoming.time;
        }
    } else if target.time.is_empty() && !incoming.time.is_empty() {
        target.time = incoming.time;
    }
}

fn non_default_avatar_key(avatar: Option<&str>) -> Option<String> {
    avatar_file_key(avatar).filter(|k| !k.contains("default"))
}

pub fn deduplicate_threads(threads: &mut Vec<Thread>, authoritative_ids: Option<&HashSet<String>>) {
    let mut merged: Vec<Thread> = Vec::with_capacity(threads.len());
    let mut id_to_idx: HashMap<String, usize> = HashMap::with_capacity(threads.len());
    let mut avatar_to_indices: HashMap<(bool, String), Vec<usize>> =
        HashMap::with_capacity(threads.len());
    let mut cloud_indices: Vec<usize> = Vec::new();

    for mut t in threads.drain(..) {
        if t.id.is_empty() || t.id == "0" {
            continue;
        }
        t.messages.retain(|m| m.text != "sendBubbleMessage");
        if let Some(newest) = t.messages.last() {
            if !newest.text.is_empty() && (t.preview.is_empty() || t.preview == "sendBubbleMessage")
            {
                t.preview = newest.text.replace('\n', " ");
                t.time = newest.time.clone();
            }
        }

        let t_avatar_key = non_default_avatar_key(t.avatar.as_deref());
        let t_is_cloud = !t.is_group && t.name.contains("Cloud của tôi");
        let t_is_auth = authoritative_ids.is_some_and(|auth| auth.contains(&t.id));

        let mut match_idx = id_to_idx.get(&t.id).copied();

        if t_is_cloud {
            for &idx in &cloud_indices {
                if match_idx.is_some_and(|best| idx >= best) {
                    break;
                }
                let e = &merged[idx];
                if t_is_auth && authoritative_ids.is_some_and(|auth| auth.contains(&e.id)) {
                    continue;
                }
                if threads_represent_same_contact(e, &t) {
                    match_idx = Some(idx);
                    break;
                }
            }
        }

        if let Some(ref key) = t_avatar_key {
            if let Some(candidates) = avatar_to_indices.get(&(t.is_group, key.clone())) {
                for &idx in candidates {
                    if match_idx.is_some_and(|best| idx >= best) {
                        break;
                    }
                    let e = &merged[idx];
                    if t_is_auth && authoritative_ids.is_some_and(|auth| auth.contains(&e.id)) {
                        continue;
                    }
                    if threads_represent_same_contact(e, &t) {
                        match_idx = Some(idx);
                        break;
                    }
                }
            }
        }

        if let Some(idx) = match_idx {
            let existing = &mut merged[idx];
            let old_id = existing.id.clone();
            let old_avatar_key = non_default_avatar_key(existing.avatar.as_deref());
            let old_is_group = existing.is_group;
            let old_is_cloud = !existing.is_group && existing.name.contains("Cloud của tôi");

            let incoming_auth = if let Some(auth) = authoritative_ids {
                auth.contains(&t.id) && !auth.contains(&existing.id)
            } else {
                let t_time = avatar_url_time(t.avatar.as_deref());
                let e_time = avatar_url_time(existing.avatar.as_deref());
                if t_time != e_time {
                    t_time > e_time
                } else {
                    true
                }
            };
            merge_thread_into(existing, t, incoming_auth);

            if existing.id != old_id {
                if id_to_idx.get(&old_id).copied() == Some(idx) {
                    id_to_idx.remove(&old_id);
                }
                id_to_idx.entry(existing.id.clone()).or_insert(idx);
            }
            let new_avatar_key = non_default_avatar_key(existing.avatar.as_deref());
            if new_avatar_key != old_avatar_key || existing.is_group != old_is_group {
                if let Some(key) = new_avatar_key {
                    let bucket = avatar_to_indices
                        .entry((existing.is_group, key))
                        .or_default();
                    if let Err(pos) = bucket.binary_search(&idx) {
                        bucket.insert(pos, idx);
                    }
                }
            }
            if !old_is_cloud && !existing.is_group && existing.name.contains("Cloud của tôi") {
                if let Err(pos) = cloud_indices.binary_search(&idx) {
                    cloud_indices.insert(pos, idx);
                }
            }
        } else {
            let idx = merged.len();
            id_to_idx.entry(t.id.clone()).or_insert(idx);
            if t_is_cloud {
                cloud_indices.push(idx);
            }
            if let Some(key) = t_avatar_key {
                avatar_to_indices
                    .entry((t.is_group, key))
                    .or_default()
                    .push(idx);
            }
            merged.push(t);
        }
    }

    let cloud_msg_ids: HashSet<String> = merged
        .iter()
        .filter(|t| t.name.contains("Cloud của tôi"))
        .flat_map(|t| t.messages.iter())
        .filter_map(|m| {
            if !m.id.is_empty() && !m.id.starts_with("out_") && !m.id.starts_with("local_") {
                Some(m.id.clone())
            } else {
                None
            }
        })
        .collect();
    if !cloud_msg_ids.is_empty() {
        for t in merged.iter_mut() {
            if !t.name.contains("Cloud của tôi") {
                let before = t.messages.len();
                t.messages.retain(|m| !cloud_msg_ids.contains(&m.id));
                if t.messages.len() != before {
                    if let Some(newest) = t.messages.last() {
                        t.preview = newest.text.replace('\n', " ");
                        t.time = newest.time.clone();
                    } else {
                        t.preview.clear();
                        t.time.clear();
                    }
                }
            }
        }
    }
    *threads = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_thread_into_matches_exact_client_reference() {
        let m = |id: &str, text: &str, ts: i64, out: bool| ChatMessage {
            id: id.into(),
            client_message_id: if id == "out_9" || id == "77" {
                "client-9".into()
            } else {
                String::new()
            },
            text: text.into(),
            ts,
            time: format!("{}", ts / 60_000),
            is_outgoing: out,
            ..Default::default()
        };
        let mut target = Thread {
            id: "t".into(),
            name: "A".into(),
            messages: vec![
                m("1", "chào", 1_000_000, false),
                m("out_9", "ok", 2_000_000, true),
            ],
            ..Default::default()
        };
        let incoming = Thread {
            messages: vec![
                m("1", "chào", 1_000_000, false),
                m("77", "ok", 2_002_000, true),
                m("78", "ok", 9_000_000_000, true),
                m("79", "mới", 3_000_000, false),
            ],
            ..target.clone()
        };
        merge_thread_into(&mut target, incoming, false);
        let ids: Vec<&str> = target.messages.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "77", "79", "78"]);
    }

    #[test]
    fn duplicate_display_names_with_different_ids_stay_distinct() {
        let contact_a = Thread {
            id: "1000000000000000111".into(),
            name: "Nguyễn Văn A".into(),
            avatar: Some(
                "https://s120-ava-talk.zadn.vn/1/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.jpg".into(),
            ),
            messages: vec![ChatMessage {
                id: "m_a".into(),
                text: "Xin chào từ người 1".into(),
                ts: 1_700_000_001_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let contact_b = Thread {
            id: "1000000000000000222".into(),
            name: "Nguyễn Văn A".into(),
            messages: vec![ChatMessage {
                id: "m_b".into(),
                text: "Tin nhắn mới từ người 2".into(),
                ts: 1_700_000_002_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!threads_represent_same_contact(&contact_a, &contact_b));
        let mut threads = vec![contact_a, contact_b];
        deduplicate_threads(&mut threads, None);
        assert_eq!(threads.len(), 2);
    }

    #[test]
    fn deduplicate_threads_migrates_session_scoped_ids_with_matching_avatar_hash() {
        let old_dtc = Thread {
            id: "1000000000000000005".into(),
            name: "Đtc".into(),
            avatar: Some("https://s120-26-ava-talk.zadn.vn/5/00000000000000000000000000000001.jpg?key=abc&time=1797763127".into()),
            messages: vec![ChatMessage {
                id: "m1".into(),
                text: "Hi".into(),
                ts: 1_792_578_088_952,
                ..Default::default()
            }],
            ..Default::default()
        };
        let new_dtc = Thread {
            id: "1000000000000000006".into(),
            name: "Đtc".into(),
            avatar: Some("https://s160-26-ava-talk.zadn.vn/5/00000000000000000000000000000001.jpg?key=xyz&time=1797876325".into()),
            ..Default::default()
        };
        let mut threads = vec![old_dtc, new_dtc];
        deduplicate_threads(&mut threads, None);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].id, "1000000000000000006");
        assert_eq!(threads[0].preview, "Hi");
    }

    #[test]
    fn deduplicate_threads_preserves_authoritative_ids_and_cloud_merge() {
        let auth = HashSet::from(["auth-1".to_string(), "auth-2".to_string()]);
        let avatar =
            "https://s120-ava-talk.zadn.vn/1/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.jpg?time=1797763127";
        let a = Thread {
            id: "auth-1".into(),
            name: "Same Name".into(),
            avatar: Some(avatar.into()),
            ..Default::default()
        };
        let b = Thread {
            id: "auth-2".into(),
            name: "Same Name".into(),
            avatar: Some(avatar.into()),
            ..Default::default()
        };
        let mut threads = vec![a, b];
        deduplicate_threads(&mut threads, Some(&auth));
        assert_eq!(threads.len(), 2); // (INV-4)
    }
}
