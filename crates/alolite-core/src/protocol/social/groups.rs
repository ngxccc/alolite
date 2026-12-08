use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::common::strip_vn_diacritics;
use crate::protocol::messaging::threads::{
    avatar_http_url_count, is_generic_thread_name, should_replace_avatar, SidebarMember, Thread,
};
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{obj, require_login, strip_group_prefix, unwrap_data};

fn value_str(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    }
    if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    }
    None
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupInfoWireData {
    pub name: Option<Value>,
    #[serde(rename = "groupName")]
    pub group_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_field: Option<Value>,
    #[serde(rename = "fullAvt")]
    pub full_avt: Option<Value>,
    pub avt: Option<Value>,
    pub avatar: Option<Value>,
    #[serde(rename = "totalMember")]
    pub total_member: Option<Value>,
    #[serde(rename = "memVerList")]
    pub mem_ver_list: Vec<Value>,
    #[serde(rename = "creatorId")]
    pub creator_id: Option<Value>,
    #[serde(rename = "adminIds")]
    pub admin_ids: Vec<Value>,
    pub setting: Option<GroupSettingWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupSettingWireData {
    #[serde(rename = "blockName")]
    pub block_name: Option<Value>,
    #[serde(rename = "setTopicOnly")]
    pub set_topic_only: Option<Value>,
    #[serde(rename = "lockCreatePost")]
    pub lock_create_post: Option<Value>,
    #[serde(rename = "lockCreatePoll")]
    pub lock_create_poll: Option<Value>,
    #[serde(rename = "lockSendMsg")]
    pub lock_send_msg: Option<Value>,
    #[serde(rename = "joinAppr")]
    pub join_appr: Option<Value>,
    #[serde(rename = "signAdminMsg")]
    pub sign_admin_msg: Option<Value>,
    #[serde(rename = "enableMsgHistory")]
    pub enable_msg_history: Option<Value>,
    #[serde(rename = "lockViewMember")]
    pub lock_view_member: Option<Value>,
}

fn wire_flag_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim(), "1" | "true"),
        _ => false,
    }
}

impl GroupSettingWireData {
    pub fn to_group_settings(&self) -> crate::protocol::messaging::GroupSettings {
        crate::protocol::messaging::GroupSettings {
            block_name: wire_flag_bool(self.block_name.as_ref()),
            set_topic_only: wire_flag_bool(self.set_topic_only.as_ref()),
            lock_create_post: wire_flag_bool(self.lock_create_post.as_ref()),
            lock_create_poll: wire_flag_bool(self.lock_create_poll.as_ref()),
            lock_send_msg: wire_flag_bool(self.lock_send_msg.as_ref()),
            join_appr: wire_flag_bool(self.join_appr.as_ref()),
            sign_admin_msg: wire_flag_bool(self.sign_admin_msg.as_ref()),
            enable_msg_history: wire_flag_bool(self.enable_msg_history.as_ref()),
            lock_view_member: wire_flag_bool(self.lock_view_member.as_ref()),
        }
    }
}

impl GroupInfoWireData {
    pub fn display_name(&self) -> Option<String> {
        [&self.name, &self.group_name, &self.display_name_field]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|s| !s.is_empty())
    }

    pub fn avatar(&self) -> Option<String> {
        [&self.full_avt, &self.avt, &self.avatar]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|u| !u.ends_with("/default"))
    }

    pub fn total_member(&self) -> usize {
        self.total_member
            .as_ref()
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MiniProfileWireData {
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "profile_avatar")]
    pub profile_avatar: Option<Value>,
}

impl MiniProfileWireData {
    pub fn display_name(&self) -> Option<String> {
        [
            &self.zalo_name,
            &self.display_name,
            &self.name,
            &self.display_name_snake,
        ]
        .into_iter()
        .find_map(|v| v.as_ref().and_then(value_str))
        .filter(|s| !s.is_empty())
    }

    pub fn avatar(&self) -> Option<String> {
        [&self.avatar_url, &self.avt, &self.profile_avatar]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|u| !u.is_empty() && !u.ends_with("/default"))
    }
}

pub async fn get_group_history(s: &Session, group_id: &str, count: u32) -> Result<Value> {
    require_login(s)?;
    let grid = strip_group_prefix(group_id);
    let body = obj(&[
        ("grid", json!(grid)),
        ("count", json!(count)),
        ("imei", json!(s.imei)),
    ]);
    match s
        .api_get_with_plain_fallback(
            registry::group::HISTORY,
            Some(&body),
            "groups::get_group_history::encoded_params",
        )
        .await
    {
        Ok(resp) => Ok(resp),
        Err(_) => get_group_history_raw(s, grid, count).await,
    }
}

/// Fallback probe sending only `grid` and `count` (omitting `imei`).
pub async fn get_group_history_raw(s: &Session, grid: &str, count: u32) -> Result<Value> {
    require_login(s)?;
    let grid = strip_group_prefix(grid);
    let body = obj(&[("grid", json!(grid)), ("count", json!(count))]);
    s.api_get_with_plain_fallback(
        registry::group::HISTORY,
        Some(&body),
        "groups::get_group_history_raw::encoded_params",
    )
    .await
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupProfilesWireData {
    #[serde(rename = "gridInfoMap")]
    pub grid_info_map: Map<String, Value>,
    #[serde(rename = "removedsGroup")]
    pub removeds_group: Vec<Value>,
}

impl GroupProfilesWireData {
    /// Non-object entries degrade to `Default` instead of failing the batch.
    pub fn typed_info_map(&self) -> BTreeMap<String, GroupInfoWireData> {
        self.grid_info_map
            .iter()
            .map(|(k, v)| {
                let parsed = match serde_json::from_value::<GroupInfoWireData>(v.clone()) {
                    Ok(g) => g,
                    Err(e) => {
                        crate::logger::log_error(
                            "groups::typed_info_map",
                            &format!("failed to decode group {k}: {e}"),
                        );
                        GroupInfoWireData::default()
                    }
                };
                (k.clone(), parsed)
            })
            .collect()
    }

    pub fn removed_ids(&self) -> HashSet<String> {
        self.removeds_group
            .iter()
            .filter_map(value_str)
            .map(|id| strip_group_prefix(&id).to_string())
            .filter(|id| !id.is_empty())
            .collect()
    }
}

pub async fn fetch_group_profiles(
    s: &Session,
    group_ids: &[String],
) -> Result<(BTreeMap<String, GroupInfoWireData>, HashSet<String>)> {
    if s.login.is_none() || group_ids.is_empty() {
        return Ok((BTreeMap::new(), HashSet::new()));
    }
    let mut gv_zero = Map::new();
    for gid in group_ids {
        let clean = strip_group_prefix(gid).trim();
        if !clean.is_empty() {
            gv_zero.insert(clean.to_string(), json!(0));
        }
    }
    let gv_str = serde_json::to_string(&gv_zero)?;
    let body = obj(&[("gridVerMap", json!(gv_str)), ("imei", json!(s.imei))]);
    let mut mg_dec = s.api_post(registry::group::GET_MG_V2, Some(&body)).await?;
    if let Some(code) = mg_dec.get("error_code").and_then(Value::as_i64) {
        if code != 0 {
            let msg = mg_dec
                .get("error_message")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            anyhow::bail!("getmg-v2 failed with error_code {code}: {msg}");
        }
    }
    if let Some(d_str) = mg_dec.get("data").and_then(Value::as_str) {
        if let Ok(parsed) = serde_json::from_str::<Value>(d_str.trim()) {
            mg_dec["data"] = parsed;
        }
    }
    let data_node = unwrap_data(&mg_dec);
    let wire: GroupProfilesWireData = serde_json::from_value(data_node.clone()).unwrap_or_default();
    Ok((wire.typed_info_map(), wire.removed_ids()))
}

fn extract_all_group_member_ids(info: &GroupInfoWireData) -> (Vec<String>, usize) {
    let mut raw_ids: Vec<String> = Vec::new();
    for item in &info.mem_ver_list {
        if let Some(s) = item.as_str() {
            let uid = s.split('_').next().unwrap_or("").trim();
            if !uid.is_empty() && !raw_ids.iter().any(|x| x == uid) {
                raw_ids.push(uid.to_string());
            }
        }
    }
    let mut sorted: Vec<String> = Vec::new();
    if let Some(creator) = info.creator_id.as_ref().and_then(value_str) {
        if raw_ids.iter().any(|x| x == &creator) {
            sorted.push(creator);
        }
    }
    for a in &info.admin_ids {
        let aid = value_str(a).unwrap_or_default();
        if !aid.is_empty() && raw_ids.iter().any(|x| x == &aid) && !sorted.iter().any(|x| x == &aid)
        {
            sorted.push(aid);
        }
    }
    for uid in &raw_ids {
        if !sorted.iter().any(|x| x == uid) {
            sorted.push(uid.clone());
        }
    }
    let total = info.total_member().max(sorted.len());
    sorted.truncate(100);
    (sorted, total)
}

fn extract_group_member_ids(info: &GroupInfoWireData) -> (Vec<String>, usize) {
    let (mut sorted, total) = extract_all_group_member_ids(info);
    sorted.truncate(4);
    (sorted, total)
}

fn format_multi_group_avatar(
    group_name: &str,
    mem_ids: &[String],
    total_members: usize,
    profiles: &BTreeMap<String, MiniProfileWireData>,
) -> Option<String> {
    let fallback_names: Vec<&str> = group_name
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let mut slots: Vec<String> = Vec::new();
    for (idx, uid) in mem_ids.iter().take(4).enumerate() {
        let mut m_name = fallback_names
            .get(idx)
            .copied()
            .unwrap_or("Thành viên")
            .to_string();
        let mut m_ava = String::new();
        if let Some(p) = profiles.get(uid) {
            if let Some(n) = p.display_name() {
                if !n.is_empty() {
                    m_name = n;
                }
            }
            if let Some(a) = p.avatar() {
                if !a.is_empty() && !a.ends_with("/default") {
                    m_ava = a;
                }
            }
        }
        let clean_name = m_name.replace([';', '|'], " ");
        let clean_ava = m_ava.replace([';', '|'], "");
        slots.push(format!("{clean_name}|{clean_ava}"));
    }
    if slots.is_empty() {
        return None;
    }
    if fallback_names.len() >= 2 {
        slots.sort_by_key(|slot| {
            let s_name = slot.split('|').next().unwrap_or("").trim();
            let s_fold = strip_vn_diacritics(s_name);
            fallback_names
                .iter()
                .position(|cand| {
                    let c_fold = strip_vn_diacritics(cand);
                    !c_fold.is_empty()
                        && (c_fold == s_fold
                            || s_fold.contains(&c_fold)
                            || c_fold.contains(&s_fold))
                })
                .unwrap_or(99)
        });
    }
    let tot = total_members.max(slots.len());
    Some(format!("multi:{tot};{}", slots.join(";")))
}

pub async fn get_groups(s: &Session) -> Result<Vec<Thread>> {
    if s.login.is_none() {
        return Ok(Vec::new());
    }
    let mut resp = s.api_get(registry::group::GET_LIST_V4, None).await?;
    if let Some(code) = resp.get("error_code").and_then(Value::as_i64) {
        if code != 0 {
            let msg = resp
                .get("error_message")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            anyhow::bail!("getlg/v4 failed with error_code {code}: {msg}");
        }
    }
    if let Some(d_str) = resp.get("data").and_then(Value::as_str) {
        if let Ok(parsed) = serde_json::from_str::<Value>(d_str.trim()) {
            resp["data"] = parsed;
        }
    }
    let data_node = unwrap_data(&resp);

    let mut groups = Vec::new();
    if let Some(map) = data_node.get("gridVerMap").and_then(Value::as_object) {
        for grid in map.keys() {
            groups.push(Thread {
                id: grid.clone(),
                name: format!("Nhóm {grid}"),
                is_group: true,
                ..Default::default()
            });
        }
        if !groups.is_empty() {
            let gids: Vec<String> = groups.iter().map(|g| g.id.clone()).collect();
            let mut info_map: BTreeMap<String, GroupInfoWireData> = BTreeMap::new();
            let mut rem_ids: HashSet<String> = HashSet::new();
            for chunk in gids.chunks(50) {
                if let Ok((chunk_info, chunk_rem)) = fetch_group_profiles(s, chunk).await {
                    info_map.extend(chunk_info);
                    rem_ids.extend(chunk_rem);
                }
            }
            if !info_map.is_empty() || !rem_ids.is_empty() {
                let mut need_mem_uids: Vec<String> = Vec::new();
                for g in &mut groups {
                    if let Some(info) = info_map.get(&g.id) {
                        if let Some(name) = info.display_name() {
                            g.name = name;
                        }
                        if let Some(avt) = info.avatar() {
                            g.avatar = Some(avt);
                        } else {
                            let (mids, _) = extract_group_member_ids(info);
                            for uid in mids {
                                if !need_mem_uids.iter().any(|x| x == &uid) {
                                    need_mem_uids.push(uid);
                                }
                            }
                        }
                        if let Some(creator) = info
                            .creator_id
                            .as_ref()
                            .and_then(value_str)
                            .filter(|id| id != "0")
                        {
                            g.presentation.creator_id = Some(creator);
                        }
                        let admins: Vec<String> = info
                            .admin_ids
                            .iter()
                            .filter_map(value_str)
                            .filter(|id| id != "0")
                            .collect();
                        g.presentation.admin_ids = admins;
                        if let Some(setting) = info.setting.as_ref() {
                            g.presentation.group_settings = Some(setting.to_group_settings());
                        }
                        if g.preview.is_empty() {
                            let n_mem = info.total_member();
                            if n_mem > 0 {
                                g.preview = format!("Nhóm · {n_mem} thành viên");
                            }
                        }
                    }
                }
                if !need_mem_uids.is_empty() {
                    let mut all_profiles: BTreeMap<String, MiniProfileWireData> = BTreeMap::new();
                    for chunk in need_mem_uids.chunks(50) {
                        if let Ok(mp) = get_mini_profiles(s, chunk).await {
                            for (k, v) in mp {
                                all_profiles.insert(k, v);
                            }
                        }
                    }
                    for g in &mut groups {
                        if g.avatar.is_none() {
                            if let Some(info) = info_map.get(&g.id) {
                                let (mids, tot) = extract_group_member_ids(info);
                                g.avatar =
                                    format_multi_group_avatar(&g.name, &mids, tot, &all_profiles);
                            }
                        }
                    }
                }
                if !rem_ids.is_empty() {
                    groups.retain(|g| !rem_ids.contains(&g.id));
                }
            }
        }
    }
    Ok(groups)
}

/// Non-object entries degrade to `Default` instead of failing the batch.
pub async fn get_mini_profiles(
    s: &Session,
    user_ids: &[String],
) -> Result<BTreeMap<String, MiniProfileWireData>> {
    if s.login.is_none() || user_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let versioned_ids: Vec<String> = user_ids
        .iter()
        .map(|uid| {
            let clean = uid.trim();
            if clean.contains('_') {
                clean.to_string()
            } else {
                format!("{clean}_0")
            }
        })
        .collect();
    let body = obj(&[("friend_pversion_map", json!(versioned_ids))]);
    let mut resp = s
        .api_post(registry::social::GROUP_MEMBERS, Some(&body))
        .await?;
    if let Some(code) = resp.get("error_code").and_then(Value::as_i64) {
        if code != 0 {
            let msg = resp
                .get("error_message")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            anyhow::bail!("getlg/v4 failed with error_code {code}: {msg}");
        }
    }
    if let Some(d_str) = resp.get("data").and_then(Value::as_str) {
        if let Ok(parsed) = serde_json::from_str::<Value>(d_str.trim()) {
            resp["data"] = parsed;
        }
    }
    if resp.get("data").is_none() {
        return Ok(BTreeMap::new());
    }
    let inner = unwrap_data(&resp);
    let node = inner.get("profiles").unwrap_or(inner);
    let raw = node.as_object().cloned().unwrap_or_default();
    Ok(raw
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                serde_json::from_value::<MiniProfileWireData>(v.clone()).unwrap_or_default(),
            )
        })
        .collect())
}

pub async fn resolve_thread_names(s: &Session, threads: &mut [Thread]) {
    let _ = resolve_thread_names_with_removed(s, threads).await;
}

/// Resolves missing display names, avatars, and member lists, returning any group IDs
/// reported by the server in `removedsGroup`.
pub async fn resolve_thread_names_with_removed(
    s: &Session,
    threads: &mut [Thread],
) -> HashSet<String> {
    let unknown_ids: Vec<String> = threads
        .iter()
        .filter(|t| {
            !t.is_group
                && !t.name.contains("Cloud của tôi")
                && (t.name.starts_with("Người dùng ")
                    || t.name.is_empty()
                    || t.avatar.as_deref().unwrap_or("").is_empty())
        })
        .map(|t| t.id.clone())
        .collect();

    if !unknown_ids.is_empty() {
        for chunk in unknown_ids.chunks(50) {
            if let Ok(profiles) = get_mini_profiles(s, chunk).await {
                for t in threads.iter_mut() {
                    if let Some(p) = profiles.get(&t.id) {
                        if t.name.starts_with("Người dùng ") || t.name.is_empty() {
                            if let Some(name) = p.display_name() {
                                if !name.is_empty() {
                                    t.name = name;
                                }
                            }
                        }
                        if let Some(ava) = p.avatar() {
                            if !ava.is_empty() {
                                t.avatar = Some(ava);
                            }
                        }
                    }
                }
            }
        }
    }

    let is_numeric_uid = |val: &str| -> bool {
        let trimmed = val.trim();
        trimmed.len() >= 6 && trimmed.chars().all(|c| c.is_ascii_digit())
    };

    let unknown_group_ids: Vec<String> = threads
        .iter()
        .filter(|t| {
            t.is_group
                && (is_generic_thread_name(&t.name)
                    || t.preview.is_empty()
                    || t.avatar.as_deref().unwrap_or("").is_empty()
                    || t.presentation.member_count.is_none()
                    || t.presentation.members.is_empty()
                    || t.presentation.group_settings.is_none())
        })
        .map(|t| t.id.clone())
        .collect();

    let mut all_profiles: BTreeMap<String, MiniProfileWireData> = BTreeMap::new();
    if let Some(login) = s.login.as_ref() {
        if !login.uin.is_empty() && !login.display_name.is_empty() {
            all_profiles.insert(
                login.uin.clone(),
                MiniProfileWireData {
                    display_name: Some(Value::String(login.display_name.clone())),
                    avatar_url: Some(Value::String(login.avatar.clone())),
                    ..Default::default()
                },
            );
        }
    }

    let mut need_mem_uids: Vec<String> = Vec::new();
    for t in threads.iter_mut() {
        for m in &mut t.messages {
            if is_numeric_uid(&m.sender) {
                if m.sender_id.is_none() {
                    m.sender_id = Some(m.sender.trim().to_string());
                }
                let uid = m.sender.trim().to_string();
                if !need_mem_uids.iter().any(|x| x == &uid) {
                    need_mem_uids.push(uid);
                }
            } else if let Some(sid) = m.sender_id.as_ref() {
                if is_numeric_uid(sid) && !need_mem_uids.iter().any(|x| x == sid) {
                    need_mem_uids.push(sid.clone());
                }
            }
            if let Some(rs) = m.reply_to_sender.as_ref() {
                if is_numeric_uid(rs) && !need_mem_uids.iter().any(|x| x == rs) {
                    need_mem_uids.push(rs.clone());
                }
            }
        }
    }

    let mut group_info_map: BTreeMap<String, GroupInfoWireData> = BTreeMap::new();
    let mut removed_group_ids: HashSet<String> = HashSet::new();
    if !unknown_group_ids.is_empty() {
        for chunk in unknown_group_ids.chunks(50) {
            match fetch_group_profiles(s, chunk).await {
                Ok((info_map, rem_ids)) => {
                    removed_group_ids.extend(rem_ids);
                    for (k, v) in info_map {
                        let (all_mids, _) = extract_all_group_member_ids(&v);
                        for uid in all_mids {
                            if !need_mem_uids.iter().any(|x| x == &uid) {
                                need_mem_uids.push(uid);
                            }
                        }
                        group_info_map.insert(k, v);
                    }
                }
                Err(e) => {
                    crate::logger::log_error(
                        "groups::resolve_thread_names::fetch_group_profiles",
                        &e.to_string(),
                    );
                }
            }
        }
    }

    if !need_mem_uids.is_empty() {
        for mchunk in need_mem_uids.chunks(50) {
            if let Ok(mp) = get_mini_profiles(s, mchunk).await {
                for (k, v) in mp {
                    all_profiles.insert(k, v);
                }
            }
        }
    }

    for t in threads.iter_mut() {
        if t.is_group {
            let clean_id = strip_group_prefix(&t.id).to_string();
            if let Some(info) = group_info_map
                .get(&t.id)
                .or_else(|| group_info_map.get(&clean_id))
            {
                if let Some(name) = info.display_name() {
                    if !name.is_empty() {
                        t.name = name;
                    }
                }
                if let Some(avt) = info.avatar() {
                    t.avatar = Some(avt);
                } else {
                    let cur = t.avatar.as_deref().unwrap_or("");
                    if cur.is_empty() || cur.starts_with("multi:") {
                        let (mids, tot) = extract_group_member_ids(info);
                        if let Some(multi_s) =
                            format_multi_group_avatar(&t.name, &mids, tot, &all_profiles)
                        {
                            if should_replace_avatar(t.avatar.as_deref(), Some(&multi_s)) {
                                t.avatar = Some(multi_s);
                            }
                        }
                    }
                }
                if let Some(creator) = info
                    .creator_id
                    .as_ref()
                    .and_then(value_str)
                    .filter(|id| id != "0")
                {
                    t.presentation.creator_id = Some(creator);
                }
                let admins: Vec<String> = info
                    .admin_ids
                    .iter()
                    .filter_map(value_str)
                    .filter(|id| id != "0")
                    .collect();
                t.presentation.admin_ids = admins;
                if let Some(setting) = info.setting.as_ref() {
                    t.presentation.group_settings = Some(setting.to_group_settings());
                }
                let (all_mids, tot) = extract_all_group_member_ids(info);
                if tot > 0 {
                    t.presentation.member_count = Some(tot as u64);
                    if t.preview.is_empty() {
                        t.preview = format!("Nhóm · {tot} thành viên");
                    }
                }
                for uid in all_mids {
                    if let Some(p) = all_profiles.get(&uid) {
                        let name = p.display_name().unwrap_or_else(|| uid.clone());
                        let avatar = p.avatar();
                        if let Some(existing_mem) =
                            t.presentation.members.iter_mut().find(|m| m.id == uid)
                        {
                            if !name.is_empty() {
                                existing_mem.name = name;
                            }
                            if avatar.is_some() {
                                existing_mem.avatar = avatar;
                            }
                        } else {
                            t.presentation.members.push(SidebarMember {
                                id: uid,
                                name,
                                avatar,
                            });
                        }
                    }
                }
            }
        }

        for m in &mut t.messages {
            let lookup_uid = if is_numeric_uid(&m.sender) {
                Some(m.sender.trim().to_string())
            } else {
                m.sender_id.clone().filter(|sid| is_numeric_uid(sid))
            };
            if let Some(uid) = lookup_uid {
                if m.sender_id.is_none() {
                    m.sender_id = Some(uid.clone());
                }
                if let Some(p) = all_profiles.get(&uid) {
                    if let Some(name) = p.display_name() {
                        if !name.is_empty() {
                            m.sender = name.clone();
                        }
                        let avatar = p.avatar();
                        if t.is_group && !t.presentation.members.iter().any(|mem| mem.id == uid) {
                            t.presentation.members.push(SidebarMember {
                                id: uid,
                                name,
                                avatar,
                            });
                        }
                    }
                } else if let Some(mem) = t.presentation.members.iter().find(|mem| mem.id == uid) {
                    if !mem.name.is_empty() && !is_numeric_uid(&mem.name) {
                        m.sender = mem.name.clone();
                    }
                }
            }
            if let Some(rs) = m.reply_to_sender.clone() {
                if is_numeric_uid(&rs) {
                    if let Some(p) = all_profiles.get(rs.trim()) {
                        if let Some(name) = p.display_name() {
                            if !name.is_empty() {
                                m.reply_to_sender = Some(name);
                            }
                        }
                    }
                }
            }
        }
    }
    let known_contacts: Vec<(String, String)> = threads
        .iter()
        .filter(|t| {
            !t.is_group
                && !t.name.contains("Cloud của tôi")
                && !t.avatar.as_deref().unwrap_or("").is_empty()
                && !t.avatar.as_deref().unwrap_or("").ends_with("/default")
        })
        .map(|t| (t.name.clone(), t.avatar.clone().unwrap_or_default()))
        .collect();

    for t in threads.iter_mut() {
        if !t.is_group {
            continue;
        }
        let cur_ava = t.avatar.as_deref().unwrap_or("");
        if avatar_http_url_count(Some(cur_ava)) > 0 {
            continue;
        }
        let parts: Vec<&str> = t
            .name
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() >= 2 {
            let mut slots: Vec<String> = Vec::new();
            for p in parts.iter().take(4) {
                let p_fold = strip_vn_diacritics(p);
                let matched_url = known_contacts
                    .iter()
                    .find(|(cname, _)| {
                        let c_fold = strip_vn_diacritics(cname);
                        !p_fold.is_empty() && c_fold == p_fold
                    })
                    .map(|(_, url)| url.as_str())
                    .unwrap_or("");
                slots.push(format!("{}|{}", p.replace([';', '|'], " "), matched_url));
            }
            let new_multi = format!("multi:{};{}", parts.len(), slots.join(";"));
            if should_replace_avatar(t.avatar.as_deref(), Some(&new_multi)) {
                t.avatar = Some(new_multi);
            }
        }
    }
    removed_group_ids
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CreateGroupDataWireData {
    #[serde(rename = "groupId", alias = "grid", alias = "gid")]
    group_id: Option<Value>,
    #[serde(rename = "existGroup", alias = "isExistGroup")]
    exist_group: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateGroupResult {
    pub group_id: String,
    pub name: String,
    pub is_existing: bool,
}

fn build_create_group_params(
    client_id: u64,
    name: &str,
    member_ids: &[String],
    imei: &str,
) -> Value {
    let trimmed = name.trim();
    let name_changed = if trimmed.is_empty() { 0 } else { 1 };
    let member_types: Vec<i64> = vec![-1; member_ids.len()];
    json!({
        "clientId": client_id,
        "gname": trimmed,
        "gdesc": Value::Null,
        "members": member_ids,
        "memberTypes": member_types,
        "nameChanged": name_changed,
        "createLink": 1,
        "clientLang": "vi",
        "imei": imei,
        "groupType": 1,
    })
}

pub async fn create_group(
    s: &Session,
    name: &str,
    member_ids: &[String],
) -> Result<CreateGroupResult> {
    require_login(s)?;
    if name.trim().is_empty() {
        anyhow::bail!("Group name must not be empty");
    }
    let clean_members: Vec<String> = member_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if clean_members.is_empty() {
        anyhow::bail!("Select at least 1 member to create a group");
    }
    let client_id = crate::protocol::wire::next_client_message_id();
    let params = build_create_group_params(client_id, name, &clean_members, &s.imei);
    let dec = s.api_get(registry::group::CREATE_V2, Some(&params)).await?;
    check_group_api_error(&dec, "Create group failed")?;
    let root = unwrap_data(&dec);
    let parsed: CreateGroupDataWireData = serde_json::from_value(root.clone()).unwrap_or_default();
    let gid = parsed
        .group_id
        .as_ref()
        .and_then(value_str)
        .ok_or_else(|| anyhow::anyhow!("Server did not return groupId"))?;
    Ok(CreateGroupResult {
        group_id: format!("g{}", strip_group_prefix(&gid)),
        name: if name.trim().is_empty() {
            format!("Nhóm {}", strip_group_prefix(&gid))
        } else {
            name.trim().to_string()
        },
        is_existing: wire_flag_bool(parsed.exist_group.as_ref()),
    })
}

fn check_group_api_error(dec: &Value, default_msg: &str) -> Result<()> {
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(dec);
    if env.code_opt().unwrap_or(0) != 0 {
        let code = env.code_opt().unwrap_or(-1);
        let msg = if env.message().is_empty() {
            default_msg
        } else {
            env.message()
        };
        anyhow::bail!("{msg} (code {code})");
    }
    Ok(())
}

pub(crate) fn build_invite_members_params(
    group_id: &str,
    member_ids: &[String],
    imei: &str,
) -> Value {
    let clean_gid = strip_group_prefix(group_id);
    let member_types: Vec<i64> = vec![-1; member_ids.len()];
    json!({
        "grid": clean_gid,
        "members": member_ids,
        "memberTypes": member_types,
        "imei": imei,
        "clientLang": "vi",
    })
}

pub async fn invite_group_members(
    s: &Session,
    group_id: &str,
    member_ids: &[String],
) -> Result<()> {
    require_login(s)?;
    let clean_members: Vec<String> = member_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if clean_members.is_empty() {
        anyhow::bail!("Select at least 1 member");
    }
    let body = build_invite_members_params(group_id, &clean_members, &s.imei);
    let dec = s.api_post(registry::group::INVITE_V2, Some(&body)).await?;
    check_group_api_error(&dec, "Group invite failed")
}

pub async fn remove_group_member(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "members": [member_id.trim()],
        "imei": s.imei,
    });
    let dec = s.api_post(registry::group::KICKOUT, Some(&body)).await?;
    check_group_api_error(&dec, "Group kickout failed")
}

pub async fn update_group_name(s: &Session, group_id: &str, name: &str) -> Result<()> {
    require_login(s)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Group name must not be empty");
    }
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "gname": trimmed,
        "imei": s.imei,
    });
    let dec = s
        .api_post(registry::group::UPDATE_INFO, Some(&body))
        .await?;
    check_group_api_error(&dec, "Group rename failed")
}

pub(crate) fn build_update_group_settings_params(
    group_id: &str,
    settings: &crate::protocol::messaging::GroupSettings,
    imei: &str,
) -> Value {
    let flag = |b: bool| if b { 1 } else { 0 };
    json!({
        "grid": strip_group_prefix(group_id),
        "imei": imei,
        "blockName": flag(settings.block_name),
        "setTopicOnly": flag(settings.set_topic_only),
        "lockCreatePost": flag(settings.lock_create_post),
        "lockCreatePoll": flag(settings.lock_create_poll),
        "lockSendMsg": flag(settings.lock_send_msg),
        "joinAppr": flag(settings.join_appr),
        "signAdminMsg": flag(settings.sign_admin_msg),
        "enableMsgHistory": flag(settings.enable_msg_history),
        "lockViewMember": flag(settings.lock_view_member),
    })
}

pub async fn update_group_settings(
    s: &Session,
    group_id: &str,
    settings: &crate::protocol::messaging::GroupSettings,
) -> Result<()> {
    require_login(s)?;
    let params = build_update_group_settings_params(group_id, settings, &s.imei);
    let dec = s
        .api_get(registry::group::SETTING_UPDATE, Some(&params))
        .await?;
    check_group_api_error(&dec, "Group settings update failed")
}

async fn update_group_admin_role(
    s: &Session,
    spec: registry::CommandSpec,
    group_id: &str,
    member_id: &str,
    default_msg: &str,
) -> Result<()> {
    require_login(s)?;
    let params = json!({
        "grid": strip_group_prefix(group_id),
        "members": [member_id.trim()],
        "imei": s.imei,
    });
    let dec = s.api_get(spec, Some(&params)).await?;
    check_group_api_error(&dec, default_msg)
}

pub async fn add_group_admin(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    update_group_admin_role(
        s,
        registry::group::ADMINS_ADD,
        group_id,
        member_id,
        "Add group admin failed",
    )
    .await
}

pub async fn remove_group_admin(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    update_group_admin_role(
        s,
        registry::group::ADMINS_REMOVE,
        group_id,
        member_id,
        "Remove group admin failed",
    )
    .await
}

pub async fn change_group_owner(s: &Session, group_id: &str, new_owner_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "newAdminId": new_owner_id.trim(),
        "imei": s.imei,
        "language": "vi",
    });
    let dec = s
        .api_post(registry::group::CHANGE_OWNER, Some(&body))
        .await?;
    check_group_api_error(&dec, "Change group owner failed")
}

pub async fn leave_group(s: &Session, group_id: &str, silent: bool) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grids": [strip_group_prefix(group_id)],
        "imei": s.imei,
        "silent": if silent { 1 } else { 0 },
        "language": "vi",
    });
    let dec = s.api_post(registry::group::LEAVE, Some(&body)).await?;
    check_group_api_error(&dec, "Leave group failed")
}

pub async fn disperse_group(s: &Session, group_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "imei": s.imei,
    });
    let dec = s.api_post(registry::group::DISPERSE, Some(&body)).await?;
    check_group_api_error(&dec, "Disperse group failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_info_map_decodes_when_avt_and_full_avt_coexist() {
        let payload = json!({
            "gridInfoMap": {
                "1234567890": {
                    "name": "Team AloLite",
                    "groupName": "Team AloLite",
                    "avt": "https://s120-ava-grp-talk.zadn.vn/small.jpg",
                    "fullAvt": "https://s120-ava-grp-talk.zadn.vn/full.jpg",
                    "totalMember": 12,
                    "memVerList": ["1001_0", "1002_0"]
                }
            },
            "removedsGroup": []
        });
        let wire: GroupProfilesWireData = serde_json::from_value(payload).unwrap();
        let map = wire.typed_info_map();
        let info = map.get("1234567890").unwrap();
        assert_eq!(info.display_name().as_deref(), Some("Team AloLite"));
        assert_eq!(
            info.avatar().as_deref(),
            Some("https://s120-ava-grp-talk.zadn.vn/full.jpg")
        );
        assert_eq!(info.total_member(), 12);
    }

    #[tokio::test]
    async fn group_history_and_mini_profiles_fail_over_on_404_and_decrypt() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut paths = Vec::new();
                for (status, body) in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut raw = Vec::new();
                    while !raw.ends_with(b"\r\n\r\n") {
                        let mut b = [0u8];
                        stream.read_exact(&mut b).unwrap();
                        raw.push(b[0]);
                    }
                    let head = String::from_utf8(raw).unwrap();
                    let target = head
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let clen: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if clen > 0 {
                        let mut buf = vec![0u8; clen];
                        stream.read_exact(&mut buf).unwrap();
                    }
                    paths.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                paths
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let hist_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"msgs":[]}}"#).unwrap()
        })
        .to_string();
        let members_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(
                &key,
                r#"{"error_code":0,"data":{"profiles":{"101":{"zaloName":"Alice"}}}}"#
            ).unwrap()
        })
        .to_string();

        let (bad_group, bad_gh) = spawn(vec![(404, "missing".into())]);
        let (good_group, good_gh) = spawn(vec![(200, hist_enc)]);
        let (bad_prof, bad_ph) = spawn(vec![(404, "missing".into())]);
        let (good_prof, good_ph) = spawn(vec![(200, members_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.group = bad_group;
        s.domains
            .service_map_candidates
            .insert("group".into(), vec![good_group]);
        s.domains.profile = bad_prof;
        s.domains
            .service_map_candidates
            .insert("profile".into(), vec![good_prof]);

        let hist = get_group_history(&s, "g99", 20).await.unwrap();
        assert_eq!(hist["error_code"], 0);
        let profiles = get_mini_profiles(&s, &["101".into()]).await.unwrap();
        assert_eq!(profiles["101"].display_name().as_deref(), Some("Alice"));

        let _ = bad_gh.join().unwrap();
        let _ = bad_ph.join().unwrap();
        assert_eq!(good_gh.join().unwrap().len(), 1);
        assert_eq!(good_ph.join().unwrap().len(), 1);
    }

    #[test]
    fn build_create_group_params_matches_v2_wire_shape() {
        let params =
            build_create_group_params(12345, "Test 2 người", &["2001".to_string()], "imei-1");
        assert_eq!(params["clientId"], 12345);
        assert_eq!(params["gname"], "Test 2 người");
        assert_eq!(params["members"], json!(["2001"]));
        assert_eq!(params["memberTypes"], json!([-1]));
        assert_eq!(params["nameChanged"], 1);
        assert_eq!(params["createLink"], 1);
        assert_eq!(params["groupType"], 1);
    }

    #[test]
    fn build_invite_and_settings_params_match_wire_shape() {
        let inv = build_invite_members_params("g123", &["u1".into(), "u2".into()], "imei-1");
        assert_eq!(inv["grid"], "123");
        assert_eq!(inv["members"], json!(["u1", "u2"]));
        assert_eq!(inv["memberTypes"], json!([-1, -1]));

        let settings = crate::protocol::messaging::threads::GroupSettings {
            block_name: true,
            sign_admin_msg: true,
            enable_msg_history: true,
            ..Default::default()
        };
        let upd = build_update_group_settings_params("g123", &settings, "imei-1");
        assert_eq!(upd["grid"], "123");
        assert_eq!(upd["blockName"], 1);
        assert_eq!(upd["lockSendMsg"], 0);
        assert_eq!(upd["signAdminMsg"], 1);
        assert_eq!(upd["enableMsgHistory"], 1);
    }

    #[test]
    fn group_profiles_wire_data_extracts_string_and_numeric_removed_ids() {
        let wire: GroupProfilesWireData = serde_json::from_value(json!({
            "gridInfoMap": {},
            "removedsGroup": ["2793687419260627140", 123456, "g999"]
        }))
        .unwrap();
        let removed = wire.removed_ids();
        assert!(removed.contains("2793687419260627140"));
        assert!(removed.contains("123456"));
        assert!(removed.contains("999"));
    }
}
