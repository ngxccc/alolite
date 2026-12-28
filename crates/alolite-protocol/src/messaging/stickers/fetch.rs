use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OwnedPacksCache {
    fetched_at_secs: u64,
    expired_time_secs: u64,
    version: u64,
    packs: Vec<StickerPackInfo>,
}

fn builtin_onion_pack() -> StickerPackInfo {
    StickerPackInfo {
        id: 0,
        name: "Củ hành".to_string(),
        total_image: 30,
        icon_url: String::new(),
    }
}

async fn fetch_sticker_catalog_raw(s: &Session) -> Result<Vec<(StickerPackInfo, bool)>> {
    require_login(s)?;
    let key = s.session_key_bytes();
    if key.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::SessionMissingCredentials,
            "missing session key to load sticker store",
        )
        .into());
    }
    let encoded_param = urlencode(&encode_aes(key, "")?);
    let pq = format!(
        "{}?{}&params={encoded_param}",
        registry::sticker::CATEGORY_LIST_V2.path,
        s.common_params()
    );
    let resp = s
        .get_endpoint(
            registry::sticker::CATEGORY_LIST_V2.domain.service_key(),
            &pq,
        )
        .await?;
    let dec = s.maybe_decrypt(resp, key).await;
    let catalog = StickerCatalogWireData::from_value(dec.get("data").unwrap_or(&dec));

    let ex_ids: HashSet<u64> = catalog.excluded_ids();
    let data_url = catalog.data_url().or_else(|| {
        catalog
            .inline_data
            .is_none()
            .then(|| crate::endpoints::STICKER_CDN_ALL_CATE.to_string())
    });

    const MAX_STICKER_CATALOG_BYTES: usize = 32 * 1024 * 1024;
    let arr: Vec<Value> = if let Some(url) = data_url {
        if crate::ssrf::validate_public_http_url(&url).is_ok() {
            match s.http.get(&url).send().await {
                Ok(mut cdn_resp) if cdn_resp.status().is_success() => {
                    let mut raw_bytes = Vec::new();
                    let mut exceeded = false;
                    while let Ok(Some(chunk)) = cdn_resp.chunk().await {
                        if raw_bytes.len().saturating_add(chunk.len()) > MAX_STICKER_CATALOG_BYTES {
                            exceeded = true;
                            break;
                        }
                        raw_bytes.extend_from_slice(&chunk);
                    }
                    if exceeded {
                        catalog.inline_data.unwrap_or_default()
                    } else {
                        let json_text =
                            if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b
                            {
                                let mut gz = flate2::read::GzDecoder::new(&raw_bytes[..])
                                    .take((MAX_STICKER_CATALOG_BYTES + 1) as u64);
                                let mut out = Vec::new();
                                gz.read_to_end(&mut out)?;
                                if out.len() > MAX_STICKER_CATALOG_BYTES {
                                    anyhow::bail!("sticker catalog gzip exceeds size limit");
                                }
                                String::from_utf8(out)?
                            } else {
                                String::from_utf8_lossy(&raw_bytes).into_owned()
                            };
                        serde_json::from_str(&json_text)
                            .ok()
                            .or(catalog.inline_data)
                            .unwrap_or_default()
                    }
                }
                _ => catalog.inline_data.unwrap_or_default(),
            }
        } else {
            catalog.inline_data.unwrap_or_default()
        }
    } else {
        catalog.inline_data.unwrap_or_default()
    };

    let mut packs = Vec::with_capacity(arr.len());
    for item in arr {
        let pack = StickerPackWireData::from_value(&item);
        let Some(id) = pack.id() else {
            continue;
        };
        if id == 0 || ex_ids.contains(&id) {
            continue;
        }
        let name = pack.name();
        if name.is_empty() || name.to_lowercase().contains("test") {
            continue;
        }
        let store_hidden = pack.is_store_hidden();
        packs.push((
            StickerPackInfo {
                id,
                name,
                total_image: pack.total_image(),
                icon_url: pack.icon_url(),
            },
            store_hidden,
        ));
    }
    Ok(packs)
}

pub async fn fetch_sticker_store_packs(s: &Session) -> Result<Vec<StickerPackInfo>> {
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join("store_packs.json");
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<Vec<StickerPackInfo>>(&raw_cache) {
            if cached.len() >= 20 {
                return Ok(cached);
            }
        }
    }

    let raw = fetch_sticker_catalog_raw(s).await?;
    let mut packs: Vec<StickerPackInfo> = raw
        .into_iter()
        .filter(|(_, hidden)| !hidden)
        .map(|(pack, _)| pack)
        .collect();

    packs.sort_by_key(|p| Reverse(p.id));
    if let Ok(txt) = serde_json::to_string(&packs) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort sticker cache write"
        )]
        let _ = std::fs::write(&cache_path, txt);
    }
    Ok(packs)
}

pub async fn fetch_sticker_category_info(
    s: &Session,
    cate_id: u64,
) -> Result<Option<StickerPackInfo>> {
    if cate_id == 0 {
        return Ok(Some(builtin_onion_pack()));
    }
    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::CATEGORY_INFO,
            Some(&json!({ "cid": cate_id })),
        )
        .await?;
    let wire = StickerPackWireData::from_value(dec.get("data").unwrap_or(&dec));
    Ok(wire.into_pack_info())
}

pub async fn fetch_owned_sticker_packs(s: &Session) -> Result<Vec<StickerPackInfo>> {
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join("owned_packs.json");
    let now = unix_now_secs();
    let cached_fallback = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<OwnedPacksCache>(&raw).ok());

    if let Some(ref cached) = cached_fallback {
        let ttl = cached.expired_time_secs.max(300);
        if !cached.packs.is_empty() && now.saturating_sub(cached.fetched_at_secs) < ttl {
            return Ok(cached.packs.clone());
        }
    }

    require_login(s)?;
    let dec = match s
        .api_get(
            registry::sticker::PERSONALIZED_LIST,
            Some(&json!({ "imei": s.imei })),
        )
        .await
    {
        Ok(dec) => dec,
        Err(err) => {
            if let Some(cached) = cached_fallback {
                if !cached.packs.is_empty() {
                    return Ok(cached.packs);
                }
            }
            return Err(err);
        }
    };

    let personal = PersonalizedStickerListWireData::from_value(dec.get("data").unwrap_or(&dec));
    let cate_ids = personal.cate_ids();

    let mut catalog_by_id: HashMap<u64, StickerPackInfo> = HashMap::new();
    if let Ok(raw_catalog) = fetch_sticker_catalog_raw(s).await {
        for (pack, _) in raw_catalog {
            catalog_by_id.insert(pack.id, pack);
        }
    } else if let Ok(store_packs) = fetch_sticker_store_packs(s).await {
        for pack in store_packs {
            catalog_by_id.insert(pack.id, pack);
        }
    }

    let mut resolved = Vec::with_capacity(cate_ids.len());
    let mut seen = HashSet::with_capacity(cate_ids.len());
    for cid in cate_ids {
        if !seen.insert(cid) {
            continue;
        }
        if cid == 0 {
            resolved.push(builtin_onion_pack());
            continue;
        }
        if let Some(pack) = catalog_by_id.get(&cid) {
            resolved.push(pack.clone());
            continue;
        }
        if let Ok(Some(pack)) = fetch_sticker_category_info(s, cid).await {
            resolved.push(pack);
        }
    }

    if !resolved.is_empty() {
        let entry = OwnedPacksCache {
            fetched_at_secs: now,
            expired_time_secs: personal.expired_time_secs(),
            version: personal.version(),
            packs: resolved.clone(),
        };
        if let Ok(txt) = serde_json::to_string(&entry) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(resolved)
}

pub async fn fetch_sticker_pack_items(
    s: &Session,
    cate_id: u64,
    pack_name: &str,
) -> Result<Vec<StickerItem>> {
    if cate_id == 0 {
        return Ok((1..=30)
            .map(|id| StickerItem {
                sticker_id: id,
                cate_id: 0,
                sticker_type: 7,
                label: format!("Củ hành #{id}"),
                ..Default::default()
            })
            .collect());
    }

    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("pack_v2_{cate_id}.json"));
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<Vec<StickerItem>>(&raw_cache) {
            if !cached.is_empty() {
                return Ok(cached);
            }
        }
    }

    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::CATEGORY_DETAIL,
            Some(&json!({ "cid": cate_id.to_string() })),
        )
        .await?;
    let arr = data_array(&dec);

    let mut items = Vec::with_capacity(arr.len());
    for (idx, it) in arr.iter().enumerate() {
        let wire = StickerItemWireData::from_value(it);
        let Some(sid) = wire.id() else {
            continue;
        };
        items.push(wire.to_sticker_item(
            sid,
            wire.cate_id(cate_id),
            format!("{pack_name} #{}", idx + 1),
        ));
    }

    if !items.is_empty() {
        if let Ok(txt) = serde_json::to_string(&items) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(items)
}

pub async fn fetch_sticker_detail(s: &Session, sticker_id: u64) -> Result<StickerItem> {
    let cache_dir = s.paths.stickers_cache_dir();
    let cache_path = cache_dir.join(format!("detail_{sticker_id}.json"));
    let read_path = cache_path.clone();
    if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
        std::fs::read_to_string(&read_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<StickerItem>(&raw).ok())
            .filter(|item| item.sticker_id == sticker_id)
    })
    .await
    {
        return Ok(cached);
    }

    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::STICKER_DETAIL,
            Some(&json!({ "sid": sticker_id })),
        )
        .await?;
    let env = ErrorEnvelopeWireData::parse(&dec);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let payload = unwrap_data(&dec);
    let wire = StickerItemWireData::from_value(payload);
    let parsed_id = wire.id().or_else(|| wire.sticker_id());
    let sid = parsed_id.unwrap_or(sticker_id);
    let item = wire.to_sticker_item(sid, wire.cate_id_snake(), format!("Sticker #{sid}"));

    let has_descriptor = parsed_id.is_some()
        || item.sprite_url.is_some()
        || item.thumb_url.is_some()
        || item.total_frames > 0;
    if has_descriptor {
        if let Ok(txt) = serde_json::to_string(&item) {
            let write_dir = cache_dir;
            let write_path = cache_path;
            if let Err(err) = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                std::fs::create_dir_all(&write_dir)?;
                let tmp = write_path.with_extension("json.tmp");
                std::fs::write(&tmp, txt)?;
                std::fs::rename(&tmp, &write_path)?;
                Ok(())
            })
            .await
            {
                alolite_common::logger::log_error("stickers::detail_cache", &err.to_string());
            }
        }
    }
    Ok(item)
}
