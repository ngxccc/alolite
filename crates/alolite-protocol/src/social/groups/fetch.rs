//! Group list, profile, history, and member mini-profile fetch RPCs.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::wire::{value_str, GroupInfoWireData, GroupProfilesWireData, MiniProfileWireData};
use crate::messaging::threads::Thread;
use crate::registry;
use crate::session::Session;
use crate::wire::{obj, require_login, strip_group_prefix, unwrap_data};
use alolite_common::strip_vn_diacritics;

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

pub(super) fn extract_all_group_member_ids(info: &GroupInfoWireData) -> (Vec<String>, usize) {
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

pub(super) fn extract_group_member_ids(info: &GroupInfoWireData) -> (Vec<String>, usize) {
    let (mut sorted, total) = extract_all_group_member_ids(info);
    sorted.truncate(4);
    (sorted, total)
}

pub(super) fn format_multi_group_avatar(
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
