pub mod types;
pub use types::*;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::Read;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::crypto::{encode_aes, md5_hex};
use crate::registry;
use crate::session::{urlencode, Session, SessionError};
use crate::wire::{
    error_text, next_client_message_id, obj, opt_url_str, require_login, strip_group_prefix,
    unwrap_data, val_u64, ErrorEnvelopeWireData, SendMessageReceipt, WireData,
};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_common::strip_vn_diacritics;

pub const DEFAULT_SUGGEST_MAX_WORDS: u32 = 4;

const STICKER_CATE_HIDDEN_OFF: u64 = 1;
const STICKER_CATE_HIDDEN_STORE: u64 = 5;

pub async fn send_sticker(
    s: &Session,
    to_id: &str,
    sticker_id: u64,
    cate_id: u64,
    sticker_type: u32,
    is_group: bool,
) -> Result<SendMessageReceipt> {
    send_sticker_with_client_id(
        s,
        to_id,
        sticker_id,
        cate_id,
        sticker_type,
        is_group,
        next_client_message_id(),
    )
    .await
}

pub async fn send_sticker_with_client_id(
    s: &Session,
    to_id: &str,
    sticker_id: u64,
    cate_id: u64,
    sticker_type: u32,
    is_group: bool,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let (spec, body) = if is_group {
        let clean_grid = strip_group_prefix(to_id);
        (
            registry::group::STICKER,
            obj(&[
                ("grid", json!(clean_grid)),
                ("stickerId", json!(sticker_id)),
                ("cateId", json!(cate_id)),
                ("type", json!(sticker_type)),
                ("clientId", json!(now)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]),
        )
    } else {
        (
            registry::message::STICKER,
            obj(&[
                ("toid", json!(to_id)),
                ("stickerId", json!(sticker_id)),
                ("cateId", json!(cate_id)),
                ("type", json!(sticker_type)),
                ("clientId", json!(now)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]),
        )
    };

    let resp = s.api_post(spec, Some(&body)).await?;
    let env = crate::wire::ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(SendMessageReceipt::from_wire(&resp))
}

mod fetch;
mod suggest;
mod wire_data;

pub use fetch::*;
pub use suggest::*;
use wire_data::{data_array, unix_now_secs};

#[cfg(test)]
mod tests;
