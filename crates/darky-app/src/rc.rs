//! Unified remote control protocol (kitty `@` equivalent) used by the
//! `darky rc` helper subcommand and the Android Intent bridge.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

fn default_kind() -> String {
    "tab".to_string()
}

fn default_extent() -> String {
    "screen".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum RcCommand {
    Ls,
    Launch {
        #[serde(default = "default_kind")]
        kind: String,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        profile: Option<String>,
        #[serde(default)]
        argv: Vec<String>,
    },
    SendText {
        #[serde(default, alias = "tabId")]
        tab_id: Option<usize>,
        #[serde(default, alias = "match")]
        match_spec: Option<String>,
        text: String,
    },
    GetText {
        #[serde(default, alias = "tabId")]
        tab_id: Option<usize>,
        #[serde(default, alias = "match")]
        match_spec: Option<String>,
        #[serde(default = "default_extent")]
        extent: String,
    },
    FocusWindow {
        #[serde(default, alias = "tabId")]
        tab_id: Option<usize>,
        #[serde(default, alias = "match")]
        match_spec: Option<String>,
    },
    CloseWindow {
        #[serde(default, alias = "tabId")]
        tab_id: Option<usize>,
        #[serde(default, alias = "match")]
        match_spec: Option<String>,
    },
    SetTabTitle {
        #[serde(default, alias = "tabId")]
        tab_id: Option<usize>,
        #[serde(default, alias = "match")]
        match_spec: Option<String>,
        title: String,
    },
    SetFontSize {
        #[serde(default)]
        size: f32,
        #[serde(default)]
        relative: Option<f32>,
    },
    SetColors {
        #[serde(default)]
        pairs: Vec<(String, String)>,
    },
    Notify {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        urgency: Option<u8>,
    },
    Toast {
        #[serde(default)]
        message: String,
    },
    Vibrate {
        #[serde(default)]
        ms: Option<u64>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RcReply {
    pub ok: bool,
    pub data: serde_json::Value,
    pub error: Option<String>,
}

impl RcReply {
    pub fn ok(data: serde_json::Value) -> Self {
        Self {
            ok: true,
            data,
            error: None,
        }
    }
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: serde_json::Value::Null,
            error: Some(message.into()),
        }
    }
}

pub struct RcEnvelope {
    pub cmd: RcCommand,
    pub reply_tx: Sender<RcReply>,
}

fn queue() -> &'static Mutex<VecDeque<RcEnvelope>> {
    static QUEUE: OnceLock<Mutex<VecDeque<RcEnvelope>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// Queue a command for the app event loop. Blocks until the app replies or
/// the timeout expires (helper worker threads call this).
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn submit_command(cmd: RcCommand, timeout: Duration) -> RcReply {
    let (reply_tx, reply_rx) = mpsc::channel();
    match queue().lock() {
        Ok(mut queue) => queue.push_back(RcEnvelope { cmd, reply_tx }),
        Err(_) => return RcReply::error("remote control queue unavailable"),
    }
    crate::wake_event_loop();
    match reply_rx.recv_timeout(timeout) {
        Ok(reply) => reply,
        Err(_) => RcReply::error("timed out waiting for Darky"),
    }
}

/// Queue a command without waiting for a reply (used by the Android Intent
/// bridge and other fire-and-forget callers).
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn submit_command_async(cmd: RcCommand) {
    let (reply_tx, _reply_rx) = mpsc::channel();
    let queued = match queue().lock() {
        Ok(mut queue) => {
            queue.push_back(RcEnvelope { cmd, reply_tx });
            true
        }
        Err(_) => false,
    };
    if queued {
        crate::wake_event_loop();
    }
}

/// Whether commands are waiting for the event loop to drain them.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn has_pending_requests() -> bool {
    queue()
        .lock()
        .map(|queue| !queue.is_empty())
        .unwrap_or(false)
}

/// Drain commands queued by helper workers; called from `proxy_wake_up`.
pub fn take_requests() -> Vec<RcEnvelope> {
    queue()
        .lock()
        .map(|mut queue| queue.drain(..).collect())
        .unwrap_or_default()
}

#[allow(dead_code)]
pub fn submit_raw_for_test(cmd: RcCommand) -> RcReply {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(cmd);
    let cmd = rx.recv().unwrap();
    RcReply::ok(serde_json::to_value(cmd).unwrap())
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn command_json(cmd: &RcCommand) -> Result<String, String> {
    serde_json::to_string(cmd).map_err(|err| err.to_string())
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn parse_command_json(raw: &str) -> Result<RcCommand, String> {
    serde_json::from_str(raw).map_err(|err| err.to_string())
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn take_option(args: &[String]) -> (Vec<String>, Vec<String>) {
    let mut options = Vec::new();
    let mut positional = Vec::new();
    let mut iter = args.iter().peekable();
    let mut end_of_options = false;
    while let Some(arg) = iter.next() {
        if end_of_options {
            positional.push(arg.clone());
            continue;
        }
        if arg == "--" {
            end_of_options = true;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--") {
            let key = rest.split_once('=').map(|(k, _)| k).unwrap_or(rest);
            let is_known_value_opt = matches!(
                key,
                "type"
                    | "kind"
                    | "title"
                    | "body"
                    | "cwd"
                    | "profile"
                    | "match"
                    | "tab"
                    | "urgency"
                    | "extent"
                    | "latch"
            );
            if is_known_value_opt {
                if rest.contains('=') {
                    options.push(arg.clone());
                } else {
                    let value = iter.next().cloned().unwrap_or_default();
                    options.push(format!("--{rest}={value}"));
                }
                continue;
            }
            if matches!(rest, "block" | "wait" | "hold" | "yolo") {
                options.push(arg.clone());
                continue;
            }
        }
        // The first positional argument (or unknown `--flag`) starts the
        // command payload. Everything from here on belongs to it verbatim.
        positional.push(arg.clone());
        end_of_options = true;
    }
    (options, positional)
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn opt_value(options: &[String], key: &str) -> Option<String> {
    let prefix = format!("--{key}=");
    options
        .iter()
        .find_map(|opt| opt.strip_prefix(&prefix).map(str::to_string))
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn opt_tab(
    options: &[String],
    match_spec: &mut Option<String>,
) -> Result<Option<usize>, String> {
    if let Some(value) = opt_value(options, "match") {
        *match_spec = Some(value);
    }
    let Some(value) = opt_value(options, "tab") else {
        return Ok(None);
    };
    value
        .trim()
        .parse::<usize>()
        .map(Some)
        .map_err(|_| format!("invalid tab id: {value}"))
}

/// Parse `darky rc ...` arguments (words after `rc`) into an `RcCommand`.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn command_from_args(args: &[String]) -> Result<RcCommand, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err("missing rc subcommand".to_string());
    };
    let rest = &args[1..];
    let (options, positional) = take_option(rest);
    let mut match_spec = None;
    match sub {
        "ls" => Ok(RcCommand::Ls),
        "launch" => {
            let kind = opt_value(&options, "type")
                .or_else(|| opt_value(&options, "kind"))
                .unwrap_or_else(|| "tab".to_string());
            let kind = match kind.as_str() {
                "tab" | "split-right" | "split-down" => kind,
                other => return Err(format!("unsupported launch type: {other}")),
            };
            Ok(RcCommand::Launch {
                kind,
                cwd: opt_value(&options, "cwd"),
                title: opt_value(&options, "title"),
                profile: opt_value(&options, "profile"),
                argv: positional,
            })
        }
        "send-text" => {
            let tab_id = opt_tab(&options, &mut match_spec)?;
            let text = positional.join(" ");
            if text.is_empty() {
                return Err("send-text needs text".to_string());
            }
            Ok(RcCommand::SendText {
                tab_id,
                match_spec,
                text,
            })
        }
        "get-text" => {
            let tab_id = opt_tab(&options, &mut match_spec)?;
            Ok(RcCommand::GetText {
                tab_id,
                match_spec,
                extent: opt_value(&options, "extent").unwrap_or_else(|| "screen".to_string()),
            })
        }
        "focus-window" => {
            let tab_id = opt_tab(&options, &mut match_spec)?;
            Ok(RcCommand::FocusWindow {
                tab_id,
                match_spec,
            })
        }
        "close-window" => {
            let tab_id = opt_tab(&options, &mut match_spec)?;
            Ok(RcCommand::CloseWindow {
                tab_id,
                match_spec,
            })
        }
        "set-tab-title" => {
            let tab_id = opt_tab(&options, &mut match_spec)?;
            let title = positional.join(" ");
            if title.is_empty() {
                return Err("set-tab-title needs a title".to_string());
            }
            Ok(RcCommand::SetTabTitle {
                tab_id,
                match_spec,
                title,
            })
        }
        "set-font-size" => {
            let raw = positional
                .first()
                .ok_or_else(|| "set-font-size needs a size".to_string())?;
            if let Some(delta) = raw.strip_prefix('+').or_else(|| raw.strip_prefix('-')) {
                let sign = if raw.starts_with('-') { -1.0 } else { 1.0 };
                let value: f32 = delta
                    .parse()
                    .map_err(|_| format!("invalid font size delta: {raw}"))?;
                Ok(RcCommand::SetFontSize {
                    size: 0.0,
                    relative: Some(sign * value),
                })
            } else {
                let size: f32 = raw
                    .parse()
                    .map_err(|_| format!("invalid font size: {raw}"))?;
                Ok(RcCommand::SetFontSize {
                    size,
                    relative: None,
                })
            }
        }
        "set-colors" => {
            let mut pairs = Vec::new();
            for item in positional {
                let Some((key, value)) = item.split_once('=') else {
                    return Err(format!("set-colors expects key=value, got: {item}"));
                };
                pairs.push((key.to_string(), value.to_string()));
            }
            Ok(RcCommand::SetColors { pairs })
        }
        "notify" => Ok(RcCommand::Notify {
            title: opt_value(&options, "title"),
            body: opt_value(&options, "body").or_else(|| {
                if positional.is_empty() {
                    None
                } else {
                    Some(positional.join(" "))
                }
            }),
            urgency: opt_value(&options, "urgency").and_then(|v| v.parse().ok()),
        }),
        "toast" => Ok(RcCommand::Toast {
            message: positional.join(" "),
        }),
        "vibrate" => Ok(RcCommand::Vibrate {
            ms: positional.first().and_then(|v| v.parse().ok()),
        }),
        other => Err(format!("unsupported rc subcommand: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    static QUEUE_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn json_command_roundtrip_for_core_commands() {
        for raw in [
            r#"{"cmd":"ls"}"#,
            r#"{"cmd":"launch","kind":"split-right","cwd":"/tmp","title":"Build","profile":"work","argv":["bash","-lc","echo hi"]}"#,
            r#"{"cmd":"send-text","tab_id":3,"text":"echo hello\n"}"#,
            r#"{"cmd":"get-text","tab_id":2,"extent":"all"}"#,
            r#"{"cmd":"focus-window","tab_id":1}"#,
            r#"{"cmd":"close-window","match":"title:build"}"#,
            r#"{"cmd":"set-tab-title","tab_id":1,"title":"New title"}"#,
            r#"{"cmd":"set-font-size","size":16.0}"#,
            r#"{"cmd":"set-colors","pairs":[["theme","blue"]]}"#,
            r#"{"cmd":"notify","title":"Hi","body":"There","urgency":2}"#,
            r#"{"cmd":"toast","message":"done"}"#,
            r#"{"cmd":"vibrate","ms":50}"#,
        ] {
            let parsed = parse_command_json(raw).unwrap();
            let encoded = command_json(&parsed).unwrap();
            let again = parse_command_json(&encoded).unwrap();
            assert_eq!(parsed, again, "raw: {raw} encoded: {encoded}");
        }
        // Unknown/short aliases.
        let command = parse_command_json(r#"{"cmd":"send-text","tabId":7,"text":"x"}"#).unwrap();
        assert_eq!(
            command,
            RcCommand::SendText {
                tab_id: Some(7),
                match_spec: None,
                text: "x".into()
            }
        );
    }

    #[test]
    fn cli_arguments_parse_into_commands() {
        assert_eq!(command_from_args(&words("ls")).unwrap(), RcCommand::Ls);
        let launch = command_from_args(&words(
            "launch --type=split-down --cwd=/srv --title Dev --profile work bash -lc 'echo hi'",
        ))
        .unwrap();
        assert_eq!(
            launch,
            RcCommand::Launch {
                kind: "split-down".into(),
                cwd: Some("/srv".into()),
                title: Some("Dev".into()),
                profile: Some("work".into()),
                argv: vec!["bash".into(), "-lc".into(), "'echo".into(), "hi'".into()],
            }
        );
        let send = command_from_args(&words("send-text --match=title:build echo hi")).unwrap();
        assert_eq!(
            send,
            RcCommand::SendText {
                tab_id: None,
                match_spec: Some("title:build".into()),
                text: "echo hi".into(),
            }
        );
        let get = command_from_args(&words("get-text --tab=4 --extent=last_cmd_output")).unwrap();
        assert_eq!(
            get,
            RcCommand::GetText {
                tab_id: Some(4),
                match_spec: None,
                extent: "last_cmd_output".into(),
            }
        );
        assert_eq!(
            command_from_args(&words("set-font-size +2")).unwrap(),
            RcCommand::SetFontSize {
                size: 0.0,
                relative: Some(2.0)
            }
        );
        assert_eq!(
            command_from_args(&words("set-font-size 15")).unwrap(),
            RcCommand::SetFontSize {
                size: 15.0,
                relative: None
            }
        );
        assert!(command_from_args(&words("nope")).is_err());
        assert!(command_from_args(&[]).is_err());
    }

    #[test]
    fn cli_arguments_preserve_subcommand_flags_and_spaced_type() {
        let launch = command_from_args(&words(
            "launch --type split-right git log --oneline",
        ))
        .unwrap();
        assert_eq!(
            launch,
            RcCommand::Launch {
                kind: "split-right".into(),
                cwd: None,
                title: None,
                profile: None,
                argv: vec!["git".into(), "log".into(), "--oneline".into()],
            }
        );
        let send = command_from_args(&words("send-text -- cargo test --workspace")).unwrap();
        assert_eq!(
            send,
            RcCommand::SendText {
                tab_id: None,
                match_spec: None,
                text: "cargo test --workspace".into(),
            }
        );
    }

    #[test]
    fn cli_options_stop_at_payload_and_reject_invalid_tab() {
        let launch = command_from_args(&words(
            "launch --type=tab -- bash --title injected --tab=7",
        ))
        .unwrap();
        assert_eq!(
            launch,
            RcCommand::Launch {
                kind: "tab".into(),
                cwd: None,
                title: None,
                profile: None,
                argv: vec![
                    "bash".into(),
                    "--title".into(),
                    "injected".into(),
                    "--tab=7".into(),
                ],
            }
        );
        let launch = command_from_args(&words("launch git --cwd /tmp")).unwrap();
        assert_eq!(
            launch,
            RcCommand::Launch {
                kind: "tab".into(),
                cwd: None,
                title: None,
                profile: None,
                argv: vec!["git".into(), "--cwd".into(), "/tmp".into()],
            }
        );
        let send = command_from_args(&words(
            "send-text --tab=3 echo --match=title:x --cwd /nowhere",
        ))
        .unwrap();
        assert_eq!(
            send,
            RcCommand::SendText {
                tab_id: Some(3),
                match_spec: None,
                text: "echo --match=title:x --cwd /nowhere".into(),
            }
        );
        for command in [
            "send-text --tab=abc hi",
            "get-text --tab=abc",
            "focus-window --tab=abc",
            "close-window --tab=abc",
            "set-tab-title --tab=abc title",
            "send-text --tab= hi",
        ] {
            assert!(
                command_from_args(&words(command)).is_err(),
                "{command} should fail"
            );
        }
    }

    #[test]
    fn replies_serialize_ok_and_error() {
        let ok = RcReply::ok(serde_json::json!({"tabs": []}));
        let raw = serde_json::to_string(&ok).unwrap();
        let back: RcReply = serde_json::from_str(&raw).unwrap();
        assert!(back.ok);
        assert_eq!(back.data["tabs"], serde_json::json!([]));
        let err = RcReply::error("bad match");
        assert!(!err.ok);
        assert_eq!(err.error.as_deref(), Some("bad match"));
    }

    #[test]
    fn submit_command_times_out_without_app() {
        let _guard = QUEUE_TEST_LOCK.lock().unwrap();
        let reply = submit_command(RcCommand::Ls, Duration::from_millis(5));
        assert!(!reply.ok);
        let _ = take_requests();
    }

    #[test]
    fn async_submission_drains_into_requests() {
        let _guard = QUEUE_TEST_LOCK.lock().unwrap();
        let _ = take_requests();
        submit_command_async(RcCommand::Toast {
            message: "hello".into(),
        });
        let requests = take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].cmd,
            RcCommand::Toast {
                message: "hello".into()
            }
        );
        assert!(take_requests().is_empty());
    }
}
