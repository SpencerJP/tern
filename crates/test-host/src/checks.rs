//! The checks, in order. Each prints its name before it runs, so a crash shows where.

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use tern_control::{Client, InstanceFile, list_instances};
use tern_protocol::{Command, ServerMessage};
use vst3::{
    ComPtr,
    Steinberg::{Vst::*, *},
};

use crate::{
    com::Edit,
    plugin::{BLOCK, Instance, Library, Result, note_off, note_on, render},
    window::{self, HostWindow, pump_for, pumping, wait_until},
};

const GAIN: &str = "master.gain";
const CYCLES: usize = 20;

pub fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(dll) = args.next().map(PathBuf::from) else {
        eprintln!("usage: tern-test-host <plugin.dll> [--stress] [--hmr <a .css file of the UI>]");
        return ExitCode::from(2);
    };
    let (mut stress, mut hmr) = (false, None);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--stress") => stress = true,
            Some("--hmr") => hmr = args.next().map(PathBuf::from),
            _ => {}
        }
    }
    match run(&dll, stress, hmr.as_deref()) {
        Ok(()) => {
            println!("host test passed");
            ExitCode::SUCCESS
        }
        Err(message) => {
            println!("FAILED\n  {message}");
            ExitCode::from(1)
        }
    }
}

fn step<T>(name: &str, check: impl FnOnce() -> Result<T>) -> Result<T> {
    print!("  {name} ... ");
    let _ = std::io::stdout().flush();
    let value = check()?;
    println!("ok");
    Ok(value)
}

fn ensure(condition: bool, message: impl FnOnce() -> String) -> Result {
    if condition { Ok(()) } else { Err(message()) }
}

/// A home folder of our own, so the test sees neither real instances nor Live's browser data.
fn isolate() -> Result<PathBuf> {
    let home = std::env::temp_dir().join(format!("tern-test-host-{}", std::process::id()));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    // SAFETY: no other thread exists yet.
    unsafe { std::env::set_var("USERPROFILE", &home) };
    Ok(home)
}

fn run(dll: &Path, stress: bool, hmr: Option<&Path>) -> Result {
    let home = isolate()?;
    let library = step("loads", || Library::load(dll))?;
    let gain = step("parameters", || check_params(&library, stress))?;
    step("plays on the exact sample", || check_audio(&library))?;
    step("saves and restores state", || check_state(&library, gain))?;
    step("releases cleanly", check_no_instances)?;
    step("ten instances at once", || check_many(&library))?;

    let instance = library.instantiate()?;
    // Hosts create the window object early; the plugin prepares its server then.
    instance.activate()?;
    let server = step("starts a control server", find_instance)?;
    step("CLI edit, window never opened", || {
        check_closed_edit(&instance, &server, gain, false)
    })?;
    step("window opens and the page connects", || {
        let open = Window::open(&instance)?;
        check_edit_reaches_host(&instance, &server, gain, &open)?;
        step_inside("keyboard", || check_keyboard(&open))?;
        step_inside("resize", || open.check_resize())?;
        if let Some(file) = hmr {
            step_inside("hot reload", || check_hot_reload(&open, file))?;
        }
        open.close()
    })?;
    step("CLI edit, window closed again", || {
        check_closed_edit(&instance, &server, gain, true)
    })?;
    step(
        &format!("{CYCLES} open/close cycles with automation and CLI edits"),
        || check_cycles(&instance, &server, gain),
    )?;
    step("unloads without crashing", || {
        instance.terminate()?;
        check_no_instances()?;
        library.unload()?;
        pump_for(Duration::from_millis(500));
        Ok(())
    })?;
    // The browser may still hold files for a moment; leftovers in %TEMP% are harmless.
    pump_for(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(home);
    Ok(())
}

fn step_inside(name: &str, check: impl FnOnce() -> Result) -> Result {
    check().map_err(|e| format!("{name}: {e}"))
}

fn check_params(library: &Library, stress: bool) -> Result<ParamID> {
    let instance = library.instantiate()?;
    let params = instance.params();
    let extra = if stress {
        tern_engine::params::STRESS_PARAM_COUNT
    } else {
        0
    };
    let wanted = tern_engine::layout().params.len() + extra;
    // To receive controllers such as the mod wheel, the wrapper adds hidden parameters for them.
    let shown = params
        .iter()
        .filter(|p| !p.1.starts_with("MIDI Ch. "))
        .count();
    ensure(shown == wanted, || {
        format!("expected {wanted} parameters, found {shown}")
    })?;
    ensure(shown < params.len(), || "no MIDI controller inputs".into())?;
    let mut ids: Vec<_> = params.iter().map(|p| p.0).collect();
    ids.sort_unstable();
    ids.dedup();
    ensure(ids.len() == params.len(), || {
        "two parameters share an ID".into()
    })?;
    let gain = params
        .iter()
        .find(|p| p.1 == "Master Gain")
        .ok_or("no Master Gain")?
        .0;
    instance.terminate()?;
    Ok(gain)
}

fn check_audio(library: &Library) -> Result {
    const START: usize = 100;
    let instance = library.instantiate()?;
    instance.activate()?;
    // SAFETY: activated, and only this thread processes.
    unsafe {
        let block = render(&instance.processor, vec![note_on(START as i32, 69)], None)?;
        let first = block.iter().position(|s| *s != 0.0);
        ensure(first == Some(START), || {
            format!("note at sample {START}, first sound at {first:?}")
        })?;
        render(&instance.processor, vec![note_off(0, 69)], None)?;
        for _ in 0..8 {
            render(&instance.processor, Vec::new(), None)?;
        }
        let tail = render(&instance.processor, Vec::new(), None)?;
        ensure(tail.iter().all(|s| *s == 0.0), || {
            "the note did not stop".into()
        })?;
    }
    // SAFETY: a plain query.
    let latency = unsafe { instance.processor.getLatencySamples() };
    ensure(latency == 0, || {
        format!("reports {latency} samples of latency")
    })?;
    instance.terminate()
}

fn check_state(library: &Library, gain: ParamID) -> Result {
    let first = library.instantiate()?;
    // SAFETY: a valid parameter ID.
    unsafe { first.controller.setParamNormalized(gain, 0.25) };
    // Activated only now: afterwards, values are expected to arrive through the audio callback.
    first.activate()?;
    let name = "Saved name".to_owned();
    let rename = Command::Rename { name: name.clone() };
    send(&find_instance()?, vec![rename])?;
    let state = first.save()?;
    first.terminate()?;

    let second = library.instantiate()?;
    second.restore(&state)?;
    // SAFETY: a valid parameter ID.
    let value = unsafe { second.controller.getParamNormalized(gain) };
    ensure((value - 0.25).abs() < 1e-4, || {
        format!("saved 0.25, restored {value}")
    })?;
    second.activate()?;
    let replies = send(&find_instance()?, vec![Command::Describe])?;
    let restored =
        matches!(&replies[..], [ServerMessage::Described { patch, .. }] if *patch == name);
    ensure(restored, || {
        format!("saved the name {name}, got {replies:?}")
    })?;
    second.terminate()
}

/// A Live set with many tracks: each instance has its own server and plays on its own.
fn check_many(library: &Library) -> Result {
    const COUNT: usize = 10;
    let instances: Vec<_> = (0..COUNT)
        .map(|_| {
            let instance = library.instantiate()?;
            instance.activate()?;
            Ok(instance)
        })
        .collect::<Result<_>>()?;
    wait_until("ten control servers", || list_instances().len() == COUNT)?;
    for (i, instance) in instances.iter().enumerate() {
        // SAFETY: activated, and only this thread processes.
        let block = unsafe { render(&instance.processor, vec![note_on(0, 60 + i as i16)], None)? };
        ensure(block.iter().any(|s| *s != 0.0), || {
            format!("instance {i} is silent")
        })?;
    }
    for instance in instances {
        instance.terminate()?;
    }
    check_no_instances()
}

fn check_no_instances() -> Result {
    wait_until("the server to stop", || list_instances().is_empty())
}

fn find_instance() -> Result<InstanceFile> {
    let mut found = None;
    wait_until("the instance file", || {
        found = list_instances().pop();
        found.is_some()
    })?;
    Ok(found.expect("just checked"))
}

/// Sends commands from another thread, like the CLI does.
fn send(server: &InstanceFile, commands: Vec<Command>) -> Result<Vec<ServerMessage>> {
    pumping(|| {
        let mut client = Client::connect(server)?;
        commands.into_iter().map(|c| client.request(c)).collect()
    })
}

fn set_gain(value: f32) -> Command {
    Command::Set {
        id: GAIN.into(),
        value,
    }
}

/// Waits for the edit to reach the host, then does what a host does next: while audio is running,
/// the new value comes back to the plugin through the audio callback.
fn gain_is_told(instance: &Instance, gain: ParamID) -> Result {
    let mut performed = 0.0;
    wait_until("begin, perform and end at the host", || {
        let edits = instance.handler.edits.borrow();
        match edits.as_slice() {
            [Edit::Begin(a), Edit::Perform(b, value), Edit::End(c)]
                if [a, b, c] == [&gain, &gain, &gain] =>
            {
                performed = *value;
                true
            }
            _ => false,
        }
    })?;
    // SAFETY: activated, and no other thread is processing during these checks.
    unsafe { render(&instance.processor, Vec::new(), Some((gain, performed)))? };
    Ok(())
}

fn check_closed_edit(
    instance: &Instance,
    server: &InstanceFile,
    gain: ParamID,
    host_is_told: bool,
) -> Result {
    instance.handler.edits.borrow_mut().clear();
    let target = if host_is_told { -18.0 } else { -12.0 };
    let replies = send(server, vec![set_gain(target)])?;
    let warned = matches!(&replies[..], [ServerMessage::Ok { note: Some(_), .. }]);
    ensure(warned != host_is_told, || {
        format!("unexpected reply {replies:?}")
    })?;
    if host_is_told {
        gain_is_told(instance, gain)?;
    } else {
        pump_for(Duration::from_millis(100));
        ensure(instance.handler.edits.borrow().is_empty(), || {
            "the host was told after all: update docs/m0-findings.md".into()
        })?;
    }
    // The range is -60..6 dB.
    let wanted = f64::from(target + 60.0) / 66.0;
    wait_until("the value to change", || {
        // SAFETY: a valid parameter ID.
        let value = unsafe { instance.controller.getParamNormalized(gain) };
        (value - wanted).abs() < 1e-4
    })
}

fn check_edit_reaches_host(
    instance: &Instance,
    server: &InstanceFile,
    gain: ParamID,
    open: &Window,
) -> Result {
    instance.handler.edits.borrow_mut().clear();
    send(server, vec![set_gain(-3.0)])?;
    gain_is_told(instance, gain)?;
    // Master Gain is behind the Master button on the first page.
    let shows = "([...document.querySelectorAll('.slots button')] \
        .find((b) => b.textContent === 'Master')?.click(), \
        document.querySelector('[aria-label=\"Master Gain\"] output') \
        ?.textContent.startsWith('-3.0'))";
    open.wait_for_page("the knob to show -3.0 dB", shows)
}

const CONNECTED: &str = "document.querySelector('[role=status]')?.textContent === 'Connected' \
    && document.querySelector('[role=slider]') !== null";

const PRESS_SPACE: &str = "for (const type of ['keydown', 'keyup']) document.activeElement\
    .dispatchEvent(new KeyboardEvent(type, { key: ' ', keyCode: 32, bubbles: true }))";

/// Which keys the page hands back to the host. Real typing still has to be tried in Live.
fn check_keyboard(open: &Window) -> Result {
    open.wait_for_page(
        "the text field to take focus",
        "if (!document.querySelector('.save input')) \
             document.querySelector('[aria-label=\"Save preset\"]').click(); \
         document.querySelector('.save input')?.focus(); \
         document.activeElement.tagName === 'INPUT'",
    )?;
    window::take_space();
    open.host.eval(PRESS_SPACE)?;
    pump_for(Duration::from_millis(300));
    ensure(!window::take_space(), || {
        "Space in a text field also reached the host".into()
    })?;

    open.host.eval("document.activeElement.blur()")?;
    open.host.eval(PRESS_SPACE)?;
    wait_until("Space to reach the host", window::take_space)
}

/// For a `Tern Dev` build with the Vite server running: a style edit must reach the open window
/// without the page reloading. The file is put back afterwards.
fn check_hot_reload(open: &Window, file: &Path) -> Result {
    let original = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    open.host.eval("window.__probe = 1")?;
    let edited = format!("{original}\n:root {{ --hmr-probe: on; }}\n");
    std::fs::write(file, edited).map_err(|e| e.to_string())?;
    let result = open.wait_for_page(
        "the edited style to arrive",
        "window.__probe === 1 && getComputedStyle(document.documentElement)\
         .getPropertyValue('--hmr-probe').trim() === 'on'",
    );
    std::fs::write(file, original).map_err(|e| e.to_string())?;
    result
}

/// An open plugin window inside a host window.
struct Window {
    view: ComPtr<IPlugView>,
    host: HostWindow,
    frame: vst3::ComWrapper<window::Frame>,
}

impl Window {
    fn attach(instance: &Instance) -> Result<Self> {
        // SAFETY: the standard sequence for showing a plugin view; all pointers stay valid.
        unsafe {
            let view = instance.controller.createView(ViewType::kEditor);
            let view = ComPtr::from_raw(view).ok_or("no view")?;
            let mut size = ViewRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            view.getSize(&mut size);
            let host = HostWindow::new(size.right, size.bottom)?;
            let frame = window::frame();
            let pointer = frame.to_com_ptr::<IPlugFrame>().ok_or("no frame")?;
            view.setFrame(pointer.as_ptr());
            let attached = view.attached(host.0.0, kPlatformTypeHWND);
            ensure(attached == kResultOk, || format!("attach gave {attached}"))?;
            Ok(Self { view, host, frame })
        }
    }

    fn open(instance: &Instance) -> Result<Self> {
        let window = Self::attach(instance)?;
        window.wait_for_page("the page to connect", CONNECTED)?;
        Ok(window)
    }

    fn wait_for_page(&self, what: &str, expression: &str) -> Result {
        let mut last = Ok(String::new());
        wait_until(what, || {
            last = self.host.eval(expression);
            last.as_deref() == Ok("true")
        })
        .map_err(|e| format!("{e} (last answer: {last:?})"))
    }

    fn check_resize(&self) -> Result {
        let fits = |width: i32| {
            format!("Math.abs(Math.round(innerWidth * devicePixelRatio) - {width}) <= 2")
        };
        // The host resizes the window.
        let (width, height) = (1100, 700);
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        self.host.resize(width, height);
        // SAFETY: the view is attached.
        unsafe { self.view.onSize(&mut rect) };
        wait_until("the child window to resize", || {
            self.host.child_size() == Some((width, height))
        })?;
        self.wait_for_page("the page to resize", &fits(width))?;

        // The page asks for a new size.
        self.host.eval(
            "[...document.querySelectorAll('button')]\
             .find(b => b.textContent === 'Normal').click()",
        )?;
        wait_until("a resize request", || self.frame.requested.get().is_some())?;
        let (width, height) = self.frame.requested.get().expect("just checked");
        self.host.resize(width, height);
        wait_until("the child window to follow", || {
            self.host.child_size() == Some((width, height))
        })?;
        self.wait_for_page("the page to follow", &fits(width))
    }

    fn detach(&self) {
        // SAFETY: the view is attached; the frame outlives this call.
        unsafe {
            self.view.setFrame(std::ptr::null_mut());
            self.view.removed();
        }
    }

    fn close(self) -> Result {
        self.detach();
        wait_until("the plugin window to close", || {
            self.host.child_size().is_none()
        })
    }
}

/// The riskiest moment for a plugin window: values changing while it opens and closes.
fn check_cycles(instance: &Instance, server: &InstanceFile, gain: ParamID) -> Result {
    struct Shared<'a>(&'a ComPtr<IAudioProcessor>);
    // SAFETY: VST3 requires `process` to be callable from the audio thread.
    unsafe impl Send for Shared<'_> {}

    let stop = AtomicBool::new(false);
    let audio = Shared(&instance.processor);
    thread::scope(|scope| {
        let stop = &stop;
        let automation = scope.spawn(move || -> Result {
            let audio = audio;
            let mut block = 0usize;
            while !stop.load(Ordering::Relaxed) {
                let value = (block % 100) as f64 / 100.0;
                // SAFETY: activated, and only this thread processes.
                unsafe { render(audio.0, Vec::new(), Some((gain, value)))? };
                block += 1;
                thread::sleep(Duration::from_secs_f64(BLOCK as f64 / 48_000.0));
            }
            Ok(())
        });
        let commands = scope.spawn(move || -> Result {
            let mut client = Client::connect(server)?;
            let mut step = 0;
            while !stop.load(Ordering::Relaxed) {
                step = (step + 1) % 60;
                client.request(set_gain(-(step as f32)))?;
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        });

        let mut result = Ok(());
        for cycle in 0..CYCLES {
            result = Window::open(instance)
                .and_then(Window::close)
                .map_err(|e| format!("cycle {}: {e}", cycle + 1));
            if result.is_err() {
                break;
            }
            // Also close before the browser has finished starting.
            result = Window::attach(instance).map(|w| {
                pump_for(Duration::from_millis(cycle as u64 * 3));
                w.detach();
            });
            if result.is_err() {
                break;
            }
        }
        stop.store(true, Ordering::Relaxed);
        while !(automation.is_finished() && commands.is_finished()) {
            window::pump();
        }
        result?;
        automation.join().expect("audio thread panicked")?;
        commands.join().expect("command thread panicked")
    })
}
