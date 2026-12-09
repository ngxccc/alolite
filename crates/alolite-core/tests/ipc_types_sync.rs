#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::let_underscore_must_use,
    reason = "Integration test helpers"
)]

use std::borrow::Cow;

use alolite_core::protocol::messaging::group_board::{
    BoardItemKind, BoardTopic, GroupBoardPage, GroupPinAction, ListGroupBoardRequest,
    OneOnOneReminder, PersonalTodo, PersonalTodoVerifyPage, PinnedTopicEntry, ReminderRepeatMode,
    ReminderResponses, SaveGroupTopicRequest, SaveOneOnOneReminderRequest, SavePersonalTodoRequest,
    UpdateGroupPinsRequest,
};
use std::error::Error;
use std::fs;
use std::path::Path;

use alolite_core::common::logger::{FindingLevel, LogEntry, ScanFinding};
use alolite_core::core::events::CallPhase;
use alolite_core::core::ipc::{
    BusinessCommand, BusinessEvent, CoreBootstrapSnapshot, CoreCommand, CoreErrorCode,
    CoreErrorDto, CoreErrorReason, CoreEventDto, DevCryptoInfo, DevDiagnosticsSnapshot,
    ImportSummaryDto, PinnedPackMeta,
};
use alolite_core::core::settings::AppSettings;
use alolite_core::protocol::business::{
    BizAccountInfo, BizAccountProfile, BizStartPageSettings, BusinessCategory, CatalogItem,
    CatalogListPage, CatalogListQuery, CatalogMutationResult, ProductCatalogItem,
    ProductDeleteResult, ProductDraft, ProductListPage, ProductListQuery, ProductMutationResult,
    ProductUpdateInput, QuickMessageCreateDraft, QuickMessageItem, QuickMessageMediaUpdate,
    QuickMessageUpdateDraft, QuickMessagesSnapshot, ServerAutoReplyDraft, ServerAutoReplyRule,
    ServerAutoReplyScope, ServerAutoReplySnapshot, UploadedProductPhoto,
};
use alolite_core::protocol::messaging::cards::{
    BankCardPayload, CardActionButton, ContactCardPayload, ECardPayload, InfoChatCard,
    LocationCard, OaCardItem, OaCardList, RichCardPayload,
};
use alolite_core::protocol::messaging::gifs::{GifCategory, GifItem};
use alolite_core::protocol::messaging::links::{
    LinkMetadata, UrlSafetyCheckResult, UrlSafetyVerdict,
};
use alolite_core::protocol::messaging::model::{
    DeliveryState, MessageKind, OutgoingMention, UnreadPolicy, WireMessageRef,
};
use alolite_core::protocol::messaging::polls::{
    CreatePollRequest, PollDetail, PollOption, PollRealtimeUpdate, PollUpdateAction,
};
use alolite_core::protocol::messaging::reactions::{
    ReactionEvent, ReactionSnapshotProvenance, ReactionSummary, ReactionVersion,
};
use alolite_core::protocol::messaging::send::MessageDeleteTarget;
use alolite_core::protocol::messaging::stickers::{StickerItem, StickerPackInfo};
use alolite_core::protocol::messaging::threads::entity::{
    SidebarMember, SidebarPresentation, Thread,
};
use alolite_core::protocol::messaging::threads::message::ChatMessage;
use alolite_core::protocol::messaging::unread::mute::MuteControlEvent;
use alolite_core::protocol::messaging::unread::state::UnreadState;
use alolite_core::protocol::session::account_settings::{
    AccountPrivacyPatch, AccountPrivacySettings, TwoFactorUpdateOutcome,
};
use alolite_core::protocol::social::friends::{FriendshipStatus, PhoneLookupResult};
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::services::call_media::{
    AudioDeviceInfo, AudioDeviceKind, AudioDeviceList, CameraDeviceInfo,
};
use alolite_core::services::updater::UpdateCheckResult;

use specta::datatype::{DataType, Fields, NamedReferenceType, Primitive, Reference};
use specta::{Format, Types};
use specta_typescript::Typescript;

struct IdentityFormat;

impl Format for IdentityFormat {
    fn map_types<'a>(
        &'a self,
        types: &Types,
    ) -> Result<Cow<'a, Types>, Box<dyn Error + Send + Sync + 'static>> {
        Ok(Cow::Owned(types.clone()))
    }

    fn map_type<'a>(
        &'a self,
        _types: &Types,
        dt: &DataType,
    ) -> Result<Cow<'a, DataType>, Box<dyn Error + Send + Sync + 'static>> {
        Ok(Cow::Owned(dt.clone()))
    }
}

fn remap_integers_to_number(dt: &mut DataType) {
    match dt {
        DataType::Primitive(p) => match p {
            Primitive::usize
            | Primitive::isize
            | Primitive::i64
            | Primitive::u64
            | Primitive::u128
            | Primitive::i128
            | Primitive::f32
            | Primitive::f64 => {
                *p = Primitive::i32;
            }
            _ => {}
        },
        DataType::List(l) => remap_integers_to_number(&mut l.ty),
        DataType::Map(m) => {
            remap_integers_to_number(m.key_ty_mut());
            remap_integers_to_number(m.value_ty_mut());
        }
        DataType::Struct(s) => match &mut s.fields {
            Fields::Unit => {}
            Fields::Unnamed(unnamed) => {
                for f in &mut unnamed.fields {
                    if let Some(ty) = &mut f.ty {
                        remap_integers_to_number(ty);
                    }
                }
            }
            Fields::Named(named) => {
                for (_, f) in &mut named.fields {
                    if let Some(ty) = &mut f.ty {
                        remap_integers_to_number(ty);
                    }
                }
            }
        },
        DataType::Enum(e) => {
            for (_, v) in &mut e.variants {
                match &mut v.fields {
                    Fields::Unit => {}
                    Fields::Unnamed(unnamed) => {
                        for f in &mut unnamed.fields {
                            if let Some(ty) = &mut f.ty {
                                remap_integers_to_number(ty);
                            }
                        }
                    }
                    Fields::Named(named) => {
                        for (_, f) in &mut named.fields {
                            if let Some(ty) = &mut f.ty {
                                remap_integers_to_number(ty);
                            }
                        }
                    }
                }
            }
        }
        DataType::Tuple(t) => {
            for elem in &mut t.elements {
                remap_integers_to_number(elem);
            }
        }
        DataType::Nullable(inner) => remap_integers_to_number(inner),
        DataType::Intersection(inners) => {
            for inner in inners {
                remap_integers_to_number(inner);
            }
        }
        DataType::Reference(Reference::Named(r)) => {
            if let NamedReferenceType::Inline { dt, .. } = &mut r.inner {
                remap_integers_to_number(dt);
            }
        }
        _ => {}
    }
}

pub fn generate_ipc_typescript() -> String {
    let types = Types::default()
        .register::<CoreCommand>()
        .register::<CoreErrorCode>()
        .register::<CoreErrorReason>()
        .register::<CoreErrorDto>()
        .register::<CoreEventDto>()
        .register::<CallPhase>()
        .register::<CoreBootstrapSnapshot>()
        .register::<DevDiagnosticsSnapshot>()
        .register::<ImportSummaryDto>()
        .register::<PinnedPackMeta>()
        .register::<DevCryptoInfo>()
        .register::<AppSettings>()
        .register::<AccountProfile>()
        .register::<LogEntry>()
        .register::<ScanFinding>()
        .register::<FindingLevel>()
        .register::<UpdateCheckResult>()
        .register::<FriendshipStatus>()
        .register::<PhoneLookupResult>()
        .register::<MuteControlEvent>()
        .register::<UnreadState>()
        .register::<StickerItem>()
        .register::<StickerPackInfo>()
        .register::<GifItem>()
        .register::<GifCategory>()
        .register::<LinkMetadata>()
        .register::<ReactionSummary>()
        .register::<ReactionEvent>()
        .register::<ReactionVersion>()
        .register::<ReactionSnapshotProvenance>()
        .register::<MessageKind>()
        .register::<WireMessageRef>()
        .register::<UnreadPolicy>()
        .register::<DeliveryState>()
        .register::<SidebarMember>()
        .register::<SidebarPresentation>()
        .register::<Thread>()
        .register::<ChatMessage>()
        .register::<OutgoingMention>()
        .register::<AudioDeviceKind>()
        .register::<AudioDeviceInfo>()
        .register::<AudioDeviceList>()
        .register::<CameraDeviceInfo>()
        .register::<alolite_core::core::AutoReplyRule>()
        .register::<ServerAutoReplyScope>()
        .register::<ServerAutoReplyRule>()
        .register::<ServerAutoReplyDraft>()
        .register::<ServerAutoReplySnapshot>()
        .register::<BusinessCommand>()
        .register::<BusinessEvent>()
        .register::<BusinessCategory>()
        .register::<BizAccountInfo>()
        .register::<BizStartPageSettings>()
        .register::<BizAccountProfile>()
        .register::<CatalogItem>()
        .register::<CatalogListQuery>()
        .register::<CatalogListPage>()
        .register::<CatalogMutationResult>()
        .register::<ProductCatalogItem>()
        .register::<ProductListQuery>()
        .register::<ProductListPage>()
        .register::<ProductDraft>()
        .register::<ProductUpdateInput>()
        .register::<ProductMutationResult>()
        .register::<ProductDeleteResult>()
        .register::<UploadedProductPhoto>()
        .register::<QuickMessageItem>()
        .register::<QuickMessagesSnapshot>()
        .register::<QuickMessageCreateDraft>()
        .register::<QuickMessageMediaUpdate>()
        .register::<QuickMessageUpdateDraft>()
        .register::<UrlSafetyVerdict>()
        .register::<UrlSafetyCheckResult>()
        .register::<AccountPrivacySettings>()
        .register::<AccountPrivacyPatch>()
        .register::<TwoFactorUpdateOutcome>()
        .register::<MessageDeleteTarget>()
        .register::<CreatePollRequest>()
        .register::<PollOption>()
        .register::<PollDetail>()
        .register::<PollUpdateAction>()
        .register::<PollRealtimeUpdate>()
        .register::<LocationCard>()
        .register::<CardActionButton>()
        .register::<ECardPayload>()
        .register::<InfoChatCard>()
        .register::<OaCardItem>()
        .register::<OaCardList>()
        .register::<BankCardPayload>()
        .register::<ContactCardPayload>()
        .register::<RichCardPayload>()
        .register::<BoardItemKind>()
        .register::<ReminderRepeatMode>()
        .register::<BoardTopic>()
        .register::<PinnedTopicEntry>()
        .register::<GroupBoardPage>()
        .register::<ReminderResponses>()
        .register::<ListGroupBoardRequest>()
        .register::<SaveGroupTopicRequest>()
        .register::<GroupPinAction>()
        .register::<UpdateGroupPinsRequest>()
        .register::<OneOnOneReminder>()
        .register::<PersonalTodo>()
        .register::<PersonalTodoVerifyPage>()
        .register::<SaveOneOnOneReminderRequest>()
        .register::<SavePersonalTodoRequest>()
        .register::<alolite_core::logger::LogCategory>()
        .register::<alolite_core::logger::LogCleanupRequest>()
        .register::<alolite_core::logger::LogCleanupSummary>();

    let types = specta_serde::Format
        .map_types(&types)
        .expect("serde formatting failed");
    let types = types.into_owned().map(|mut ndt| {
        let type_name = ndt.name.to_string();
        if let Some(dt) = &mut ndt.ty {
            remap_integers_to_number(dt);
            if let DataType::Struct(s) = dt {
                if let Fields::Named(named) = &mut s.fields {
                    for (field_name, f) in &mut named.fields {
                        if type_name == "ChatMessage" {
                            let is_core = matches!(
                                field_name.as_ref(),
                                "id" | "sender" | "text" | "time" | "is_outgoing" | "ts"
                            );
                            f.optional = !is_core;
                        } else if type_name == "SidebarPresentation" {
                            f.optional = matches!(
                                field_name.as_ref(),
                                "creator_id" | "admin_ids" | "group_settings"
                            );
                        } else if type_name == "Thread"
                            || type_name == "AppSettings"
                            || type_name == "UnreadState"
                            || type_name == "SidebarMember"
                        {
                            f.optional = false;
                        }
                    }
                }
            }
        }
        ndt
    });

    let header = concat!(
        "// Auto-generated by Specta (AloLite Code-as-SSOT Architecture).\n",
        "// DO NOT EDIT MANUALLY: changes will be overwritten by `cargo test -p alolite-core`.\n",
        "/* eslint-disable */\n",
        "/* tslint:disable */\n\n",
    );

    let ts = Typescript::default().header(header);
    ts.export(&types, IdentityFormat)
        .expect("Failed to export types")
}

#[test]
fn test_ipc_types_sync_with_frontend() {
    let output = generate_ipc_typescript().replace("\r\n", "\n");
    let dest_path = Path::new("../../apps/desktop/src/shared/types/ipc.generated.ts");

    if dest_path.exists() {
        let current_content = fs::read_to_string(dest_path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if current_content != output {
            let _ = fs::write(dest_path, &output);
            assert_eq!(
                current_content, output,
                "Generated IPC types were out of sync and have been updated. Please re-run test to confirm."
            );
        }
    } else {
        let _ = fs::write(dest_path, &output);
    }
}

#[test]
fn default_thread_and_unread_state_serialize_every_required_ts_field() {
    let dto = CoreEventDto::from(alolite_core::CoreEvent::ThreadsUpdated(vec![
        Thread::default(),
    ]));
    let value = serde_json::to_value(&dto).expect("serialize CoreEventDto");
    let thread = &value["payload"]["threads"][0];
    let unread = thread["unread"]
        .as_object()
        .expect("Thread.unread must serialize as an object");

    assert_eq!(unread.get("unread_ids"), Some(&serde_json::json!([])));
    assert_eq!(
        unread.get("mention_ids"),
        Some(&serde_json::json!([])),
        "UnreadState.mention_ids is non-optional in TypeScript and must not be skipped when empty"
    );
    assert!(
        unread.contains_key("muted_until") && unread["muted_until"].is_null(),
        "UnreadState.muted_until must serialize explicitly as null instead of being omitted"
    );
    assert!(thread["pinned_messages"].is_array());
    assert!(thread["presentation"]["members"].is_array());
}
