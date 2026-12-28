use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::messaging::gifs::{
    fetch_gif_categories, fetch_gifs_by_category, fetch_trending_gifs, search_gifs,
    DEFAULT_GIF_LIMIT,
};
use alolite_protocol::messaging::stickers::{
    fetch_owned_sticker_packs, fetch_sticker_detail, fetch_sticker_pack_items,
    fetch_sticker_store_packs, fetch_sticker_suggest_keyword_set, search_stickers_by_keyword,
};
use alolite_protocol::session::{Session, SessionError, SessionStatus};

impl CoreEngine {
    pub async fn fetch_sticker_store(&self) {
        let s = self.session_snapshot();
        match fetch_sticker_store_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::StickerStoreLoaded(packs)),
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_store", &e.to_string());
                self.emit(CoreEvent::StickerStoreLoaded(Vec::new()));
                let status = if e
                    .downcast_ref::<alolite_common::error::TypedCoreError>()
                    .and_then(|t| t.reason)
                    == Some(alolite_common::error::CoreErrorReason::SessionMissingCredentials)
                {
                    "Phiên đăng nhập thiếu thông tin xác thực để tải kho nhãn dán.".to_string()
                } else {
                    format!("Không tải được kho nhãn dán: {e}")
                };
                self.emit(CoreEvent::StatusUpdate(status));
            }
        }
    }

    pub async fn fetch_owned_sticker_packs(&self) {
        let s = self.session_snapshot();
        match fetch_owned_sticker_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::OwnedStickerPacksLoaded(packs)),
            Err(e) => {
                alolite_common::logger::log_error(
                    "core::fetch_owned_sticker_packs",
                    &e.to_string(),
                );
                self.emit(CoreEvent::OwnedStickerPacksLoaded(Vec::new()));
            }
        }
    }

    pub async fn fetch_sticker_pack(&self, cate_id: u64, name: String) {
        let s = self.session_snapshot();
        match fetch_sticker_pack_items(&s, cate_id, &name).await {
            Ok(items) => self.emit(CoreEvent::StickerPackItemsLoaded {
                cate_id,
                name,
                items,
            }),
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_pack", &e.to_string());
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không tải được bộ nhãn \"{name}\": {e}"
                )));
            }
        }
    }

    pub async fn fetch_sticker_detail(&self, sticker_id: u64) {
        if sticker_id == 0 {
            return;
        }
        let (s, uin, epoch) = self.session_rpc_context();
        match fetch_sticker_detail(&s, sticker_id).await {
            Ok(item) => {
                if !self.store.matches_account_epoch(&uin, epoch) {
                    return;
                }
                self.emit(CoreEvent::StickerDetailLoaded { item });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_detail", &e.to_string());
                if self.store.matches_account_epoch(&uin, epoch) {
                    self.emit(CoreEvent::StickerDetailFailed { sticker_id });
                }
            }
        }
    }

    pub async fn search_stickers(&self, keyword: String) {
        let s = self.session_snapshot();
        match search_stickers_by_keyword(&s, &keyword).await {
            Ok(items) => {
                self.emit(CoreEvent::StickerSearchResults { keyword, items });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::search_stickers", &e.to_string());
                self.emit(CoreEvent::StickerSearchResults {
                    keyword,
                    items: Vec::new(),
                });
            }
        }
    }

    pub async fn suggest_composer_stickers(&self, keyword: String) {
        let s = self.session_snapshot();
        let items = search_stickers_by_keyword(&s, &keyword)
            .await
            .unwrap_or_default();
        self.emit(CoreEvent::ComposerStickerSuggestions { keyword, items });
    }

    pub(super) async fn prefetch_stickers_for_session(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if self.sink.is_headless()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let (kw_res, owned_res) = tokio::join!(
            fetch_sticker_suggest_keyword_set(s),
            fetch_owned_sticker_packs(s),
        );
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Ok(kw_set) = kw_res {
            if !kw_set.keywords.is_empty() {
                self.emit(CoreEvent::StickerSuggestKeywordsLoaded {
                    keywords: kw_set.keywords,
                    max_words: kw_set.max_words,
                });
            }
        }
        if let Ok(packs) = owned_res {
            if !packs.is_empty() {
                self.emit(CoreEvent::OwnedStickerPacksLoaded(packs));
            }
        }
    }

    pub async fn fetch_trending_gifs(self: &Arc<Self>, offset: u32, limit: u32) {
        let settings = self.settings();
        if !settings.enable_gif_search {
            self.emit(CoreEvent::TrendingGifsLoaded {
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_trending_gifs(&s, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::TrendingGifsLoaded {
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_trending_gifs", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::TrendingGifsLoaded {
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tải GIF thịnh hành.".into()
                    } else {
                        "Không thể tải danh sách GIF thịnh hành. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn search_gifs(self: &Arc<Self>, keyword: String, offset: u32, limit: u32) {
        let settings = self.settings();
        if !settings.enable_gif_search || keyword.trim().is_empty() {
            self.emit(CoreEvent::GifSearchResults {
                keyword,
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = search_gifs(&s, &keyword, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::GifSearchResults {
                    keyword,
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::search_gifs", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::GifSearchResults {
                    keyword,
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tìm kiếm GIF.".into()
                    } else {
                        "Không thể tìm kiếm GIF lúc này. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tìm GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn fetch_gif_categories(self: &Arc<Self>) {
        if !self.settings().enable_gif_search {
            self.emit(CoreEvent::GifCategoriesLoaded {
                categories: Vec::new(),
                error: None,
            });
            return;
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_gif_categories(&s, 0, 30).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(categories) => {
                if let Ok(mut map) = self.gif_category_names.lock() {
                    map.clear();
                    for c in &categories {
                        map.insert(c.id, c.name.clone());
                    }
                }
                self.emit(CoreEvent::GifCategoriesLoaded {
                    categories,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_gif_categories", &e.to_string());
                self.emit(CoreEvent::GifCategoriesLoaded {
                    categories: Vec::new(),
                    error: Some("Không thể tải danh mục GIF.".into()),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải danh mục GIF vì phiên đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn fetch_gifs_by_category(self: &Arc<Self>, cate_id: u64, offset: u32, limit: u32) {
        if !self.settings().enable_gif_search {
            self.emit(CoreEvent::GifCategoryItemsLoaded {
                cate_id,
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_gifs_by_category(&s, cate_id, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        let res = match res {
            Ok(items) => Ok(items),
            Err(e)
                if SessionStatus::from_error(&e) != SessionStatus::Expired
                    && e.downcast_ref::<SessionError>()
                        .is_some_and(|se| se.code == 212) =>
            {
                let cate_name = self
                    .gif_category_names
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&cate_id).cloned());
                if let Some(name) = cate_name.filter(|n| !n.trim().is_empty()) {
                    let fallback = search_gifs(&s, &name, offset, effective_limit).await;
                    if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                        return;
                    }
                    fallback
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        };
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::GifCategoryItemsLoaded {
                    cate_id,
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_gifs_by_category", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::GifCategoryItemsLoaded {
                    cate_id,
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tải GIF.".into()
                    } else {
                        "Không thể tải GIF theo danh mục. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }
}
