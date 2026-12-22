//! Connects the control server to the host's parameters.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
    },
};

use nice_plug::prelude::*;
use nice_plug_core::context::gui::GuiContext;
use tern_control::param_info;
use tern_control::{Server, Target};
use tern_engine::{UserTable, layout};
use tern_protocol::{InstanceInfo, ParamInfo};

use crate::{Tern, params::ShellParams, product};

/// A parameter edit to announce to the host. Runs on the host's main thread.
#[derive(Debug, Clone, Copy)]
pub enum HostEdit {
    Begin(usize),
    Set(usize, f32),
    End(usize),
}

/// nice-plug only hands out a `GuiContext` when the window opens. We keep the latest one, so
/// edits still reach the host after the window closes.
pub type ContextSlot = Arc<Mutex<Option<GuiContext>>>;

/// A poisoned lock only means another thread panicked; the data here is still usable.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn apply(edit: HostEdit, params: &ShellParams, slot: &ContextSlot) {
    let context = lock(slot).clone();
    // SAFETY: the pointers come from the parameters registered with nice-plug, and this runs on
    // the main thread.
    unsafe {
        match (context, edit) {
            (Some(c), HostEdit::Begin(i)) => c.raw_begin_set_parameter(params.get(i).as_ptr()),
            (Some(c), HostEdit::Set(i, v)) => {
                c.raw_set_parameter_normalized(params.get(i).as_ptr(), v);
            }
            (Some(c), HostEdit::End(i)) => c.raw_end_set_parameter(params.get(i).as_ptr()),
            // The window was never opened: change the sound, but the host is not told.
            (None, HostEdit::Set(i, v)) => params.get(i).set_unseen(v),
            (None, _) => {}
        }
    }
}

struct Remote {
    params: Arc<ShellParams>,
    executor: AsyncExecutor<Tern>,
    context: ContextSlot,
    gestures: Mutex<HashSet<usize>>,
}

impl Remote {
    fn index(&self, id: &str) -> Result<usize, String> {
        let missing = || format!("unknown param \"{id}\"");
        self.params.index_of(id).ok_or_else(missing)
    }
}

impl Target for Remote {
    fn params(&self) -> Vec<ParamInfo> {
        self.params
            .iter()
            .enumerate()
            .map(|(i, (id, p))| {
                if let Some(param) = layout().params.get(i) {
                    return param_info(param, p.value());
                }
                // Only the stress build has parameters the engine does not know.
                ParamInfo {
                    id: id.to_owned(),
                    name: p.name().to_owned(),
                    min: 0.0,
                    max: 1.0,
                    default: p.default_value(),
                    unit: String::new(),
                    value: p.value(),
                    choices: Vec::new(),
                    skew: 1.0,
                    step: 0.0,
                }
            })
            .collect()
    }

    fn value(&self, id: &str) -> Option<f32> {
        let index = self.params.index_of(id)?;
        Some(self.params.get(index).value())
    }

    fn set(&self, id: &str, value: f32) -> Result<Option<String>, String> {
        let index = self.index(id)?;
        let param = self.params.get(index);
        let (min, max) = (param.plain(0.0), param.plain(1.0));
        if !(min..=max).contains(&value) {
            return Err(format!("{id} must be between {min} and {max}"));
        }
        let normalized = param.normalized(value);
        let in_gesture = lock(&self.gestures).contains(&index);
        if !in_gesture {
            self.executor.execute_gui(HostEdit::Begin(index));
        }
        self.executor.execute_gui(HostEdit::Set(index, normalized));
        if !in_gesture {
            self.executor.execute_gui(HostEdit::End(index));
        }
        let unseen = lock(&self.context).is_none();
        let note = "the host was not told about this change; open the Tern window once to fix that";
        Ok(unseen.then(|| note.to_owned()))
    }

    fn gesture(&self, id: &str, begin: bool) -> Result<(), String> {
        let index = self.index(id)?;
        let mut gestures = lock(&self.gestures);
        if begin && gestures.insert(index) {
            self.executor.execute_gui(HostEdit::Begin(index));
        } else if !begin && gestures.remove(&index) {
            self.executor.execute_gui(HostEdit::End(index));
        }
        Ok(())
    }

    fn patch_name(&self) -> String {
        self.params.patch_name()
    }

    fn rename(&self, name: &str) {
        self.params.rename(name);
    }

    // Live does not know about this, so it does not mark the set as changed.
    fn load_table(&self, osc: usize, table: Option<UserTable>) -> Result<(), String> {
        self.params.tables.load(osc, table)
    }
}

/// Starts the server on first use, so that a host merely scanning plugins opens no port.
pub struct LazyServer {
    remote: Arc<Remote>,
    server: Mutex<Option<Server>>,
}

impl LazyServer {
    pub fn new(
        params: Arc<ShellParams>,
        executor: AsyncExecutor<Tern>,
        context: ContextSlot,
    ) -> Self {
        let gestures = Mutex::default();
        let remote = Arc::new(Remote {
            params,
            executor,
            context,
            gestures,
        });
        Self {
            remote,
            server: Mutex::new(None),
        }
    }

    /// The server's address, or `None` if it could not start. The synth works without it.
    pub fn url(&self) -> Option<String> {
        let mut server = lock(&self.server);
        if server.is_none() {
            *server = Server::start(instance_info(), self.remote.clone()).ok();
        }
        server.as_ref().map(Server::url)
    }
}

fn instance_info() -> InstanceInfo {
    static COUNTER: AtomicU32 = AtomicU32::new(1);
    let number = COUNTER.fetch_add(1, Ordering::Relaxed);
    InstanceInfo {
        id: format!("{}-{number}", std::process::id()),
        product: product::NAME.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        branch: product::BRANCH.into(),
        commit: product::COMMIT.into(),
        worktree: product::WORKTREE.into(),
    }
}
