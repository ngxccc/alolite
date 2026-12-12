pub mod constants;
pub use constants::*;

use std::path::Path;

use serde::{Deserialize, Serialize};

use alolite_protocol::messaging::StickerItem;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PresetSticker {
    pub sticker_id: u64,
    pub cate_id: u64,
    pub sticker_type: u32,
    pub label: &'static str,
}

impl PresetSticker {
    pub fn to_item(self) -> StickerItem {
        StickerItem {
            sticker_id: self.sticker_id,
            cate_id: self.cate_id,
            sticker_type: self.sticker_type,
            label: self.label.to_string(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomStickerPack {
    pub cate_id: u64,
    pub name: String,
    pub sticker_ids: Vec<u64>,
    #[serde(default = "default_sticker_type_7")]
    pub sticker_type: u32,
}

fn default_sticker_type_7() -> u32 {
    7
}

pub fn load_custom_sticker_packs(path: impl AsRef<Path>) -> Vec<CustomStickerPack> {
    std::fs::read_to_string(path.as_ref())
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<CustomStickerPack>>(&s).ok())
        .unwrap_or_default()
}

pub fn export_custom_stickers_template(path: impl AsRef<Path>) -> std::io::Result<()> {
    let sample = vec![CustomStickerPack {
        cate_id: 99001,
        name: "Custom Pack Mẫu".into(),
        sticker_ids: vec![98930, 98931, 98932, 101001, 101002],
        sticker_type: 7,
    }];
    let text = serde_json::to_string_pretty(&sample).unwrap_or_default();
    std::fs::write(path.as_ref(), text)
}

pub fn builtin_pack_stickers(
    cate_id: u64,
    custom_packs: &[CustomStickerPack],
) -> Option<Vec<StickerItem>> {
    if cate_id == AMI_FAT_CAT_CATE_ID {
        return None;
    }
    for custom in custom_packs {
        if custom.cate_id == cate_id {
            return Some(
                custom
                    .sticker_ids
                    .iter()
                    .enumerate()
                    .map(|(i, &sid)| StickerItem {
                        sticker_id: sid,
                        cate_id: custom.cate_id,
                        sticker_type: custom.sticker_type,
                        label: format!("{} #{}", custom.name, i + 1),
                        ..Default::default()
                    })
                    .collect(),
            );
        }
    }
    let (name, ids): (&str, Vec<u64>) = match cate_id {
        61900 => ("Zapy Dô Tri", (98930..=98941).collect()),
        12815 => ("Bé Hai", (101001..=101030).collect()),
        12748 => ("Cò Lõ Đi Làm", (99978..=99997).collect()),
        12705 => ("Mèo Meon", (99278..=99293).collect()),
        12718 => ("Gấu Cay", (99486..=99501).collect()),
        12045 => (
            "Zameo Rốn Lồi",
            (47614..=47624).chain(47626..=47633).collect(),
        ),
        11150 => ("Bé Dúi", (34107..=34110).chain(34827..=34837).collect()),
        10186 => ("Đậu Đỏ", (18974..=18995).collect()),
        10177 => ("Heo Luci", (18847..=18871).collect()),
        10117 => ("Chó Toto", (17745..=17764).collect()),
        _ => return None,
    };
    Some(
        ids.into_iter()
            .enumerate()
            .map(|(i, sid)| StickerItem {
                sticker_id: sid,
                cate_id,
                sticker_type: 7,
                label: format!("{name} #{}", i + 1),
                ..Default::default()
            })
            .collect(),
    )
}
