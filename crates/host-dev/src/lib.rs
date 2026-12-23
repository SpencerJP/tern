//! The synth without a DAW: audio out, MIDI in and the control server.

mod device;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use tern_control::{Listen, Server, random_token};
use tern_protocol::InstanceInfo;

pub use tern_session::synth::{Audio, Synth as Store, new};

/// Fills a sound card's buffer, whatever its kind of sample.
pub trait Fill {
    /// Real-time safe.
    fn fill<T: cpal::Sample + cpal::FromSample<f32>>(&mut self, out: &mut [T], channels: usize);
}

impl Fill for Audio {
    fn fill<T: cpal::Sample + cpal::FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        self.fill_with(out, channels, T::from_sample_);
    }
}

pub struct Options {
    /// Where the patch and the token are kept, so a restart carries on where it was.
    pub session: PathBuf,
    /// 0 picks a free port.
    pub port: u16,
    pub mute: bool,
    /// Also serve other devices on the local network.
    pub lan: bool,
    /// For a parent process: stop when it closes our standard input, or exits.
    pub until_stdin_closes: bool,
    pub info: InstanceInfo,
}

/// How long a change may wait before it is saved.
const SAVE_EVERY: Duration = Duration::from_millis(200);

fn token(session: &Path) -> io::Result<String> {
    let file = session.join("token");
    if let Ok(text) = fs::read_to_string(&file)
        && !text.trim().is_empty()
    {
        return Ok(text.trim().to_owned());
    }
    let token = random_token()?;
    fs::write(file, &token)?;
    Ok(token)
}

/// Replaces the file in one step, so being killed never leaves half a patch.
fn save(file: &Path, text: &str) -> io::Result<()> {
    let part = file.with_extension("part");
    fs::write(&part, text)?;
    fs::rename(part, file)
}

/// Serves until the process is stopped.
pub fn run(options: Options) -> Result<(), String> {
    let session = &options.session;
    let failed = |what: &str, e: io::Error| format!("{what}: {e}");
    fs::create_dir_all(session).map_err(|e| failed("could not create the session folder", e))?;
    let patch = session.join("patch.json");

    let (store, audio) = new();
    if let Ok(text) = fs::read_to_string(&patch) {
        match store.load(&text) {
            Ok(warnings) => warnings.iter().for_each(|w| eprintln!("warning: {w}")),
            Err(e) => eprintln!("warning: {}: {e}; starting fresh", patch.display()),
        }
    }

    // Both must stay alive for as long as we serve.
    let _stream =
        device::output(audio, options.mute).inspect_err(|e| eprintln!("warning: no sound: {e}"));
    let _midi = device::midi(&store);

    let listen = Listen {
        port: options.port,
        lan: options.lan,
        token: Some(token(session).map_err(|e| failed("could not write the token", e))?),
        ..Listen::default()
    };
    let server = Server::start_on(options.info, store.clone(), listen)
        .map_err(|e| failed("could not start the control server", e))?;
    println!("instance {} at {}", server.instance().info.id, server.url());

    let stop = Arc::new(AtomicBool::new(false));
    if options.until_stdin_closes {
        let stop = stop.clone();
        thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            stop.store(true, Ordering::Relaxed);
        });
    }
    let mut saved = String::new();
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        let now = store.patch_json();
        if now != saved {
            match save(&patch, &now) {
                Ok(()) => saved = now,
                Err(e) => eprintln!("warning: could not save the patch: {e}"),
            }
        }
        if stopping {
            return Ok(());
        }
        thread::sleep(SAVE_EVERY);
    }
}
