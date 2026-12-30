//! Thread pin, hidden chat, delete conversation, and archived chat mutations.

pub mod types;
pub use types::*;

mod archived;
mod hidden;
mod pinned;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_controls;

pub use archived::{
    extract_archived_chat_controls, get_archived_conversations, parse_archived_chat_list_response,
    parse_archived_chat_update_response, update_archived_conversation,
};
pub use hidden::{
    delete_conversation, extract_hidden_chat_controls, get_hidden_conversations,
    parse_hidden_conversations_response, reset_hidden_pin, set_hidden_conversation,
    update_hidden_pin,
};
pub use pinned::{
    extract_pinned_controls, fetch_pinned_topics, get_pinned, get_pinned_refs,
    parse_pinned_conversations_response, parse_pinned_thread_ref, update_pinned_conversation,
};
