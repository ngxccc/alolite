use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    self, strip_group_prefix, unwrap_data, val_i64, ErrorEnvelopeWireData,
};

const GROUP_ITEM_TYPE: i64 = 1;
const DIRECT_ITEM_TYPE: i64 = 0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentSearchEntry {
    pub thread_id: String,
    pub is_group: bool,
    pub last_update_time: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentSearchState {
    pub version: i64,
    pub items: Vec<RecentSearchEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct RecentSearchItemWireData {
    #[serde(rename = "userId", alias = "uid")]
    user_id: Option<Value>,
    #[serde(rename = "type")]
    item_type: Option<Value>,
    #[serde(rename = "last_update_time", alias = "lastUpdateTime")]
    last_update_time: Option<Value>,
}

impl RecentSearchItemWireData {
    fn into_entry(self) -> Option<RecentSearchEntry> {
        let raw_id = wire::field_str(self.user_id.as_ref())?;
        let trimmed = raw_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        let item_type = val_i64(self.item_type.as_ref()).unwrap_or(0);
        let is_group = item_type == GROUP_ITEM_TYPE || trimmed.starts_with("group_");
        let thread_id = if is_group && !trimmed.starts_with("group_") {
            format!("group_{trimmed}")
        } else {
            trimmed.to_string()
        };
        let last_update_time = val_i64(self.last_update_time.as_ref()).unwrap_or(0);
        Some(RecentSearchEntry {
            thread_id,
            is_group,
            last_update_time,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct RecentSearchListWireData {
    version: Option<Value>,
    list_recent: Vec<RecentSearchItemWireData>,
}

impl RecentSearchListWireData {
    fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}

pub fn parse_recent_search_response(resp: &Value, fallback_version: i64) -> RecentSearchState {
    let data = unwrap_data(resp);
    let wire = RecentSearchListWireData::from_value(data);
    let version = val_i64(wire.version.as_ref()).unwrap_or(fallback_version);
    let items = wire
        .list_recent
        .into_iter()
        .filter_map(RecentSearchItemWireData::into_entry)
        .collect();
    RecentSearchState { version, items }
}

pub fn build_recent_search_update_params(
    items: &[RecentSearchEntry],
    version: i64,
    imei: &str,
) -> Value {
    let list_recent: Vec<Value> = items
        .iter()
        .filter_map(|entry| {
            let clean_id = strip_group_prefix(entry.thread_id.trim());
            if clean_id.is_empty() {
                return None;
            }
            Some(json!({
                "userId": clean_id,
                "type": if entry.is_group { GROUP_ITEM_TYPE } else { DIRECT_ITEM_TYPE },
                "last_update_time": entry.last_update_time,
            }))
        })
        .collect();

    json!({
        "list_recent": list_recent,
        "version": version,
        "list_keyword": [],
        "imei": imei,
    })
}

pub async fn fetch_recent_searches(s: &Session, version: i64) -> Result<RecentSearchState> {
    let params = json!({
        "version": version,
        "imei": s.imei,
    });
    let resp = s
        .api_get(registry::recent_search::LIST, Some(&params))
        .await?;
    let head = ErrorEnvelopeWireData::parse(&resp);
    if head.code() != 0 {
        bail!(
            "recentsearch/list error {}: {}",
            head.code(),
            head.message()
        );
    }
    Ok(parse_recent_search_response(&resp, version))
}

pub async fn update_recent_searches(
    s: &Session,
    items: &[RecentSearchEntry],
    version: i64,
) -> Result<RecentSearchState> {
    let params = build_recent_search_update_params(items, version, &s.imei);
    let resp = s
        .api_post(registry::recent_search::UPDATE, Some(&params))
        .await?;
    let head = ErrorEnvelopeWireData::parse(&resp);
    let code = head.code();
    if code == 160 || code == 266 {
        let latest = fetch_recent_searches(s, 0).await?;
        let retry_params = build_recent_search_update_params(items, latest.version, &s.imei);
        let retry_resp = s
            .api_post(registry::recent_search::UPDATE, Some(&retry_params))
            .await?;
        let retry_head = ErrorEnvelopeWireData::parse(&retry_resp);
        if retry_head.code() != 0 {
            bail!(
                "recentsearch/update retry error {}: {}",
                retry_head.code(),
                retry_head.message()
            );
        }
        return Ok(parse_recent_search_response(&retry_resp, latest.version));
    }
    if code != 0 {
        bail!("recentsearch/update error {}: {}", code, head.message());
    }
    Ok(parse_recent_search_response(&resp, version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_recent_search_response_normalizes_group_prefix() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "version": 42,
                "list_recent": [
                    { "userId": "112233", "type": 0, "last_update_time": 1700000001 },
                    { "userId": "998877", "type": 1, "last_update_time": 1700000002 },
                    { "userId": "group_445566", "type": 1, "last_update_time": 1700000003 },
                    { "userId": "", "type": 0 }
                ]
            }
        });

        let parsed = parse_recent_search_response(&resp, 0);
        assert_eq!(parsed.version, 42);
        assert_eq!(
            parsed.items,
            vec![
                RecentSearchEntry {
                    thread_id: "112233".into(),
                    is_group: false,
                    last_update_time: 1700000001,
                },
                RecentSearchEntry {
                    thread_id: "group_998877".into(),
                    is_group: true,
                    last_update_time: 1700000002,
                },
                RecentSearchEntry {
                    thread_id: "group_445566".into(),
                    is_group: true,
                    last_update_time: 1700000003,
                },
            ]
        );
    }

    #[test]
    fn build_recent_search_update_params_strips_group_prefix() {
        let payload = build_recent_search_update_params(
            &[
                RecentSearchEntry {
                    thread_id: "group_998877".into(),
                    is_group: true,
                    last_update_time: 1700000002,
                },
                RecentSearchEntry {
                    thread_id: "112233".into(),
                    is_group: false,
                    last_update_time: 1700000001,
                },
            ],
            7,
            "imei-1",
        );

        assert_eq!(payload["version"], 7);
        assert_eq!(payload["imei"], "imei-1");
        assert_eq!(payload["list_keyword"], json!([]));
        assert_eq!(
            payload["list_recent"],
            json!([
                { "userId": "998877", "type": 1, "last_update_time": 1700000002 },
                { "userId": "112233", "type": 0, "last_update_time": 1700000001 },
            ])
        );
    }
}
