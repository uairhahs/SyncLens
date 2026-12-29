//! File-sharing jobs: files sent or received by link, outside sync folders.

use serde_json::Value;

use crate::api::Ctx;
use crate::output::{cell, either, flag, human_size, integer, list, number, table, text, when};
use crate::{Command, Done, fail};

pub const COMMANDS: &[Command] = &[Command {
    name: "jobs",
    group: "File sharing",
    usage: "[send PATH... | receive LINK DIR | link|files|prefs|remove ID | ttl ID S]",
    summary: "files sent or received by link, outside sync folders",
    run: jobs,
}];

fn list_jobs(c: &mut Ctx) -> Done {
    let value = c.call("getsyncjobs", &[])?;
    let jobs = list(&value, "jobs");
    if c.json {
        c.show(Value::from(jobs));
        return Ok(());
    }
    if jobs.is_empty() {
        say!("No file-sharing jobs.");
        return Ok(());
    }
    let mut rows = vec![row![
        "NAME",
        "DIRECTION",
        "FILES",
        "SIZE",
        "PROGRESS",
        "ADDED",
        "ID"
    ]];
    for job in jobs {
        rows.push(row![
            text(job, "name"),
            either(flag(job, "is_owner"), "send", "receive"),
            integer(job, "files"),
            human_size(number(job, "size")),
            format!("{}%", integer(job, "down_status")),
            when(integer(job, "date_added")),
            cell(job.get("id").unwrap_or(&job["jobid"])),
        ]);
    }
    table(&rows);
    Ok(())
}

/// `jobs send PATH...`: a send job holding these files, and its link.
fn send(c: &mut Ctx, paths: &[String]) -> Done {
    if paths.is_empty() {
        return Err("usage: synclensctl jobs send PATH...".into());
    }
    let value = c.call("addmasterjob", &[])?;
    let id = cell(value.get("id").unwrap_or(&value));
    let added = paths.iter().try_for_each(|path| {
        let path = local_path(c, path);
        c.call("addpathtojob", &[("id", &id), ("path", &path)])
            .map(drop)
    });
    if let Err(e) = added {
        // Printed first: removing the job may fail for the same reason.
        fail(&e);
        c.try_call("removejob", &[("id", &id)]);
        return Err(String::new());
    }
    let bulk = either(paths.len() > 1, "true", "false");
    c.call(
        "commitmasterjob",
        &[("id", &id), ("way", "1"), ("bulk", bulk)],
    )?;
    let link = c.call("createjoblink", &[("id", &id)])?;
    let link = match text(&link, "link") {
        "" => cell(&link),
        link => link.to_owned(),
    };
    say!("Job {id}: {link}");
    Ok(())
}

/// A path as Resilio needs it: absolute, unless it is on another host.
pub fn local_path(c: &Ctx, path: &str) -> String {
    if c.has("url") {
        return path.to_owned();
    }
    std::path::absolute(path).map_or_else(|_| path.to_owned(), |p| p.display().to_string())
}

fn jobs(c: &mut Ctx) -> Done {
    let args = c.args.clone();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => list_jobs(c),
        ["send", ..] => send(c, &args[1..]),
        ["receive", link, dir] => {
            c.call("addslavejob", &[("link", link), ("path", dir)])?;
            say!("Receiving into {dir}.");
            Ok(())
        }
        ["link", id] => {
            let link = c.call("createjoblink", &[("id", id)])?;
            say!("{}", cell(&link));
            Ok(())
        }
        ["files", id] => c.call_and_show("getsharedfiles", &[("id", id)]),
        ["ttl", id, seconds] => {
            c.call("setjobttl", &[("id", id), ("ttl", seconds)])?;
            say!("Job {id}'s link now lasts {seconds} seconds.");
            Ok(())
        }
        ["prefs", id] => c.call_and_show("jobpref", &[("id", id)]),
        ["remove", id] => {
            c.confirm(&format!("Remove job {id}?"), "not removed")?;
            c.call("removejob", &[("id", id)])?;
            say!("Removed job {id}.");
            Ok(())
        }
        [sub, ..] => Err(match *sub {
            "receive" => "usage: synclensctl jobs receive LINK DIR".to_owned(),
            "ttl" => "usage: synclensctl jobs ttl ID SECONDS".to_owned(),
            "link" | "files" | "prefs" | "remove" => format!("usage: synclensctl jobs {sub} ID"),
            _ => format!(
                "unknown jobs command \"{sub}\" (send, receive, link, files, ttl, prefs, remove)"
            ),
        }),
    }
}
