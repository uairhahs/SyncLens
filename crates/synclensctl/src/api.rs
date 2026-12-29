//! Calling actions, and the `api` and `raw` commands.

use std::io::{self, Write};
use std::ops::RangeInclusive;

use serde_json::{Value, json};
use synclens_core::client::{Cause, Client};

use crate::catalogue::{ACTIONS, Action, Kind, find};
use crate::options::Options;
use crate::output::{self, either, integer, table, text};
use crate::target::Target;
use crate::{Command, Done, fail};

pub struct Ctx {
    client: Client,
    pub target: Target,
    options: Options,
    /// The arguments after the command.
    pub args: Vec<String>,
    pub json: bool,
}

impl Ctx {
    pub fn new(target: Target, options: Options, args: Vec<String>) -> Result<Self, String> {
        Ok(Self {
            client: Client::new(&target.url, &target.username, &target.password)?,
            json: options.has("json"),
            target,
            options,
            args,
        })
    }

    pub fn failure(&self) -> Option<Cause> {
        self.client.failure()
    }

    pub fn has(&self, option: &str) -> bool {
        self.options.has(option)
    }

    pub fn opt(&self, option: &str) -> String {
        self.options.get(option).to_owned()
    }

    /// Runs an action and returns the whole reply. Fails on an error the
    /// reply reports itself, too.
    pub fn reply(&mut self, action: &str, params: &[(&str, &str)]) -> Result<Value, String> {
        let reply = self.client.call(action, params)?;
        match reply_error(&reply) {
            Some(e) => Err(format!("Resilio refused {action}: {e}")),
            None => Ok(reply),
        }
    }

    /// Runs an action and returns its reply's "value", or the whole reply
    /// without "status" when it has none.
    pub fn call(&mut self, action: &str, params: &[(&str, &str)]) -> Result<Value, String> {
        Ok(value_of(self.reply(action, params)?))
    }

    /// For something a command can do without: a failure is only printed.
    pub fn try_call(&mut self, action: &str, params: &[(&str, &str)]) -> Option<Value> {
        self.call(action, params).inspect_err(|e| fail(e)).ok()
    }

    pub fn call_and_show(&mut self, action: &str, params: &[(&str, &str)]) -> Done {
        let value = self.call(action, params)?;
        self.show(value);
        Ok(())
    }

    /// Prints a value, redacted unless --show-secrets, with a note when hidden.
    pub fn show(&self, value: Value) {
        self.show_as(value, self.json);
    }

    fn show_as(&self, mut value: Value, json: bool) {
        let hidden = if self.has("show-secrets") {
            0
        } else {
            output::redact(&mut value)
        };
        output::value(&value, json);
        if hidden > 0 {
            let s = either(hidden == 1, "", "s");
            eprintln!("({hidden} secret{s} hidden; --show-secrets shows them)");
        }
    }

    /// Asks "PROMPT [y/N]" unless --yes; `refused` is the error for no.
    pub fn confirm(&self, prompt: &str, refused: &str) -> Done {
        if self.has("yes") {
            return Ok(());
        }
        eprint!("{prompt} [y/N] ");
        let _ = io::stderr().flush();
        match read_line().to_lowercase().as_str() {
            "y" | "yes" => Ok(()),
            _ => Err(refused.to_owned()),
        }
    }

    /// Checks the number of arguments.
    pub fn need(&self, counts: RangeInclusive<usize>, usage: &str) -> Done {
        if counts.contains(&self.args.len()) {
            Ok(())
        } else {
            Err(format!("usage: synclensctl {usage}"))
        }
    }
}

fn read_line() -> String {
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().to_owned()
}

/// A key or link; "-" reads it from standard input, so it stays out of the
/// shell history.
pub fn secret(value: &str) -> String {
    if value == "-" {
        read_line()
    } else {
        value.to_owned()
    }
}

/// Splits KEY=VALUE.
pub fn key_value(arg: &str) -> Result<(&str, &str), String> {
    arg.split_once('=')
        .filter(|(key, _)| !key.is_empty())
        .ok_or_else(|| format!("expected KEY=VALUE, got \"{arg}\""))
}

pub fn value_of(reply: Value) -> Value {
    match reply {
        Value::Object(mut map) => map.remove("value").unwrap_or_else(|| {
            map.remove("status");
            Value::Object(map)
        }),
        other => other,
    }
}

/// `{"error": N}` or `{"value": {"error": N}}`.
fn reply_error(reply: &Value) -> Option<String> {
    let describe = |o: &Value| {
        let code = integer(o, "error");
        let message = text(o, "message");
        match text(o, "error") {
            "" if code == 0 => None,
            "" if message.is_empty() => Some(format!("error {code}")),
            "" => Some(format!("{message} (error {code})")),
            error => Some(error.to_owned()),
        }
    };
    describe(reply).or_else(|| describe(&reply["value"]))
}

pub const COMMANDS: &[Command] = &[
    Command {
        name: "api",
        group: "API",
        usage: "[ACTION | GROUP]",
        summary: "every WebUI API action, its parameters and the command for it",
        run: api,
    },
    Command {
        name: "raw",
        group: "API",
        usage: "ACTION [KEY=VALUE...]",
        summary: "run any action, print its JSON (secrets hidden)",
        run: raw,
    },
];

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Read => "read",
        Kind::Write => "write",
        Kind::Dangerous => "DANGER",
        Kind::Internal => "internal",
    }
}

fn describe(action: &Action) {
    let kind = kind_name(action.kind);
    say!("{}  ({}, {kind})", action.name, action.group);
    say!("  {}", action.summary);
    if !action.command.is_empty() {
        say!("  command: synclensctl {}", action.command);
    } else if action.kind != Kind::Internal {
        let name = action.name;
        say!("  command: none; call it with `synclensctl raw {name} KEY=VALUE...`");
    }
    if !action.params.is_empty() {
        say!("  parameters:");
        let rows: Vec<_> = action
            .params
            .iter()
            .map(|p| {
                let need = either(p.required, "required", "optional");
                row![format!("    {}", p.name), need, p.help]
            })
            .collect();
        table(&rows);
    }
}

fn as_json(action: &Action) -> Value {
    let params: Vec<_> = action
        .params
        .iter()
        .map(|p| json!({"name": p.name, "required": p.required, "help": p.help}))
        .collect();
    json!({
        "action": action.name,
        "group": action.group,
        "kind": kind_name(action.kind).to_lowercase(),
        "command": action.command,
        "summary": action.summary,
        "params": params,
    })
}

/// `api [ACTION | GROUP]`: the catalogue, or one action in detail.
fn api(c: &mut Ctx) -> Done {
    if c.args.len() > 1 {
        return Err("api takes at most one action or group".into());
    }
    let want = c.args.first().map(String::as_str).unwrap_or_default();
    if let Some(action) = find(want) {
        describe(action);
        return Ok(());
    }
    let in_group = |action: &&Action| want.is_empty() || action.group == want;
    if !ACTIONS.iter().any(|action| in_group(&action)) {
        return Err(format!(
            "no action or group \"{want}\" (groups: folders files jobs device identity license webui)"
        ));
    }
    if c.json {
        // Bookkeeping included: each entry says its kind.
        output::json(&ACTIONS.iter().filter(in_group).map(as_json).collect());
        return Ok(());
    }
    let mut rows = vec![row!["ACTION", "GROUP", "KIND", "COMMAND", "PARAMETERS"]];
    for action in ACTIONS.iter().filter(in_group) {
        if want.is_empty() && action.kind == Kind::Internal && !c.has("all") {
            continue;
        }
        let params: Vec<_> = action
            .params
            .iter()
            .map(|p| {
                if p.required {
                    p.name.to_owned()
                } else {
                    format!("[{}]", p.name)
                }
            })
            .collect();
        rows.push(row![
            action.name,
            action.group,
            kind_name(action.kind),
            either(action.command.is_empty(), "raw", action.command),
            params.join(" "),
        ]);
    }
    table(&rows);
    if want.is_empty() && !c.has("all") {
        say!("\nThe WebUI's own bookkeeping actions are left out; --all lists them too.");
        say!("`synclensctl api ACTION` describes one.");
    }
    Ok(())
}

/// `raw ACTION [KEY=VALUE ...]`: any action, reply printed as JSON.
fn raw(c: &mut Ctx) -> Done {
    let args = c.args.clone();
    let [action, rest @ ..] = args.as_slice() else {
        return Err("raw needs an action, e.g. raw getsyncfolders (see `api`)".into());
    };
    let params = rest
        .iter()
        .map(|arg| key_value(arg))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(known) = find(action) {
        // setsettings and setadvancedsettings take any setting name.
        let any_key = matches!(known.name, "setsettings" | "setadvancedsettings");
        for (key, _) in &params {
            if !any_key && !known.params.iter().any(|p| p.name == *key) {
                fail(&format!(
                    "note: the WebUI never sends \"{key}\" to {action} (see `api {action}`)"
                ));
            }
        }
        for p in known.params.iter().filter(|p| p.required) {
            if !params.iter().any(|(key, _)| *key == p.name) {
                fail(&format!("note: {action} usually needs {}", p.name));
            }
        }
    } else {
        fail(&format!(
            "note: \"{action}\" is not an action the WebUI uses (see `api`)"
        ));
    }
    let reply = c.client.call(action, &params)?;
    c.show_as(reply, true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies() {
        assert_eq!(value_of(json!({"status": 200, "value": [1]})), json!([1]));
        assert_eq!(value_of(json!({"status": 200, "a": 1})), json!({"a": 1}));
        assert_eq!(reply_error(&json!({"error": 0, "value": {}})), None);
        assert_eq!(reply_error(&json!({"value": [1]})), None);
        assert_eq!(reply_error(&json!({"error": "no"})).unwrap(), "no");
        let nested = json!({"value": {"error": 5, "message": "bad path"}});
        assert_eq!(reply_error(&nested).unwrap(), "bad path (error 5)");
    }

    #[test]
    fn catalogue_names_real_commands() {
        for action in ACTIONS.iter().filter(|a| !a.command.is_empty()) {
            for command in action.command.split(", ") {
                let name = command.split(' ').next().unwrap();
                assert!(crate::commands().any(|c| c.name == name), "{command}");
            }
        }
        assert!(ACTIONS.len() > 100 && find("getsyncfolders").is_some());
    }
}
