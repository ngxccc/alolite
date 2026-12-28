//! Group profile fetching, thread name/avatar resolution, and group mutation RPCs.

mod fetch;
mod mutations;
mod resolve;
#[cfg(test)]
mod tests;
mod wire;

pub use fetch::{
    fetch_group_profiles, get_group_history, get_group_history_raw, get_groups, get_mini_profiles,
};
pub use mutations::{
    add_group_admin, change_group_owner, create_group, disperse_group, invite_group_members,
    leave_group, remove_group_admin, remove_group_member, update_group_name, update_group_settings,
    CreateGroupResult,
};
pub use resolve::{resolve_thread_names, resolve_thread_names_with_removed};
pub use wire::{
    GroupInfoWireData, GroupProfilesWireData, GroupSettingWireData, MiniProfileWireData,
};
