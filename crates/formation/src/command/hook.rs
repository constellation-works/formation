//! Decode host inputs and map the delivery outcome to the host protocol.

use clap::{Args, ValueEnum};
use formation_core::Env;
use formation_core::app::hook::{self, Command, Event, Session};
use serde_json::Value;
use std::process::ExitCode;
use std::time::Duration;

use super::common::probe::{SignalGuard, stop_requested};
use super::common::stdin::{self, ReadError};
use super::watch::probe::ShellProbeRunner;
use crate::output;

const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Args)]
#[command(after_help = concat!(
    "Reads the host's JSON from stdin (maximum 1 MiB). ",
    "A Claude Stop delivery exits 2 with the mail on stderr. Errors exit 1.\n\n",
    "Examples:\n  formation hook --provider claude --event user-prompt\n",
    "  formation hook --provider codex --event stop\n",
    "  formation hook --provider antigravity --event user-prompt"
))]
pub(crate) struct Hook {
    /// Host that runs the hook.
    #[arg(long, value_enum)]
    provider: Provider,
    /// Event that ran the hook.
    #[arg(long, value_enum)]
    event: HookEvent,
    /// Seconds a Stop hook may wait for mail (nonnegative).
    #[arg(long, default_value_t = 0, value_name = "SECONDS")]
    hold: u64,
}

#[derive(Clone, Copy, ValueEnum)]
enum Provider {
    Claude,
    Codex,
    Antigravity,
}

#[derive(Clone, Copy, ValueEnum)]
enum HookEvent {
    UserPrompt,
    Stop,
}

/// The process that started this hook, so that a wait does not outlive its chat.
struct HostProcess {
    #[cfg(unix)]
    id: u32,
}

impl HostProcess {
    fn current() -> Self {
        Self {
            #[cfg(unix)]
            id: std::os::unix::process::parent_id(),
        }
    }

    /// Whether that process has ended, which gives this one another parent.
    #[cfg(unix)]
    fn gone(&self) -> bool {
        std::os::unix::process::parent_id() != self.id
    }

    #[cfg(not(unix))]
    fn gone(&self) -> bool {
        false
    }
}

pub(crate) fn run(env: &Env, args: Hook, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let event = match args.event {
        HookEvent::UserPrompt if args.hold > 0 => {
            return output::hook_error("hook_usage", "--hold is only for --event stop");
        }
        HookEvent::UserPrompt => Event::UserPrompt,
        HookEvent::Stop => Event::Stop(Duration::from_secs(args.hold)),
    };
    let bytes = match stdin::read_bounded(MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(ReadError::Io(error)) => {
            return output::hook_error("hook_stdin", format!("cannot read hook stdin: {error}"));
        }
        Err(ReadError::TooLarge) => {
            return output::hook_error("hook_input_too_large", "hook stdin exceeds 1 MiB");
        }
    };

    let input = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(input)) => input,
        Ok(_) => return output::hook_error("hook_input", "hook stdin must be a JSON object"),
        Err(error) => {
            return output::hook_error("hook_input", format!("invalid hook JSON: {error}"));
        }
    };
    let session = match host_session(args.provider, &input) {
        Ok(session) => session,
        Err(code) => return code,
    };
    let provider = match args.provider {
        Provider::Claude => hook::Provider::Claude,
        Provider::Codex => hook::Provider::Codex,
        Provider::Antigravity => hook::Provider::Antigravity,
    };
    let _signals = (args.hold > 0).then(SignalGuard::install);
    let host = HostProcess::current();
    hook::exec(
        env,
        Command {
            provider,
            event,
            session,
            pid: std::process::id(),
            stopped: &|| stop_requested() || host.gone(),
            runner: &ShellProbeRunner,
            queue,
        },
        |result| match result {
            Ok(None) => match args.provider {
                Provider::Antigravity => output::hook_json(&output::hook_empty()),
                Provider::Claude | Provider::Codex => ExitCode::SUCCESS,
            },
            Ok(Some(text)) => match (args.event, args.provider) {
                (HookEvent::UserPrompt, Provider::Antigravity) => {
                    output::hook_json(&output::hook_antigravity_prompt(&text))
                }
                (HookEvent::UserPrompt, Provider::Claude | Provider::Codex) => {
                    output::hook_json(&output::hook_prompt(&text))
                }
                (HookEvent::Stop, Provider::Claude) => output::hook_rewake(&text),
                (HookEvent::Stop, Provider::Codex) => output::hook_json(&output::hook_stop(&text)),
                (HookEvent::Stop, Provider::Antigravity) => {
                    output::hook_json(&output::hook_antigravity_stop(&text))
                }
            },
            Err(error) => output::error(&error),
        },
    )
}

fn host_session(
    provider: Provider,
    input: &serde_json::Map<String, Value>,
) -> Result<Session, ExitCode> {
    match provider {
        Provider::Antigravity => match input.get("conversationId") {
            Some(Value::String(session)) => Ok(Session::Host(session.clone())),
            _ => Err(output::hook_error(
                "hook_input",
                "hook JSON requires a string conversationId",
            )),
        },
        Provider::Claude | Provider::Codex => {
            if input.contains_key("agent_id") {
                return Ok(Session::Agent);
            }
            if let Some(session) = input.get("session_id").and_then(Value::as_str) {
                return Ok(Session::Host(session.to_owned()));
            }
            Err(output::hook_error(
                "hook_input",
                "hook JSON requires a string session_id",
            ))
        }
    }
}
