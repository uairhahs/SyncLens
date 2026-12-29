//! synclensctl: command-line access to a Resilio Sync instance through the
//! WebUI's API, using the instances and logins saved by SyncLens.

#[macro_use]
mod output;
mod api;
mod catalogue;
mod device;
mod folders;
mod jobs;
mod options;
mod target;

use std::process::ExitCode;

use crate::api::Ctx;

/// `Err` holds the message; an empty one was already printed.
pub type Done = Result<(), String>;

pub struct Command {
    pub name: &'static str,
    pub group: &'static str,
    /// Its arguments, e.g. "FOLDER [KEY=VALUE...]".
    pub usage: &'static str,
    pub summary: &'static str,
    pub run: fn(&mut Ctx) -> Done,
}

fn commands() -> impl Iterator<Item = &'static Command> {
    [
        folders::COMMANDS,
        jobs::COMMANDS,
        device::COMMANDS,
        api::COMMANDS,
    ]
    .into_iter()
    .flatten()
}

pub fn fail(message: &str) {
    eprintln!("synclensctl: {message}");
}

fn help_line(name: &str, usage: &str, summary: &str) -> String {
    let head = format!("{name} {usage}");
    let head = head.trim();
    if head.len() <= 32 {
        format!("  {head:<34}{summary}\n")
    } else {
        format!("  {head}\n  {:34}{summary}\n", "")
    }
}

fn help() -> String {
    let mut text = "Usage: synclensctl [options] command\n\
                    Query and manage a Resilio Sync instance through its WebUI API.\n\nInstances:\n"
        .to_owned();
    text += &help_line(
        "instances",
        "",
        "instances saved in SyncLens, and whether each has a login",
    );
    text += &help_line(
        "instances set-url",
        "INSTANCE URL",
        "move an instance to a new WebUI URL and check it",
    );
    let mut group = "";
    for command in commands() {
        if command.group != group {
            group = command.group;
            text += &format!("\n{group}:\n");
        }
        text += &help_line(command.name, command.usage, command.summary);
    }
    text += "
FOLDER is a name, path or id as `folders` shows it. Commands print a table;
--json prints the reply instead. Keys, links and passwords in replies are
hidden unless --show-secrets is given. `api` lists every action the WebUI
uses, so `raw` reaches anything the commands do not cover.

Credentials: SyncLens's saved login for the instance, or --user with
SYNCLENS_PASSWORD or --password-file (- reads standard input). --url with
--instance reaches the instance at another URL with its saved login, if the
host is the same.

";
    text + &options::help()
}

fn run() -> Done {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned());
    let (options, mut args) = options::parse(args)?;
    if options.has("help") {
        output::print(&help());
        return Ok(());
    }
    if options.has("version") {
        say!("synclensctl {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.is_empty() {
        eprint!("{}", help());
        return Err(String::new());
    }
    let name = args.remove(0);
    if name == "instances" {
        return target::instances(&args);
    }
    let command = commands()
        .find(|command| command.name == name)
        .ok_or_else(|| format!("unknown command \"{name}\" (see --help)"))?;
    let mut ctx = Ctx::new(target::resolve(&options)?, options, args)?;
    (command.run)(&mut ctx).map_err(|message| {
        if !message.is_empty() {
            fail(&message);
        }
        target::explain_failure(ctx.failure(), &ctx.target);
        String::new()
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                fail(&message);
            }
            ExitCode::FAILURE
        }
    }
}
