//! Turns Serum's knobs and the file's matrix, tables and shapes into a Tern patch. Every
//! conversion here is a judgement about two different engines; what is lost gets listed.

use std::collections::{BTreeMap, BTreeSet};

use tern_engine::{Patch, Route, UserSample, UserTable, layout};

use crate::{Preset, file};

/// One Serum parameter: its position 0 to 1 and the text Serum shows for it.
#[derive(Debug, Clone)]
pub struct Knob {
    pub name: String,
    pub value: f32,
    pub shown: String,
}

/// Every parameter, in Serum's order (the modulation matrix refers to them by place).
pub struct Knobs(pub Vec<Knob>);

/// A sound file's rate and its left and right channels.
pub type Recording = (u32, Vec<f32>, Vec<f32>);

pub struct Imported {
    pub patch: Patch,
    /// What the Tern patch does not have at all.
    pub left_out: Vec<String>,
    /// What is there but will sound different.
    pub approximated: Vec<String>,
}

/// The four macros carry whatever names the preset gave them, so they are found by place.
const MACROS: usize = 218;

impl Knobs {
    fn knob(&self, name: &str) -> Option<&Knob> {
        self.0.iter().find(|k| k.name == name)
    }

    fn value(&self, name: &str) -> f32 {
        self.knob(name).map_or(0.0, |k| k.value)
    }

    fn shown(&self, name: &str) -> &str {
        self.knob(name).map_or("", |k| k.shown.trim())
    }

    fn on(&self, name: &str) -> bool {
        self.shown(name).eq_ignore_ascii_case("on")
    }

    /// The number the text starts with.
    fn number(&self, name: &str) -> f32 {
        leading(self.shown(name))
    }
}

/// The Q that Serum's EQ resonance knob, 0 to 1, gives a peak or a pass, as measured.
fn eq_q(knob: f32) -> f32 {
    const MEASURED: [(f32, f32); 6] = [
        (0.0, 0.1),
        (0.25, 0.17),
        (0.5, 1.27),
        (0.6, 2.5),
        (0.75, 6.0),
        (1.0, 18.6),
    ];
    let knob = knob.clamp(0.0, 1.0);
    let above = MEASURED
        .iter()
        .position(|(at, _)| *at >= knob)
        .unwrap_or(5)
        .max(1);
    let ((from, low), (to, high)) = (MEASURED[above - 1], MEASURED[above]);
    low * (high / low).powf((knob - from) / (to - from))
}

fn leading(text: &str) -> f32 {
    let end = text
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && "+-".contains(*c))))
        .map_or(text.len(), |(i, _)| i);
    text[..end].parse().unwrap_or(0.0)
}

/// Serum's envelope times: 32 s at the top, rising with the fifth power.
fn seconds(position: f32) -> f32 {
    32.0 * position.powi(5)
}

/// Serum's level knobs: gain is the square of the position. Tern's are the gain itself.
fn level(position: f32) -> f32 {
    100.0 * position * position
}

struct Builder<'a> {
    knobs: &'a Knobs,
    values: Vec<f32>,
    left_out: Vec<String>,
    approximated: Vec<String>,
}

impl Builder<'_> {
    fn set(&mut self, id: &str, value: f32) {
        let layout = layout();
        match layout.index_of(id) {
            Some(i) => self.values[i] = layout.params[i].desc.range.clamp(value),
            None => self.left_out.push(format!("(importer bug) no {id}")),
        }
    }

    fn choose(&mut self, id: &str, choice: &str) {
        let found = layout().index_of(id).and_then(|i| {
            let choices = layout().params[i].desc.range.choices();
            choices.iter().position(|c| *c == choice)
        });
        match found {
            Some(position) => self.set(id, position as f32),
            None => self
                .left_out
                .push(format!("(importer bug) no {id} = {choice}")),
        }
    }

    fn lose(&mut self, what: impl Into<String>) {
        self.left_out.push(what.into());
    }

    fn roughly(&mut self, what: impl Into<String>) {
        self.approximated.push(what.into());
    }

    fn oscillator(&mut self, n: usize, letter: &str, table: Table) {
        let k = self.knobs;
        let id = |part: &str| format!("osc{n}.{part}");
        let serum = |part: &str| format!("{letter} {part}");
        if !k.on(&format!("Osc {letter} On")) {
            return;
        }
        self.set(&id("on"), 1.0);
        self.set(&id("level"), level(k.value(&serum("Vol"))));
        self.set(&id("pan"), 2.0 * k.number(&serum("Pan")));
        self.set(&id("octave"), k.number(&serum("Octave")));
        self.set(&id("semi"), k.number(&serum("Semi")));
        self.set(&id("fine"), k.number(&serum("Fine")));
        let coarse = k.number(&serum("CoarsePit"));
        self.set(&id("pitch"), coarse);
        if coarse.abs() > 48.0 {
            self.roughly(format!(
                "Osc {letter} coarse pitch is limited to 48 semitones"
            ));
        }
        self.set(&id("unison"), k.number(&serum("Unison")));
        // The outer voices are 2 x position^2.5 semitones away; Tern reaches 1.
        let semitones = 2.0 * k.value(&serum("UniDet")).powf(2.5);
        self.set(&id("detune"), 100.0 * semitones);
        if semitones > 1.0 && k.number(&serum("Unison")) > 1.0 {
            self.roughly(format!(
                "Osc {letter} unison detune is limited to 1 semitone"
            ));
        }
        self.set(&id("blend"), k.number(&serum("UniBlend")));
        self.set(&id("width"), k.number(&format!("{letter} Uni LR")));
        self.set(&id("phase"), 100.0 * k.value(&serum("Phase")));
        self.set(&id("random"), 100.0 * k.value(&serum("RandPhase")));
        for extra in ["Uni Warp", "Uni WTPos"] {
            if k.knob(&format!("{letter} {extra}")).is_some()
                && k.number(&format!("{letter} {extra}")) != 0.0
            {
                self.lose(format!("Osc {letter} unison {}", &extra[4..]));
            }
        }
        let stack = k.shown(&format!("{letter} Uni Stack"));
        if !stack.is_empty() && stack != "off" {
            self.lose(format!("Osc {letter} unison stack {stack}"));
        }
        let routed = k.on(&format!("Osc{letter}>Fil"));
        self.choose(&id("route"), if routed { "Filter 1" } else { "Direct" });

        match table {
            Table::Loaded => {
                self.choose(&id("type"), "Imported");
                self.set(&id("wt.position"), 100.0 * k.value(&serum("WTPos")));
            }
            Table::Default => self.choose(&id("basic.shape"), "Saw"),
            Table::Missing(name) => self.lose(format!(
                "Osc {letter} wavetable \"{name}\" could not be read; a saw plays instead"
            )),
        }
        self.warp(n, letter);
    }

    fn warp(&mut self, n: usize, letter: &str) {
        let k = self.knobs;
        let mode = k.shown(&format!("WarpOsc{letter}"));
        let amount = k.value(&format!("{letter} Warp"));
        // Serum's two-way warps do nothing at the middle of the knob.
        let either = (2.0 * amount - 1.0).abs();
        let other = if letter == "A" { "B" } else { "A" };
        let (warp, amount) = match mode {
            "" | "Off" => return,
            "Sync" => ("Sync", amount),
            "Sync 1/2 Win." | "Sync Window" => {
                self.roughly(format!("Osc {letter} windowed sync is plain sync"));
                ("Sync", amount)
            }
            "Bend +" => ("Bend +", amount),
            "Bend -" => ("Bend -", amount),
            "Bend +/-" if amount >= 0.5 => ("Bend +", either),
            "Bend +/-" => ("Bend -", either),
            "PWM" => ("PWM", amount),
            "Asym +" => ("Asym", amount),
            "Asym +/-" if amount >= 0.5 => ("Asym", either),
            "Mirror" => ("Mirror", amount),
            "FM (Noise)" | "FM (Sub)" => {
                let from = if mode == "FM (Sub)" { "Sub" } else { "Noise" };
                self.choose(&format!("osc{n}.warp.from"), from);
                ("FM", amount)
            }
            _ if mode.ends_with(&format!("(from {other})")) => {
                // Serum's A and B are Tern's first and second.
                if n == 2 {
                    self.choose("osc2.warp.from", "Prev Osc");
                }
                (&mode[..2], amount)
            }
            _ => {
                self.lose(format!("Osc {letter} warp {mode}"));
                return;
            }
        };
        self.choose(&format!("osc{n}.warp"), warp);
        self.set(&format!("osc{n}.warp.amount"), 100.0 * amount);
    }

    fn sub_and_noise(&mut self) {
        let k = self.knobs;
        if k.on("Osc S On") {
            self.set("sub.on", 1.0);
            self.set("sub.level", level(k.value("Sub Osc Level")));
            self.set("sub.pan", 2.0 * k.number("Sub Osc Pan"));
            let shape = k.shown("SubOscShape");
            let near = match shape {
                "RoundRect" => "Square",
                "Pulse" => "Square",
                "Triangle" | "Saw" | "Square" => shape,
                _ => "Sine",
            };
            if near != shape && !shape.is_empty() {
                self.roughly(format!("sub shape {shape} is {near}"));
            }
            self.choose("sub.shape", near);
            let octave = k.number("SubOscOctave");
            self.set("sub.octave", octave.clamp(-3.0, 0.0));
            self.set("sub.pitch", 12.0 * (octave - octave.clamp(-3.0, 0.0)));
            let routed = k.on("OscS>Fil");
            self.choose("sub.route", if routed { "Filter 1" } else { "Direct" });
        }
        if k.on("Osc N On") {
            self.set("noise.on", 1.0);
            self.set("noise.level", level(k.value("Noise Level")));
            self.set("noise.pan", 2.0 * k.number("Noise Pan"));
            self.set("noise.phase", 100.0 * k.value("Noise Phase"));
            self.set("noise.random", 100.0 * k.value("Noise RandPhase"));
            self.noise_pitch();
            let routed = k.on("OscN>Fil");
            self.choose("noise.route", if routed { "Filter 1" } else { "Direct" });
        }
    }

    /// Serum shows the pitch in semitones when the noise follows the keys, and as a percentage
    /// when it does not.
    fn noise_pitch(&mut self) {
        let Some(knob) = self.knobs.knob("Noise Pitch") else {
            return;
        };
        let turned = knob.value - 0.5;
        let tracked = knob.shown.contains('.');
        let semitones = if tracked {
            // It plays at its own speed an octave above Tern's middle C.
            128.0 * turned - 12.0
        } else if turned >= 0.0 {
            96.0 * turned
        } else {
            384.0 * turned
        };
        self.set("noise.track", f32::from(u8::from(tracked)));
        self.set("noise.tune", semitones.clamp(-96.0, 60.0));
    }

    /// What the noise plays: the preset's recording, or else the nearest built-in noise.
    fn noise_source(&mut self, name: &str, found: Option<&UserSample>) {
        if found.is_some() {
            self.choose("noise.type", "Sample");
            // Serum keeps this switch where it cannot be read. Its attacks are hits.
            if name.starts_with("Attacks") {
                self.set("noise.oneshot", 1.0);
            }
            return;
        }
        let lower = name.to_lowercase();
        let colour = [("pink", "Pink"), ("brown", "Brown"), ("crackle", "Crackle")]
            .into_iter()
            .find_map(|(word, colour)| lower.contains(word).then_some(colour))
            .unwrap_or("White");
        self.choose("noise.type", colour);
        if !lower.contains("white") {
            let name = if name.is_empty() { "(default)" } else { name };
            self.lose(format!(
                "noise sample \"{name}\"; Tern's {} noise plays instead",
                colour.to_lowercase()
            ));
        }
    }

    fn envelopes(&mut self) {
        let k = self.knobs;
        for n in 1..=3 {
            let serum = |part: &str| format!("Env{n} {part}");
            let id = |part: &str| format!("env{n}.{part}");
            // Only the first of Serum's envelopes names its knobs "Dec" and "Hold".
            let either = |a: &str, b: &str| {
                let first = k.value(&serum(a));
                if k.knob(&serum(a)).is_some() {
                    first
                } else {
                    k.value(&serum(b))
                }
            };
            self.set(&id("attack"), seconds(k.value(&serum("Atk"))));
            self.set(&id("hold"), seconds(either("Hold", "Hld")));
            self.set(&id("decay"), seconds(k.value(&serum("Dec"))));
            self.set(&id("release"), seconds(k.value(&serum("Rel"))));
            let sustain = k.value(&serum("Sus"));
            // Envelope 1 is loudness, which Serum shows in dB.
            let sustain = if n == 1 {
                level(sustain)
            } else {
                100.0 * sustain
            };
            self.set(&id("sustain"), sustain);
        }
        for (serum, id) in [
            ("A curve", "attack_curve"),
            ("D curve", "decay_curve"),
            ("R curve", "release_curve"),
        ] {
            for n in 1..=3 {
                if let Some(knob) = k.knob(&format!("{serum}{n}")) {
                    let curve = curve_of(knob.value);
                    self.set(&format!("env{n}.{id}"), curve);
                }
            }
        }
    }

    fn filter(&mut self, to: &str, serum: &Filter) -> bool {
        let k = self.knobs;
        let kind = k.shown(serum.kind);
        let Some((tern, exact)) = filter_type(kind) else {
            self.lose(format!("{} type {kind}; left off", serum.what));
            return false;
        };
        if !exact {
            self.roughly(format!("{} type {kind} is {tern}", serum.what));
        }
        self.choose(&format!("{to}.type"), tern);
        self.set(&format!("{to}.cutoff"), k.number(serum.cutoff));
        self.set(&format!("{to}.resonance"), k.number(serum.resonance));
        self.set(&format!("{to}.drive"), k.number(serum.drive));
        if matches!(tern, "Comb" | "Formant" | "Phaser") {
            self.set(&format!("{to}.character"), k.number(serum.character));
        }
        true
    }

    fn master(&mut self) {
        let k = self.knobs;
        let shown = k.shown("MasterVol");
        let db = shown.split_once('(').map_or(0.0, |(_, rest)| leading(rest));
        self.set("master.gain", db + MASTER_OFFSET_DB);
        // Serum leaves a note's level alone unless the matrix routes velocity to it.
        self.set("master.velocity", 0.0);
        let porta = k.value("PortTime");
        if porta > 0.0 {
            self.set("master.glide", seconds(porta));
            self.roughly("glide time");
        }
        for n in 0..4 {
            let value = k.0.get(MACROS + n).map_or(0.0, |knob| knob.value);
            self.set(&format!("macro{}.value", n + 1), 100.0 * value);
        }
        for (id, knob) in [("master.bend_up", "Bend U"), ("master.bend_down", "Bend D")] {
            if k.knob(knob).is_some() {
                self.set(id, k.number(knob));
            }
        }
        self.roughly("mono, legato and voice count are not read; check the voice mode");
    }

    fn effects(&mut self) {
        let k = self.knobs;
        if k.on("Hyp Enable") {
            self.set("fx.hyper.on", 1.0);
            self.set("fx.hyper.mix", k.number("Hyp_Wet"));
            self.set("fx.hyper.detune", k.number("Hyp_Detune"));
            self.set("fx.hyper.size", k.number("HypDim_Size"));
            self.roughly("hyper/dimension is a different effect inside");
        }
        if k.on("Dist Enable") {
            self.set("fx.distortion.on", 1.0);
            self.set("fx.distortion.mix", k.number("Dist_Wet"));
            self.set("fx.distortion.drive", k.number("Dist_Drv"));
            let mode = k.shown("Dist_Mode");
            let near = match mode {
                "Tube" => "Tube",
                "SoftClip" => "Soft",
                "HardClip" => "Hard",
                "Lin.Fold" | "Sin Fold" => "Fold",
                _ => "Soft",
            };
            self.choose("fx.distortion.type", near);
            self.roughly(format!("distortion {mode} is Tern's {near}"));
            let place = match k.shown("Dist_PrePost") {
                "Pre" => "Pre",
                "Post" => "Post",
                _ => "Off",
            };
            if place != "Off" {
                self.choose("fx.distortion.filter", place);
                let cutoff = k.number("Dist_Freq");
                self.set("fx.distortion.cutoff", cutoff);
                self.set("fx.distortion.morph", k.value("Dist_L/B/H") * 100.0);
                self.set("fx.distortion.resonance", k.value("Dist_BW") * 100.0);
            }
        }
        if k.on("Flg Enable") {
            self.set("fx.flanger.on", 1.0);
            self.set("fx.flanger.mix", k.number("Flg_Wet"));
            self.set("fx.flanger.depth", k.number("Flg_Dep"));
            self.set("fx.flanger.feedback", k.number("Flg_Feed"));
            self.rate("fx.flanger.rate", "Flg_Rate", "flanger");
        }
        if k.on("Phs Enable") {
            self.set("fx.phaser.on", 1.0);
            self.set("fx.phaser.mix", k.number("Phs_Wet"));
            self.set("fx.phaser.depth", k.number("Phs_Dpth"));
            self.set("fx.phaser.frequency", k.number("Phs_Frq"));
            self.set("fx.phaser.feedback", k.number("Phs_Feed"));
            self.rate("fx.phaser.rate", "Phs_Rate", "phaser");
        }
        if k.on("Cho Enable") {
            self.set("fx.chorus.on", 1.0);
            self.set("fx.chorus.mix", k.number("Cho_Wet"));
            self.set("fx.chorus.delay", k.number("Cho_Dly") / 1000.0);
            self.set("fx.chorus.depth", 100.0 * k.value("Cho_Dep"));
            self.set("fx.chorus.feedback", k.number("Cho_Feed"));
            self.rate("fx.chorus.rate", "Cho_Rate", "chorus");
        }
        if k.on("Dly Enable") {
            self.delay();
        }
        if k.on("Comp Enable") {
            self.set("fx.compressor.on", 1.0);
            // The two modes read Serum's threshold differently, as measured.
            let multiband = k.shown("CmpMBnd") == "MultBand";
            let offset = if multiband {
                TERN_LEVEL_DB
            } else {
                SINGLE_BAND_OFFSET_DB
            };
            self.set("fx.compressor.threshold", k.number("Cmp_Thr") + offset);
            self.set("fx.compressor.mix", k.number("Comp_Wet"));
            let ratio = match k.shown("Cmp_Rat") {
                "Limit" => 20.0,
                _ => k.number("Cmp_Rat"),
            };
            self.set("fx.compressor.ratio", ratio);
            self.set("fx.compressor.attack", k.number("Cmp_Att") / 1000.0);
            self.set("fx.compressor.release", k.number("Cmp_Rel") / 1000.0);
            self.set("fx.compressor.makeup", k.number("CmpGain"));
            if multiband {
                self.set("fx.compressor.multiband", 1.0);
                // Serum's band amounts run from 0 to 200 %, about 5 dB either side of 100.
                for (id, knob) in [("low", "L"), ("mid", "M"), ("high", "H")] {
                    let amount = k.number(&format!("CompMB {knob}"));
                    self.set(&format!("fx.compressor.{id}"), (amount - 100.0) * 0.05);
                }
            }
        }
        if k.on("Rev Enable") {
            self.set("fx.reverb.on", 1.0);
            self.set("fx.reverb.mix", k.number("Verb Wet") * REVERB_LEVEL);
            let size = k.number("VerbSize");
            self.set("fx.reverb.size", size);
            self.set("fx.reverb.decay", reverb_seconds(size));
            self.set("fx.reverb.predelay", k.number("VerbPDly") / 1000.0);
            self.set("fx.reverb.width", k.number("VerbWdth"));
            let damp = k.number("VerbDamp") / 100.0;
            self.set("fx.reverb.damping", 20_000.0 * 0.025f32.powf(damp));
            self.roughly(
                "reverb is a different design; its length and level are matched by measurement",
            );
        }
        if k.on("EQ Enable") {
            self.eq();
        }
        if k.on("FX Fil Enable") {
            let serum = Filter {
                what: "effect filter",
                kind: "FX Fil Type",
                cutoff: "FX Fil Freq",
                resonance: "FX Fil Reso",
                drive: "FX Fil Drive",
                character: "FX Fil Var",
            };
            if self.filter("fx.filter", &serum) {
                self.set("fx.filter.on", 1.0);
                self.set("fx.filter.mix", k.number("FX Fil Wet"));
            }
        }
    }

    /// An effect's speed in Hz; Tern's effects cannot follow the tempo.
    fn rate(&mut self, id: &str, serum: &str, what: &str) {
        let shown = self.knobs.shown(serum);
        match shown.strip_suffix("Hz") {
            Some(hz) => self.set(id, leading(hz.trim())),
            None if shown.parse::<f32>().is_ok() => self.set(id, leading(shown)),
            None => self.lose(format!("{what} speed \"{shown}\" follows the tempo")),
        }
    }

    fn delay(&mut self) {
        let k = self.knobs;
        self.set("fx.delay.on", 1.0);
        self.set("fx.delay.mix", k.number("Dly_Wet"));
        self.set("fx.delay.feedback", k.number("Dly_Feed"));
        let synced = k.on("Dly_BPM_Sync");
        self.set("fx.delay.sync", f32::from(u8::from(synced)));
        let left = k.shown("Dly_TimL");
        let right = k.shown("Dly_TimR");
        let split = k.shown("Dly_Link") != "Link" && left != right;
        self.set("fx.delay.split", f32::from(u8::from(split)));
        let sides = [("fx.delay.time", "fx.delay.division", left)]
            .into_iter()
            .chain(split.then_some(("fx.delay.time_r", "fx.delay.division_r", right)));
        for (time_id, division_id, shown) in sides {
            if synced {
                // The delay has no division longer than one bar.
                match division(shown).filter(|d| !d.ends_with("bars")) {
                    Some(d) => self.choose(division_id, d),
                    None => self.lose(format!("delay time {shown}")),
                }
            } else {
                self.set(time_id, leading(shown) / 1000.0);
            }
        }
        let ping = k.shown("Dly_Mode") == "Ping-Pong";
        self.set("fx.delay.pingpong", f32::from(u8::from(ping)));
        // Serum filters the echoes with a band; keep its upper edge.
        let top = k.number("Dly_Freq") * 2f32.powf(k.number("Dly_BW") / 2.0);
        self.set("fx.delay.tone", top);
        self.roughly("the delay's filter only cuts the highs");
    }

    fn eq(&mut self) {
        let k = self.knobs;
        self.set("fx.eq.on", 1.0);
        // Serum calls the third type "LPF" on both bands, but the low band's is a high-pass. Its low
        // band also sits two octaves under the frequency it shows.
        for (band, end, pass, divide) in [
            ("low", "L", "High-pass", 4.0),
            ("high", "H", "Low-pass", 1.0),
        ] {
            let frequency = k.number(&format!("EQ Frq{end}")) / divide;
            let gain = k.number(&format!("EQ Vol{end}"));
            let q = eq_q(k.value(&format!("EQ Q {end}")));
            match k.shown(&format!("EQ Typ{end}")) {
                "Shelf" => {
                    self.set(&format!("fx.eq.{band}.frequency"), frequency);
                    self.set(&format!("fx.eq.{band}.gain"), gain);
                }
                "Peak" => {
                    self.choose(&format!("fx.eq.{band}.type"), "Peak");
                    self.set(&format!("fx.eq.{band}.frequency"), frequency);
                    self.set(&format!("fx.eq.{band}.gain"), gain);
                    self.set(&format!("fx.eq.{band}.q"), q);
                }
                "LPF" => {
                    self.choose(&format!("fx.eq.{band}.type"), pass);
                    self.set(&format!("fx.eq.{band}.frequency"), frequency);
                    self.set(&format!("fx.eq.{band}.q"), q);
                }
                other => self.lose(format!("EQ {band} band type {other}")),
            }
        }
    }

    /// The shapes and speeds of LFO 1 to 4, for those the matrix uses.
    fn lfos(&mut self, preset: &Preset, used: &BTreeSet<usize>) -> BTreeMap<String, Vec<Point>> {
        let k = self.knobs;
        let mut drawn = BTreeMap::new();
        for &n in used {
            let shown = k.shown(&format!("LFO{n} Rate"));
            let id = format!("lfo{n}");
            if let Some(hz) = shown.strip_suffix("Hz") {
                self.set(&format!("{id}.sync"), 0.0);
                self.set(&format!("{id}.rate"), leading(hz.trim()));
            } else {
                self.set(&format!("{id}.sync"), 1.0);
                match division(shown) {
                    Some(d) => self.choose(&format!("{id}.division"), d),
                    None => self.lose(format!("LFO {n} speed {shown}")),
                }
            }
            for extra in ["Rise", "Delay"] {
                let value = k.shown(&format!("LFO{n} {extra}"));
                if !matches!(value, "" | "Off" | "0.0 s" | "0.0") {
                    self.lose(format!("LFO {n} {} {value}", extra.to_lowercase()));
                }
            }
            let smooth = k.number(&format!("LFO{n} smooth"));
            self.set(&format!("{id}.smooth"), smooth);
            let shape = preset.lfo(n - 1);
            if shape.len() < 2 {
                self.lose(format!("LFO {n} shape could not be read"));
            } else if shape.len() > 64 {
                self.lose(format!("LFO {n} shape has more than 64 points"));
            } else if !is_triangle(&shape) {
                self.choose(&format!("{id}.shape"), "Custom");
                drawn.insert(id, shape.iter().map(point).collect());
            }
        }
        if !used.is_empty() {
            self.roughly("LFOs restart with each note; Serum's trigger mode is not read");
        }
        drawn
    }

    fn matrix(&mut self, preset: &Preset) -> (Vec<Route>, BTreeSet<usize>) {
        let (mut routes, mut lfos) = (Vec::new(), BTreeSet::new());
        for (row, slot) in preset.slots() {
            let dest = self.knobs.0.get(slot.dest).map_or("", |k| k.name.as_str());
            let to = destination(dest);
            let from = source(slot.source);
            let (Some((dst, scale)), Some(src)) = (to, from.clone()) else {
                let dest = if dest.is_empty() { "?" } else { dest };
                let from = from.unwrap_or_else(|| format!("source {}", slot.source));
                self.lose(format!("modulation {row}: {from} to {dest}"));
                continue;
            };
            let allowed = layout().index_of(&dst);
            if !allowed.is_some_and(|i| layout().params[i].desc.modulatable) {
                self.lose(format!("modulation {row}: {src} to {dest}"));
                continue;
            }
            let via = source(slot.via);
            if slot.via != 0 && via.is_none() {
                self.roughly(format!("modulation {row} loses its aux source"));
            }
            for name in [Some(&src), via.as_ref()].into_iter().flatten() {
                if let Some(n) = name.strip_prefix("lfo").and_then(|n| n.parse().ok()) {
                    lfos.insert(n);
                }
            }
            if slot.option != 0 {
                self.roughly(format!("modulation {row} has a setting that is not read"));
            }
            let out = if slot.out > 0.0 { slot.out } else { 1.0 };
            // Serum's amount covers the whole swing; Tern's covers each side of a two-way route.
            let scale = if slot.bipolar { scale / 2.0 } else { scale };
            routes.push(Route {
                src,
                dst,
                amount: (slot.amount * out * scale).clamp(-1.0, 1.0),
                bipolar: slot.bipolar,
                via,
            });
        }
        (routes, lfos)
    }
}

/// How an oscillator's wavetable turned out.
enum Table {
    Default,
    Loaded,
    Missing(String),
}

struct Filter {
    what: &'static str,
    kind: &'static str,
    cutoff: &'static str,
    resonance: &'static str,
    drive: &'static str,
    character: &'static str,
}

/// How much quieter the same sound is when it reaches Tern's effects than Serum's, measured.
const TERN_LEVEL_DB: f32 = -18.0;

/// Serum's single band compressor starts 9.5 dB (on average, 12.5 at the peaks) above the
/// threshold it shows.
const SINGLE_BAND_OFFSET_DB: f32 = 12.5 + TERN_LEVEL_DB;

/// Tern is much quieter than Serum at the same settings, to leave room for chords. This puts
/// Serum's usual master level (70 %, -9.3 dB) at Tern's usual 0 dB.
const MASTER_OFFSET_DB: f32 = 9.3;

/// Serum's envelope curve knob (0 to 1) as Tern's percent. Measured: the middle is a straight
/// line, and the usual decay (0.666) matches Tern at -58 %.
/// Tern's reverb is louder than Serum's while a note sounds, at the same wet setting.
const REVERB_LEVEL: f32 = 0.6;

/// How long Serum's plate takes to fall 60 dB, by its size in percent, as measured.
fn reverb_seconds(size: f32) -> f32 {
    const MEASURED: [(f32, f32); 6] = [
        (0.0, 0.3),
        (10.0, 0.8),
        (35.0, 2.8),
        (50.0, 7.0),
        (75.0, 11.0),
        (100.0, 11.0),
    ];
    let size = size.clamp(0.0, 100.0);
    MEASURED
        .windows(2)
        .find(|pair| size <= pair[1].0)
        .map_or(11.0, |pair| {
            let [(x0, y0), (x1, y1)] = [pair[0], pair[1]];
            y0 + (y1 - y0) * (size - x0) / (x1 - x0)
        })
}

fn curve_of(position: f32) -> f32 {
    (0.5 - position) * 350.0
}

/// Tern's type for a Serum filter, and whether it is the same kind of filter.
fn filter_type(serum: &str) -> Option<(&'static str, bool)> {
    let poles: u32 = serum
        .rsplit(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(12);
    let steep = poles >= 24;
    let pick = |gentle, sharp| if steep { sharp } else { gentle };
    Some(if serum.starts_with("MG Low") {
        (if poles >= 18 { "Ladder" } else { "Low 12" }, poles >= 12)
    } else if serum.starts_with("Low ") && serum != "Low EQ 12" {
        (pick("Low 12", "Low 24"), poles == 12 || poles == 24)
    } else if serum.starts_with("French LP") || serum.starts_with("German LP") {
        ("Low 24", false)
    } else if serum.starts_with("High ") {
        (pick("High 12", "High 24"), poles == 12 || poles == 24)
    } else if serum.starts_with("Band ") && !serum.starts_with("Band EQ") {
        (pick("Band 12", "Band 24"), true)
    } else if serum.starts_with("Notch") {
        (pick("Notch 12", "Notch 24"), true)
    } else if serum.starts_with("LP ") {
        ("Low 12", false)
    } else if serum.starts_with("HP ") {
        ("High 12", false)
    } else if serum.starts_with("BP ") || serum.starts_with("Peak") {
        (pick("Band 12", "Band 24"), false)
    } else if serum.starts_with("L/") {
        (pick("Low 12", "Low 24"), false)
    } else if serum.starts_with("Cmb") || serum.starts_with("Flg") {
        ("Comb", false)
    } else if serum.starts_with("Formant") {
        ("Formant", false)
    } else if serum.starts_with("Phs") || serum.starts_with("FPhs") {
        ("Phaser", false)
    } else {
        return None;
    })
}

fn division(serum: &str) -> Option<&'static str> {
    Some(match serum {
        "8 bar" => "8 bars",
        "4 bar" => "4 bars",
        "2 bar" => "2 bars",
        "bar" | "1 bar" => "1 bar",
        "1/2" => "1/2",
        "1/4" => "1/4",
        "1/8" => "1/8",
        "1/16" => "1/16",
        "1/32" => "1/32",
        "1/4 t" | "1/4t" => "1/4 T",
        "1/8 t" | "1/8t" => "1/8 T",
        "1/4." => "1/4 D",
        "1/8." => "1/8 D",
        _ => return None,
    })
}

/// Serum's source numbers, worked out from how presets use them.
fn source(code: u8) -> Option<String> {
    Some(match code {
        1 => "modwheel".into(),
        2..=4 => format!("env{}", code - 1),
        5..=8 => format!("lfo{}", code - 4),
        9 => "velocity".into(),
        10 => "note".into(),
        17..=20 => format!("macro{}", code - 16),
        _ => return None,
    })
}

/// Tern's parameter for a Serum one, and how to scale an amount to the same physical movement.
fn destination(serum: &str) -> Option<(String, f32)> {
    let osc = |letter: &str| if letter == "A" { "osc1" } else { "osc2" };
    if let Some((letter @ ("A" | "B"), part)) = serum.split_once(' ') {
        let (part, scale) = match part {
            "Vol" => ("level", 1.0),
            "Pan" => ("pan", 1.0),
            // Tern's semitone knob cannot be modulated; its pitch can, over 96 semitones to 24.
            "Semi" => ("pitch", 24.0 / 96.0),
            "Fine" => ("fine", 1.0),
            "WTPos" => ("wt.position", 1.0),
            "Warp" => ("warp.amount", 1.0),
            // Serum's knob spans 128 semitones, Tern's 96.
            "CoarsePit" => ("pitch", 128.0 / 96.0),
            "UniDet" => ("detune", 1.0),
            "UniBlend" => ("blend", 1.0),
            _ => return None,
        };
        return Some((format!("{}.{part}", osc(letter)), scale));
    }
    // Octaves covered by the two cutoff knobs.
    let cutoff = (22_090f32 / 8.0).log2() / (20_000f32 / 20.0).log2();
    let (id, scale) = match serum {
        "Noise Level" => ("noise.level", 1.0),
        "Sub Osc Level" => ("sub.level", 1.0),
        "Fil Cutoff" => ("filter1.cutoff", cutoff),
        "Fil Reso" => ("filter1.resonance", 1.0),
        "Fil Driv" => ("filter1.drive", 1.0),
        "Fil Mix" => ("filter1.mix", 1.0),
        "Fil Var" => ("filter1.character", 1.0),
        "MasterVol" => ("master.gain", 1.0),
        "Dist_Wet" => ("fx.distortion.mix", 1.0),
        "Dist_Drv" => ("fx.distortion.drive", 1.0),
        "Verb Wet" => ("fx.reverb.mix", 1.0),
        "VerbSize" => ("fx.reverb.size", 1.0),
        "Dly_Wet" => ("fx.delay.mix", 1.0),
        "Dly_Feed" => ("fx.delay.feedback", 1.0),
        "Cho_Wet" => ("fx.chorus.mix", 1.0),
        "Flg_Wet" => ("fx.flanger.mix", 1.0),
        "Phs_Wet" => ("fx.phaser.mix", 1.0),
        "Phs_Frq" => ("fx.phaser.frequency", 1.0),
        "Hyp_Wet" => ("fx.hyper.mix", 1.0),
        "FX Fil Freq" => ("fx.filter.cutoff", cutoff),
        "FX Fil Reso" => ("fx.filter.resonance", 1.0),
        "Env1 Atk" => ("env1.attack", 1.0),
        "Env1 Dec" => ("env1.decay", 1.0),
        "LFO1 Rate" => ("lfo1.rate", 1.0),
        "LFO2 Rate" => ("lfo2.rate", 1.0),
        _ => return None,
    };
    Some((id.to_owned(), scale))
}

type Point = [f32; 3];

/// Serum measures y from the top, and bends a segment with 0.5 as straight.
fn point(p: &file::Point) -> Point {
    [p.x, 1.0 - p.y, (p.curve * 2.0 - 1.0).clamp(-1.0, 1.0)]
}

fn is_triangle(shape: &[file::Point]) -> bool {
    let want = [(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)];
    shape.len() == 3
        && shape.iter().zip(want).all(|(p, (x, y))| {
            (p.x - x).abs() < 0.001 && (p.y - y).abs() < 0.001 && (p.curve - 0.5).abs() < 0.01
        })
}

/// `table` reads a wavetable named relative to Serum's Tables folder, and `recording` a noise
/// sample from its Noises folder.
pub fn import(
    name: &str,
    preset: &Preset,
    knobs: &Knobs,
    table: &dyn Fn(&str) -> Result<Vec<f32>, String>,
    recording: &dyn Fn(&str) -> Result<Recording, String>,
) -> Result<Imported, String> {
    if knobs.knob("Osc A On").is_none() {
        return Err("these do not look like Serum's parameters".into());
    }
    let mut builder = Builder {
        knobs,
        values: layout().defaults(),
        left_out: Vec::new(),
        approximated: Vec::new(),
    };
    // Tern starts with an oscillator on; only Serum says which ones are.
    for id in ["osc1.on", "osc2.on", "osc3.on", "sub.on", "noise.on"] {
        builder.set(id, 0.0);
    }

    let mut loaded = Vec::new();
    for (osc, letter) in [(0, "A"), (1, "B")] {
        let file = preset.table_name(osc);
        let stored = preset.tables.get(osc).filter(|t| !t.is_empty());
        let state =
            if (file.is_empty() && stored.is_none()) || !knobs.on(&format!("Osc {letter} On")) {
                Table::Default
            } else {
                let stem = file.rsplit(['/', '\\']).next().unwrap_or(&file);
                let stem = stem.strip_suffix(".wav").unwrap_or(stem);
                let stem = if stem.is_empty() { name } else { stem };
                // What the preset carries wins over a file of the same name.
                let samples = stored.map_or_else(|| table(&file), |t| Ok(t.clone()));
                match samples.and_then(|samples| UserTable::from_samples(stem, &samples)) {
                    Ok(found) => {
                        loaded.push((osc, found));
                        Table::Loaded
                    }
                    Err(_) => Table::Missing(file),
                }
            };
        builder.oscillator(osc + 1, letter, state);
    }
    builder.sub_and_noise();
    if preset.noise_direct() && knobs.on("Osc N On") {
        builder.choose("noise.route", "No Effects");
    }
    let mut sample = None;
    if knobs.on("Osc N On") {
        let file = preset.table_name(2);
        let stem = file.rsplit(['/', '\\']).next().unwrap_or(&file);
        let stem = stem.strip_suffix(".wav").unwrap_or(stem);
        // Plain white noise is the same from Tern's own.
        if !file.is_empty() && !file.to_lowercase().contains("white") {
            sample = recording(&file)
                .and_then(|(rate, left, right)| {
                    UserSample::from_channels(stem, rate, &left, &right)
                })
                .ok();
        }
        builder.noise_source(&file, sample.as_ref());
    }
    builder.envelopes();
    if knobs.on("Filter On") {
        let serum = Filter {
            what: "filter",
            kind: "Fil Type",
            cutoff: "Fil Cutoff",
            resonance: "Fil Reso",
            drive: "Fil Driv",
            character: "Fil Var",
        };
        if builder.filter("filter1", &serum) {
            builder.set("filter1.on", 1.0);
            builder.set("filter1.mix", knobs.number("Fil Mix"));
        }
    }
    builder.master();
    builder.effects();
    let (routes, used) = builder.matrix(preset);
    let drawn = builder.lfos(preset, &used);

    let mut patch = Patch::from_values(name, &builder.values);
    for (osc, found) in &loaded {
        patch.set_table(*osc, found);
    }
    patch.set_sample(sample.as_ref());
    patch.set_routes(&routes);
    patch.set_lfos(&drawn);
    let order = [
        "hyper",
        "distortion",
        "flanger",
        "phaser",
        "chorus",
        "delay",
        "compressor",
        "reverb",
        "eq",
        "filter",
    ];
    patch.set_fx_order(&order.map(str::to_owned));
    let Builder {
        left_out,
        approximated,
        ..
    } = builder;
    Ok(Imported {
        patch,
        left_out,
        approximated,
    })
}

#[cfg(test)]
mod tests;
