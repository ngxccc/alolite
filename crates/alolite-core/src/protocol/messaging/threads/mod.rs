pub mod contact;
pub mod entity;
pub mod key;
pub mod labels;
pub mod merge;
pub mod message;
pub mod mutations;

pub use contact::{
    avatar_file_key, avatar_http_url_count, avatar_url_time, is_generic_thread_name,
    should_replace_avatar, threads_represent_same_contact,
};
pub use entity::{GroupSettings, SidebarMember, SidebarPresentation, Thread};
pub use key::ThreadKey;
pub use labels::{ConversationLabel, ConversationLabelsSnapshot};
pub(super) use merge::MessageIdentityIndex;
pub use merge::{deduplicate_threads, merge_sent_message, merge_thread_into};
pub use message::{ChatMessage, RecallPolicy, RECALLED_PLACEHOLDER};
pub use mutations::{
    delete_conversation, extract_archived_chat_controls, extract_hidden_chat_controls,
    extract_pinned_controls, fetch_pinned_topics, get_archived_conversations,
    get_hidden_conversations, get_pinned, get_pinned_refs, parse_archived_chat_list_response,
    parse_archived_chat_update_response, parse_pinned_conversations_response,
    parse_pinned_thread_ref, set_hidden_conversation, update_archived_conversation,
    update_pinned_conversation, ArchivedChatControlEvent, ArchivedChatSnapshot,
    ArchivedChatUpdateAck, ArchivedThreadRef, DeleteConversationAnchor, HiddenChatControlEvent,
    HiddenChatSnapshot, HiddenChatThreadRef, PinnedControlEvent, PinnedThreadRef,
};
