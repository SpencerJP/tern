//! `tern`: control running synths from the command line. Output is short on purpose.

use std::{path::Path, process::ExitCode};

use tern_control::{Client, InstanceFile, list_instances};
use tern_protocol::{Command, ServerMessage};

const USAGE: &str = "\
tern ls                       list running instances
tern describe                 list parameters and ranges
tern get <id>...              read parameters
tern set <id>=<value>...      change parameters, in real units (dB, Hz, ...)
tern name [<new name>]        show or change the patch name

options: -i <instance>   needed when several are running
         --json          structured output (ls, describe)";

enum Failure {
    Usage(String),
    Failed(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Failed(message)) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
        Err(Failure::Usage(message)) => {
            eprintln!("error: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<String>) -> Result<(), Failure> {
    let (mut json, mut wanted, mut rest) = (false, None, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "-i" => {
                let missing = || Failure::Usage("-i needs an instance".into());
                wanted = Some(args.next().ok_or_else(missing)?);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => rest.push(arg),
        }
    }
    let Some((command, operands)) = rest.split_first() else {
        return Err(Failure::Usage("no command given".into()));
    };
    match command.as_str() {
        "ls" => list(json),
        "describe" => describe(connect(wanted)?, json),
        "name" => name(connect(wanted)?, operands),
        "get" if !operands.is_empty() => get(connect(wanted)?, operands),
        "set" if !operands.is_empty() => {
            // Parse everything first, so a typo does not leave the change half done.
            let changes: Result<Vec<_>, _> = operands.iter().map(|o| parse_change(o)).collect();
            set(changes?, wanted)
        }
        "get" | "set" => Err(Failure::Usage(format!(
            "`{command}` needs at least one parameter"
        ))),
        other => Err(Failure::Usage(format!("unknown command `{other}`"))),
    }
}

fn to_json(value: &impl serde::Serialize) -> Result<String, Failure> {
    serde_json::to_string(value).map_err(|e| Failure::Failed(e.to_string()))
}

fn list(json: bool) -> Result<(), Failure> {
    let found = list_instances();
    if json {
        let infos: Vec<_> = found.iter().map(|f| &f.info).collect();
        println!("{}", to_json(&infos)?);
        return Ok(());
    }
    if found.is_empty() {
        println!("no running instances");
    }
    for InstanceFile { info, .. } in &found {
        println!(
            "{}  {} {}  {}@{}",
            info.id, info.product, info.version, info.branch, info.commit
        );
    }
    Ok(())
}

fn describe(mut client: Client, json: bool) -> Result<(), Failure> {
    let reply = client.request(Command::Describe)?;
    if json {
        println!("{}", to_json(&reply)?);
        return Ok(());
    }
    let ServerMessage::Described { params, patch, .. } = reply else {
        return Err(Failure::Failed("unexpected reply".into()));
    };
    println!("patch: {patch}");
    for p in params {
        println!(
            "{} = {:.4} {}  [{} .. {}]",
            p.id, p.value, p.unit, p.min, p.max
        );
    }
    Ok(())
}

fn name(mut client: Client, words: &[String]) -> Result<(), Failure> {
    if !words.is_empty() {
        let name = words.join(" ");
        client.request(Command::Rename { name })?;
    }
    if let ServerMessage::Described { patch, .. } = client.request(Command::Describe)? {
        println!("{patch}");
    }
    Ok(())
}

fn get(mut client: Client, ids: &[String]) -> Result<(), Failure> {
    for id in ids {
        let reply = client.request(Command::Get { id: id.clone() })?;
        if let ServerMessage::Value { id, value, .. } = reply {
            println!("{id}={value:.4}");
        }
    }
    Ok(())
}

fn set(changes: Vec<(String, f32)>, wanted: Option<String>) -> Result<(), Failure> {
    let mut client = connect(wanted)?;
    for (id, value) in changes {
        let command = Command::Set {
            id: id.clone(),
            value,
        };
        if let ServerMessage::Ok {
            note: Some(note), ..
        } = client.request(command)?
        {
            eprintln!("note: {note}");
        }
        println!("ok {id}={value}");
    }
    Ok(())
}

/// Accepts `id=-6`, `id=-6dB` and `id=-6 dB`.
fn parse_change(text: &str) -> Result<(String, f32), Failure> {
    let bad = || Failure::Usage(format!("expected <id>=<number>, got `{text}`"));
    let (id, value) = text.split_once('=').ok_or_else(bad)?;
    let is_unit = |c: char| c.is_alphabetic() || c == '%' || c == ' ';
    let value: f32 = value
        .trim()
        .trim_end_matches(is_unit)
        .parse()
        .map_err(|_| bad())?;
    if value.is_finite() {
        Ok((id.to_owned(), value))
    } else {
        Err(bad())
    }
}

/// True when the current directory is inside the checkout this instance was built from.
fn is_from_here(instance: &InstanceFile) -> bool {
    let normalise = |p: &str| p.replace('/', "\\").to_lowercase();
    let root = normalise(&instance.info.worktree);
    let Ok(here) = std::env::current_dir() else {
        return false;
    };
    !root.is_empty() && Path::new(&normalise(&here.to_string_lossy())).starts_with(root)
}

fn connect(wanted: Option<String>) -> Result<Client, Failure> {
    let mut found = list_instances();
    if let Some(wanted) = &wanted {
        found.retain(|f| f.info.id == *wanted);
    } else if found.len() > 1 && found.iter().filter(|f| is_from_here(f)).count() == 1 {
        found.retain(is_from_here);
    }
    match (found.as_slice(), wanted) {
        ([one], _) => Ok(Client::connect(one)?),
        ([], Some(id)) => Err(Failure::Failed(format!(
            "no running instance `{id}`; run `tern ls`"
        ))),
        ([], None) => Err(Failure::Failed(
            "no running instance; load Tern in Live first".into(),
        )),
        (many, _) => {
            let ids: Vec<_> = many.iter().map(|f| f.info.id.as_str()).collect();
            Err(Failure::Failed(format!(
                "several instances, choose one with -i: {}",
                ids.join(", ")
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_may_carry_a_unit() {
        for text in ["g=-6", "g=-6dB", "g=-6 dB"] {
            let Ok((id, value)) = parse_change(text) else {
                panic!("{text} was refused");
            };
            assert_eq!((id.as_str(), value), ("g", -6.0));
        }
        for text in ["g", "g=", "g=loud", "g=nan"] {
            assert!(parse_change(text).is_err(), "{text} was accepted");
        }
    }
}
