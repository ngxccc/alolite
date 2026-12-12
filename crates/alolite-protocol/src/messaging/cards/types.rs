use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct LocationCard {
    pub title: String,
    pub description: String,
    pub href: Option<String>,
    pub thumb: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub place_id: Option<String>,
    pub is_user_location: bool,
    pub source_id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CardActionButton {
    pub action_id: String,
    pub title: String,
    pub href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ECardPayload {
    pub title: String,
    pub description: String,
    pub preview_text: String,
    pub thumb: Option<String>,
    pub href: Option<String>,
    pub layout_type: Option<i32>,
    pub card_type: Option<String>,
    pub actions: Vec<CardActionButton>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct InfoChatCard {
    pub title: String,
    pub description: String,
    pub action: String,
    pub actions: Vec<CardActionButton>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct OaCardItem {
    pub title: String,
    pub description: String,
    pub thumb: Option<String>,
    pub href: Option<String>,
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct OaCardList {
    pub items: Vec<OaCardItem>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct BankCardPayload {
    pub account_id: String,
    pub id: String,
    pub bank_logo: Option<String>,
    pub bank_name: String,
    pub bank_number: String,
    pub bin: String,
    pub holder_name: String,
    pub is_default: bool,
    pub is_public: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ContactCardPayload {
    pub user_id: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub phone: Option<String>,
    pub qr_code_url: Option<String>,
    pub href: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RichCardPayload {
    Location(LocationCard),
    ECard(ECardPayload),
    InfoChat(InfoChatCard),
    Oa(OaCardList),
    BankCard(BankCardPayload),
    ContactCard(ContactCardPayload),
}
