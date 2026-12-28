//! Thread display name, avatar, and group member hydration.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use super::fetch::{
    extract_all_group_member_ids, extract_group_member_ids, fetch_group_profiles,
    format_multi_group_avatar, get_mini_profiles,
};
use super::wire::{value_str, GroupInfoWireData, MiniProfileWireData};
use crate::messaging::threads::{
    avatar_http_url_count, is_generic_thread_name, should_replace_avatar, SidebarMember, Thread,
};
use crate::session::Session;
use crate::wire::strip_group_prefix;
use alolite_common::strip_vn_diacritics;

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
                    alolite_common::logger::log_error(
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
