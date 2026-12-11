use serde::{Deserialize, Serialize};

pub use crate::core::events::CoreEventDto;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum UpdateDownloadPhase {
    Idle,
    Downloading,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(tag = "type", content = "payload")]
pub enum BusinessEvent {
    BizAccountLoaded {
        request_id: String,
        profile: crate::protocol::business::BizAccountProfile,
    },
    CatalogRegistered {
        request_id: String,
        enable: bool,
    },
    CatalogsLoaded {
        request_id: String,
        page: crate::protocol::business::CatalogListPage,
    },
    CatalogMutated {
        request_id: String,
        result: crate::protocol::business::CatalogMutationResult,
    },
    CatalogDeleted {
        request_id: String,
        catalog_id: String,
    },
    ProductsLoaded {
        request_id: String,
        catalog_id: String,
        page: crate::protocol::business::ProductListPage,
    },
    ProductLoaded {
        request_id: String,
        item: crate::protocol::business::ProductCatalogItem,
    },
    ProductMutated {
        request_id: String,
        result: crate::protocol::business::ProductMutationResult,
    },
    ProductsDeleted {
        request_id: String,
        catalog_id: String,
        result: crate::protocol::business::ProductDeleteResult,
    },
    ProductPhotoUploaded {
        request_id: String,
        photo: crate::protocol::business::UploadedProductPhoto,
    },
}
