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
        profile: alolite_protocol::business::BizAccountProfile,
    },
    CatalogRegistered {
        request_id: String,
        enable: bool,
    },
    CatalogsLoaded {
        request_id: String,
        page: alolite_protocol::business::CatalogListPage,
    },
    CatalogMutated {
        request_id: String,
        result: alolite_protocol::business::CatalogMutationResult,
    },
    CatalogDeleted {
        request_id: String,
        catalog_id: String,
    },
    ProductsLoaded {
        request_id: String,
        catalog_id: String,
        page: alolite_protocol::business::ProductListPage,
    },
    ProductLoaded {
        request_id: String,
        item: alolite_protocol::business::ProductCatalogItem,
    },
    ProductMutated {
        request_id: String,
        result: alolite_protocol::business::ProductMutationResult,
    },
    ProductsDeleted {
        request_id: String,
        catalog_id: String,
        result: alolite_protocol::business::ProductDeleteResult,
    },
    ProductPhotoUploaded {
        request_id: String,
        photo: alolite_protocol::business::UploadedProductPhoto,
    },
}
