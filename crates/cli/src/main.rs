//! `tern`: control running synths from the command line. Output is short on purpose.

mod analyze;
mod compare;
mod describe;
mod import;
mod modulate;
mod render;
mod serve;
mod wav;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use tern_control::{Client, InstanceFile, choose, list_instances, worktree_root};
use tern_engine::{
    FxOrder, Patch, UserTable, layout,
    modules::osc::TYPES,
    patch::{parse_value, table_slot},
};
use tern_protocol::{Command, ServerMessage, TableEdit};

const USAGE: &str = "\
tern describe [<id>]          modules, parameters and ranges
tern render --notes <n> -o <file.wav>    render offline
    <n> is NOTE:START:LENGTH[:VELOCITY],... in seconds, such as C3:0:1,E3:0.5:1
    --patch <file.json>  --set <id>=<value>  --seed <n>  --rate <hz>  --block <samples>
    --wavetable osc1=<file.wav>   (then --set osc1.type=imported)
    --mod <source>:<id>:<percent>   --lfo lfo1=<points>   --fx-order <name>,<name>...
tern analyze <file.wav>       pitch, loudness, brightness, envelope, width, clicks
tern compare <a.wav> <b.wav>  score out of 100, and how the first differs
tern import <preset.fxp|folder>...   Serum 1 presets to patches (needs Serum)
    -o <file|folder>  (else ~/.tern/presets)  --serum <dll>  --tables <folder>

play without a DAW:
tern serve                    audio, MIDI and control, until Ctrl+C
    --mute  --port <n>  --session <folder>
    --lan   let other devices on your network connect

running instances:
tern ls                       list them
tern get <id>...              read parameters
tern set <id>=<value>...      change parameters, in real units (dB, %, s, ...)
tern name [<new name>]        show or change the patch name
tern preset ls [<tag>]        built-in presets and those in ~/.tern/presets
tern preset load|save|rm <name>    (save takes --tag <word>, repeatable)
tern undo | redo              reverse edits made through the UI or this command
tern wavetable <osc> <file.wav|none>    import a wavetable, such as osc1 my.wav
tern wavetable <osc> show <frame>   frames count from 1; a built-in table is copied first
tern wavetable <osc> draw <frame> <v,v,...>   one cycle, values -1 to 1
tern wavetable <osc> harmonics <frame> <level,level,...>
tern wavetable <osc> copy|remove <frame>      | morph <count>
tern mod ls                   the modulation routes
tern mod add <source> <id> <percent>    [--bipolar] [--via <source>]
tern mod rm <number>|all
tern lfo <lfo1..> <points|none>    draw a shape: x,y[,curve];... with x and y 0 to 1
tern fx                         the effects, in the order they run
tern fx order <name>...         move these to the front, such as reverb delay

options: -i <instance>   needed when several are running
         --json          structured output (ls, describe, analyze, compare)";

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
    tables: Vec<String>,
    mods: Vec<String>,
    lfos: Vec<String>,
    fx_order: Option<String>,
    via: Option<String>,
    bipolar: bool,
    seed: Option<String>,
    rate: Option<String>,
    block: Option<String>,
    mute: bool,
    lan: bool,
    port: Option<String>,
    session: Option<String>,
    until_stdin_closes: bool,
    tags: Vec<String>,
    serum: Option<String>,
    serum_tables: Option<String>,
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
            "--mute" => options.mute = true,
            "--lan" => options.lan = true,
            "--port" => options.port = Some(value()?),
            "--session" => options.session = Some(value()?),
            "--until-stdin-closes" => options.until_stdin_closes = true,
            "--serum" => options.serum = Some(value()?),
            "--tables" => options.serum_tables = Some(value()?),
            "-i" => wanted = Some(value()?),
            "--patch" => options.patch = Some(value()?),
            "--notes" => options.notes = Some(value()?),
            "-o" => options.output = Some(value()?),
            "--set" => options.sets.push(value()?),
            "--wavetable" => options.tables.push(value()?),
            "--mod" => options.mods.push(value()?),
            "--lfo" => options.lfos.push(value()?),
            "--fx-order" => options.fx_order = Some(value()?),
            "--via" => options.via = Some(value()?),
            "--tag" => options.tags.push(value()?),
            "--bipolar" => options.bipolar = true,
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
        "import" if !operands.is_empty() => {
            let import = import::Import {
                output: options.output,
                serum: options.serum,
                tables: options.serum_tables,
            };
            Ok(import::run(operands, import, json)?)
        }
        "analyze" if operands.len() == 1 => analyze_file(&operands[0], json),
        "compare" if operands.len() == 2 => compare_files(&operands[0], &operands[1], json),
        "serve" if operands.is_empty() => serve::serve(
            serve::Settings {
                port: number("--port", &options.port, 0)?,
                session: options.session.map(PathBuf::from),
                mute: options.mute,
                lan: options.lan,
                until_stdin_closes: options.until_stdin_closes,
            },
            here(),
        ),
        "name" => name(connect(wanted)?, operands),
        "undo" | "redo" if operands.is_empty() => step(connect(wanted)?, command == "redo"),
        "preset" if !operands.is_empty() => preset(connect(wanted)?, operands, options.tags),
        "fx" => modulate::effects(operands, wanted),
        "wavetable" if operands.len() == 2 => wavetable(&operands[0], &operands[1], wanted),
        "wavetable" if operands.len() > 2 => frames(connect(wanted)?, operands, json),
        "mod" if !operands.is_empty() => {
            modulate::matrix(operands, options.bipolar, options.via, wanted)
        }
        "lfo" if operands.len() == 2 => modulate::lfo(&operands[0], &operands[1], wanted),
        "get" if !operands.is_empty() => get(connect(wanted)?, operands),
        "set" if !operands.is_empty() => {
            // Parse everything first, so a typo does not leave the change half done.
            let changes: Result<Vec<_>, _> = operands.iter().map(|o| parse_change(o)).collect();
            set(changes?, wanted)
        }
        "get" | "set" => Err(Failure::Usage(format!(
            "`{command}` needs at least one parameter"
        ))),
        "describe" | "render" | "analyze" | "compare" | "serve" | "wavetable" | "mod" | "lfo" => {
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
    let (found, warnings) = patch.tables();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    let mut tables: BTreeMap<usize, UserTable> = found.into_iter().collect();
    let (sample, warnings) = patch.sample();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    for entry in &options.tables {
        let bad = || Failure::Usage(format!("expected osc1=file.wav, got `{entry}`"));
        let (osc, file) = entry.split_once('=').ok_or_else(bad)?;
        tables.insert(table_slot(osc).ok_or_else(bad)?, read_table(file)?);
    }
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
    let (mut routes, warnings) = patch.routes();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    for entry in &options.mods {
        routes.push(modulate::parse_route(entry).map_err(Failure::Usage)?);
    }
    let (mut lfos, warnings) = patch.lfos();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    for entry in &options.lfos {
        let bad = || Failure::Usage(format!("expected lfo1=<points>, got `{entry}`"));
        let (name, points) = entry.split_once('=').ok_or_else(bad)?;
        let points = modulate::parse_points(points).map_err(Failure::Usage)?;
        lfos.insert(name.to_owned(), points);
    }
    let (mut fx_order, warnings) = patch.fx_order();
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    if let Some(list) = &options.fx_order {
        fx_order = list.split(',').map(|n| n.trim().to_owned()).collect();
        let (_, warnings) = FxOrder::from_names(&fx_order);
        if !warnings.is_empty() {
            return Err(Failure::Usage(warnings.join("; ")));
        }
    }
    let settings = render::Settings {
        sample,
        values,
        tables,
        routes,
        lfos,
        fx_order,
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

fn read_wav(path: &str) -> Result<wav::Audio, Failure> {
    let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(wav::decode(&bytes).map_err(|e| format!("{path}: {e}"))?)
}

fn analyze_file(path: &str, json: bool) -> Result<(), Failure> {
    let report = analyze::analyze(&read_wav(path)?);
    if json {
        println!("{}", to_json(&report)?);
    } else {
        println!("{}", report.to_text());
    }
    Ok(())
}

fn compare_files(first: &str, second: &str, json: bool) -> Result<(), Failure> {
    let found = compare::compare(&read_wav(first)?, &read_wav(second)?);
    if json {
        println!("{}", to_json(&found)?);
    } else {
        println!("{}", found.to_text());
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

fn step(mut client: Client, redo: bool) -> Result<(), Failure> {
    let command = if redo { Command::Redo } else { Command::Undo };
    if let ServerMessage::Ok { note, .. } = client.request(command)? {
        println!("{}", note.as_deref().unwrap_or("ok"));
    }
    Ok(())
}

/// `preset ls`, `preset load <name>` and `preset save <name>`.
fn preset(mut client: Client, words: &[String], tags: Vec<String>) -> Result<(), Failure> {
    let usage =
        || Failure::Usage("use `preset ls`, `preset load`, `preset save` or `preset rm`".into());
    let (verb, rest) = words.split_first().ok_or_else(usage)?;
    let name = rest.join(" ");
    let command = match verb.as_str() {
        "ls" if rest.len() <= 1 => Command::ListPresets,
        "load" if !rest.is_empty() => Command::LoadPreset { name: name.clone() },
        "save" if !rest.is_empty() => Command::SavePreset {
            name: name.clone(),
            tags: (!tags.is_empty()).then_some(tags),
        },
        "rm" if !rest.is_empty() => Command::DeletePreset { name: name.clone() },
        _ => return Err(usage()),
    };
    match client.request(command)? {
        ServerMessage::Presets { names, tags, .. } => {
            for listed in names {
                let its = tags.get(&listed).map(Vec::as_slice).unwrap_or_default();
                if !name.is_empty() && !its.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                if its.is_empty() {
                    println!("{listed}");
                } else {
                    println!("{listed}  [{}]", its.join(", "));
                }
            }
        }
        ServerMessage::Ok { note, .. } => println!("{}", note.as_deref().unwrap_or("ok")),
        _ => {}
    }
    Ok(())
}

/// Reads a WAV file as the wavetable form patches embed.
fn read_table(path: &str) -> Result<UserTable, Failure> {
    let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let audio = wav::decode(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let name = Path::new(path).file_stem().unwrap_or_default();
    let mono: Vec<f32> = audio
        .left
        .iter()
        .zip(&audio.right)
        .map(|(l, r)| (l + r) / 2.0)
        .collect();
    let table = UserTable::from_samples(&name.to_string_lossy(), &mono);
    Ok(table.map_err(|e| format!("{path}: {e}"))?)
}

/// `file` is a WAV file, or `none` to unload.
fn wavetable(osc: &str, file: &str, wanted: Option<String>) -> Result<(), Failure> {
    if table_slot(osc).is_none() {
        return Err(Failure::Usage(format!("use osc1, osc2 or osc3, not {osc}")));
    }
    let table = (file != "none").then(|| read_table(file)).transpose()?;
    let loading = table.is_some();
    let (name, data) = table.map_or_else(Default::default, |t| (t.name, Some(t.data)));
    let mut client = connect(wanted)?;
    let command = Command::LoadWavetable {
        osc: osc.to_owned(),
        name: name.clone(),
        data,
    };
    client.request(command)?;
    if loading {
        // Switch the oscillator over, so the new table is what plays.
        let imported = TYPES.iter().position(|t| *t == "Imported").unwrap_or(0);
        let id = format!("{osc}.type");
        client.request(Command::Set {
            id,
            value: imported as f32,
        })?;
        println!("ok {osc} plays {name}");
    } else {
        println!("ok {osc} unloaded");
    }
    Ok(())
}

/// `wavetable <osc> show|draw|harmonics|copy|remove|morph ...`.
fn frames(mut client: Client, words: &[String], json: bool) -> Result<(), Failure> {
    let usage = || Failure::Usage("wrong arguments for `wavetable`".into());
    let [osc, verb, number, rest @ ..] = words else {
        return Err(usage());
    };
    let count: u32 = number.parse().ok().filter(|n| *n > 0).ok_or_else(usage)?;
    let frame = count - 1;
    let values = || -> Result<Vec<f32>, Failure> {
        let [list] = rest else {
            return Err(usage());
        };
        list.split(',')
            .map(|v| v.trim().parse().map_err(|_| usage()))
            .collect()
    };
    let edit = match verb.as_str() {
        "show" if rest.is_empty() => None,
        "draw" => Some(TableEdit::Draw {
            frame,
            points: values()?,
        }),
        "harmonics" => Some(TableEdit::Harmonics {
            frame,
            levels: values()?,
        }),
        "copy" if rest.is_empty() => Some(TableEdit::Copy { frame }),
        "remove" if rest.is_empty() => Some(TableEdit::Remove { frame }),
        "morph" if rest.is_empty() => Some(TableEdit::Morph { count }),
        _ => return Err(usage()),
    };
    let osc = osc.clone();
    if let Some(edit) = edit {
        client.request(Command::EditWavetable { osc, edit })?;
        println!("ok");
        return Ok(());
    }
    let reply = client.request(Command::ViewFrame { osc, frame })?;
    if json {
        println!("{}", to_json(&reply)?);
    } else if let ServerMessage::Frame {
        frame,
        count,
        harmonics,
        ..
    } = reply
    {
        let levels: Vec<String> = harmonics.iter().map(|h| format!("{h:.2}")).collect();
        println!(
            "frame {} of {count}\nharmonics {}",
            frame + 1,
            levels.join(",")
        );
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

fn here() -> Option<PathBuf> {
    worktree_root(&std::env::current_dir().ok()?)
}

fn connect(wanted: Option<String>) -> Result<Client, Failure> {
    let here = here().map(|p| p.display().to_string());
    let chosen = choose(&list_instances(), wanted.as_deref(), here.as_deref())?;
    Ok(Client::connect(&chosen)?)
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
