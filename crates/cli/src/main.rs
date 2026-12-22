//! `tern`: control running synths from the command line. Output is short on purpose.

mod analyze;
mod describe;
mod render;
mod wav;

use std::{fs, path::Path, process::ExitCode};

use tern_control::{Client, InstanceFile, list_instances};
use tern_engine::{Patch, layout, patch::parse_value};
use tern_protocol::{Command, ServerMessage};

const USAGE: &str = "\
tern describe [<id>]          modules, parameters and ranges
tern render --notes <n> -o <file.wav>    render offline
    <n> is NOTE:START:LENGTH[:VELOCITY],... in seconds, such as C3:0:1,E3:0.5:1
    --patch <file.json>  --set <id>=<value>  --seed <n>  --rate <hz>  --block <samples>
tern analyze <file.wav>       pitch, loudness, brightness, envelope, width, clicks

running instances:
tern ls                       list them
tern get <id>...              read parameters
tern set <id>=<value>...      change parameters, in real units (dB, %, s, ...)
tern name [<new name>]        show or change the patch name

options: -i <instance>   needed when several are running
         --json          structured output (ls, describe, analyze)";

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

/// Options that take a value. All are optional.
#[derive(Default)]
struct Options {
    patch: Option<String>,
    notes: Option<String>,
    output: Option<String>,
    sets: Vec<String>,
    seed: Option<String>,
    rate: Option<String>,
    block: Option<String>,
}

fn number<T: std::str::FromStr>(
    name: &str,
    text: &Option<String>,
    default: T,
) -> Result<T, Failure> {
    let bad = || Failure::Usage(format!("{name} needs a whole number"));
    text.as_ref()
        .map_or(Ok(default), |t| t.parse().map_err(|_| bad()))
}

fn run(args: Vec<String>) -> Result<(), Failure> {
    let (mut json, mut wanted, mut rest) = (false, None, Vec::new());
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            let missing = || Failure::Usage(format!("{arg} needs a value"));
            args.next().ok_or_else(missing)
        };
        match arg.as_str() {
            "--json" => json = true,
            "-i" => wanted = Some(value()?),
            "--patch" => options.patch = Some(value()?),
            "--notes" => options.notes = Some(value()?),
            "-o" => options.output = Some(value()?),
            "--set" => options.sets.push(value()?),
            "--seed" => options.seed = Some(value()?),
            "--rate" => options.rate = Some(value()?),
            "--block" => options.block = Some(value()?),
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
        "describe" if operands.len() <= 1 => {
            let what = operands.first().map(String::as_str);
            println!("{}", describe::describe(what, json)?);
            Ok(())
        }
        "render" if operands.is_empty() => render_file(&options),
        "analyze" if operands.len() == 1 => analyze_file(&operands[0], json),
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
        "describe" | "render" | "analyze" => {
            Err(Failure::Usage(format!("wrong arguments for `{command}`")))
        }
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

fn render_file(options: &Options) -> Result<(), Failure> {
    let needed = |what: &str| Failure::Usage(format!("render needs {what}"));
    let notes = options.notes.as_ref().ok_or_else(|| needed("--notes"))?;
    let output = options.output.as_ref().ok_or_else(|| needed("-o"))?;
    let patch = match &options.patch {
        Some(path) => {
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let (patch, warnings) = Patch::parse(&text).map_err(|e| format!("{path}: {e}"))?;
            warnings.iter().for_each(|w| eprintln!("warning: {w}"));
            patch
        }
        None => Patch::from_values("Init", &layout().defaults()),
    };
    let (mut values, warnings) = patch.values();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    for change in &options.sets {
        let (id, value) = parse_change(change)?;
        let Some(index) = layout().index_of(&id) else {
            let ids = layout().params.iter().map(|p| p.id.as_str());
            let hint = tern_control::nearest(&id, ids)
                .map_or(String::new(), |best| format!("; did you mean \"{best}\"?"));
            return Err(Failure::Failed(format!("unknown param \"{id}\"{hint}")));
        };
        let range = layout().params[index].desc.range;
        if !(range.min()..=range.max()).contains(&value) {
            let (min, max) = (range.min(), range.max());
            return Err(Failure::Failed(format!(
                "{id} must be between {min} and {max}"
            )));
        }
        values[index] = range.clamp(value);
    }
    let rate: u32 = number("--rate", &options.rate, 48_000)?;
    if !(8_000..=384_000).contains(&rate) {
        return Err(Failure::Usage("--rate must be 8000 to 384000".into()));
    }
    let settings = render::Settings {
        values,
        notes: render::parse_notes(notes).map_err(Failure::Usage)?,
        seed: number("--seed", &options.seed, 0)?,
        rate,
        block: number("--block", &options.block, 512)?,
    };
    let audio = render::render(&settings);
    fs::write(output, wav::encode(&audio)).map_err(|e| format!("{output}: {e}"))?;
    let report = analyze::analyze(&audio);
    let level = |v: Option<f64>| v.map_or("silent".to_owned(), |v| format!("{v:.1}dB"));
    println!(
        "ok {output} {:.2}s peak={} rms={}",
        report.seconds,
        level(report.peak_db),
        level(report.rms_db)
    );
    Ok(())
}

fn analyze_file(path: &str, json: bool) -> Result<(), Failure> {
    let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let audio = wav::decode(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let report = analyze::analyze(&audio);
    if json {
        println!("{}", to_json(&report)?);
    } else {
        println!("{}", report.to_text());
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

/// Accepts `id=-6`, `id=-6dB`, `id=-6 dB`, and a choice's name such as `id=square`.
fn parse_change(text: &str) -> Result<(String, f32), Failure> {
    let bad = || Failure::Usage(format!("expected <id>=<number>, got `{text}`"));
    let (id, value) = text.split_once('=').ok_or_else(bad)?;
    let named = layout().index_of(id).and_then(|i| {
        let param = &layout().params[i];
        parse_value(param, &serde_json::Value::from(value.trim()))
    });
    if let Some(value) = named {
        return Ok((id.to_owned(), value));
    }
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
        let shape = parse_change("osc1.basic.shape=square");
        assert!(matches!(shape, Ok((_, value)) if value == 2.0));
        for text in ["g", "g=", "g=loud", "g=nan"] {
            assert!(parse_change(text).is_err(), "{text} was accepted");
        }
    }
}
