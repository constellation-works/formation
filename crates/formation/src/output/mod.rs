//! Owns command-result rendering and diagnostics and may import formation-core,
//! cw-app, cw-cli, clap, serde, serde_json, time, tracing-subscriber and unicode-width.
//!
//! This layer alone writes the standard streams, asks whether one is a terminal
//! and reads the output-format variable (STD-02 R15); `clippy.toml` refuses
//! every other module. It also installs the log subscriber on stderr.
#![expect(
    clippy::disallowed_methods,
    reason = "the one output layer owns stdout, stderr, terminal queries and the format variable"
)]

mod common;
mod completion;
mod duty;
mod grant;
mod group;
mod hook;
mod init;
mod mail;
mod rank;
mod request;
mod roster;
mod rule;
mod status;
mod unit;
mod update;
mod watch;

pub(crate) use common::Mode;
pub(crate) use common::attached_to_terminal;
pub(crate) use common::clap_usage_error;
pub(crate) use common::contract_usage_error;
pub(crate) use common::error;
pub(in crate::output) use common::failure;
pub(crate) use common::init_logging;
pub(crate) use common::input_failure;
pub(crate) use common::mode::resolve as resolve_mode;
pub(crate) use common::refusal;
pub(crate) use common::terminal::help_width;
pub(crate) use completion::write as completions;
pub(crate) use duty::result as duty_result;
pub(crate) use grant::{
    authority_list as grant_authority_list, group_list as grant_group_list,
    seat_list as grant_seat_list, write as grant_write,
};
pub(crate) use group::result as group_result;
pub(crate) use hook::{
    antigravity_prompt as hook_antigravity_prompt, antigravity_stop as hook_antigravity_stop,
    empty_object as hook_empty, hook_error, hook_json, hook_rewake, hook_trust, hook_usage,
    prompt as hook_prompt, stop as hook_stop,
};
pub(crate) use init::{uninstall, write as init};
pub(crate) use mail::{failure as mail_failure, result as mail_result, unnamed_join};
pub(crate) use rank::result as rank_result;
pub(crate) use request::write as request;
pub(crate) use roster::result as roster_result;
pub(crate) use rule::{
    Filter as RuleFilter, group_list as rule_group_list, house_check, seat_list as rule_seat_list,
    show as rule_show,
};
pub(crate) use status::write as status;
pub(crate) use unit::{legacy_unit_list, result as unit_result};
pub(crate) use update::write as update;
pub(crate) use watch::{
    SetListFormat as WatchSetListFormat, checked as watch_checked, exited as watch_exited,
    payload as watch_payload, set_result as watch_set_result, write as watch_write,
};
