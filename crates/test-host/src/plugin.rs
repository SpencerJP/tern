//! Loading the DLL and driving one instance of it.

use std::{ffi::c_void, path::Path};

use vst3::{
    ComPtr, ComWrapper, Interface,
    Steinberg::{Vst::*, *},
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
    core::{HSTRING, PCSTR},
};

use crate::com::{Changes, Events, Handler, HostApp, Queue, Stream};

pub const RATE: f64 = 48_000.0;
pub const BLOCK: usize = 512;

pub type Result<T = ()> = std::result::Result<T, String>;

fn ok(result: tresult, what: &str) -> Result {
    if result == kResultOk {
        Ok(())
    } else {
        Err(format!("{what} returned {result}"))
    }
}

pub struct Library {
    module: HMODULE,
    factory: ComPtr<IPluginFactory>,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        // SAFETY: we load a VST3 and call its two documented entry points.
        unsafe {
            let module = LoadLibraryW(&HSTRING::from(path.as_os_str()))
                .map_err(|e| format!("could not load {}: {e}", path.display()))?;
            if let Some(init) = GetProcAddress(module, PCSTR(c"InitDll".as_ptr().cast())) {
                let init: extern "system" fn() -> bool = std::mem::transmute(init);
                init();
            }
            let get = GetProcAddress(module, PCSTR(c"GetPluginFactory".as_ptr().cast()))
                .ok_or("no GetPluginFactory export")?;
            let get: extern "system" fn() -> *mut IPluginFactory = std::mem::transmute(get);
            let factory = ComPtr::from_raw(get()).ok_or("the factory is null")?;
            Ok(Self { module, factory })
        }
    }

    /// Like a host unloading the plugin. A thread left running would now crash us.
    pub fn unload(self) -> Result {
        let Self { module, factory } = self;
        drop(factory);
        // SAFETY: every object from this module has been released by the caller.
        unsafe {
            if let Some(exit) = GetProcAddress(module, PCSTR(c"ExitDll".as_ptr().cast())) {
                let exit: extern "system" fn() -> bool = std::mem::transmute(exit);
                exit();
            }
            FreeLibrary(module).map_err(|e| e.to_string())
        }
    }

    pub fn instantiate(&self) -> Result<Instance> {
        // SAFETY: plain VST3 calls with valid pointers, on the thread that loaded the plugin.
        unsafe {
            let mut info: PClassInfo = std::mem::zeroed();
            ok(self.factory.getClassInfo(0, &mut info), "getClassInfo")?;
            let mut object: *mut c_void = std::ptr::null_mut();
            let created = self.factory.createInstance(
                info.cid.as_ptr(),
                IComponent::IID.as_ptr().cast(),
                &mut object,
            );
            ok(created, "createInstance")?;
            let component = ComPtr::<IComponent>::from_raw(object.cast()).ok_or("no component")?;
            let host = ComWrapper::new(HostApp);
            let host = host.to_com_ptr::<IHostApplication>().ok_or("no host")?;
            ok(component.initialize(host.as_ptr().cast()), "initialize")?;
            let controller = component.cast::<IEditController>().ok_or("no controller")?;
            let processor = component.cast::<IAudioProcessor>().ok_or("no processor")?;
            let handler = ComWrapper::new(Handler::default());
            let handler_ptr = handler
                .to_com_ptr::<IComponentHandler>()
                .ok_or("no handler")?;
            ok(
                controller.setComponentHandler(handler_ptr.as_ptr()),
                "setComponentHandler",
            )?;
            Ok(Instance {
                component,
                controller,
                processor,
                handler,
            })
        }
    }
}

pub struct Instance {
    component: ComPtr<IComponent>,
    pub controller: ComPtr<IEditController>,
    pub processor: ComPtr<IAudioProcessor>,
    pub handler: ComWrapper<Handler>,
}

impl Instance {
    pub fn activate(&self) -> Result {
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: BLOCK as int32,
            sampleRate: RATE,
        };
        let audio = MediaTypes_::kAudio as MediaType;
        let event = MediaTypes_::kEvent as MediaType;
        let input = BusDirections_::kInput as BusDirection;
        let output = BusDirections_::kOutput as BusDirection;
        // SAFETY: the standard activation sequence.
        unsafe {
            ok(
                self.processor.setupProcessing(&mut setup),
                "setupProcessing",
            )?;
            ok(
                self.component.activateBus(audio, output, 0, 1),
                "activate audio",
            )?;
            ok(
                self.component.activateBus(event, input, 0, 1),
                "activate MIDI",
            )?;
            ok(self.component.setActive(1), "setActive")?;
            self.processor.setProcessing(1);
        }
        Ok(())
    }

    /// Titles and IDs of all parameters.
    pub fn params(&self) -> Vec<(ParamID, String)> {
        // SAFETY: indices are within the count.
        unsafe {
            (0..self.controller.getParameterCount())
                .filter_map(|i| {
                    let mut info: ParameterInfo = std::mem::zeroed();
                    let found = self.controller.getParameterInfo(i, &mut info) == kResultOk;
                    let end = info.title.iter().position(|c| *c == 0).unwrap_or(128);
                    found.then(|| (info.id, String::from_utf16_lossy(&info.title[..end])))
                })
                .collect()
        }
    }

    /// A parameter's position, 0 to 1.
    pub fn value(&self, id: ParamID) -> f64 {
        // SAFETY: asking about an unknown ID is allowed.
        unsafe { self.controller.getParamNormalized(id) }
    }

    /// The plugin's own text for a value, such as "1134 Hz".
    pub fn shown(&self, id: ParamID, value: f64) -> String {
        let mut text: String128 = [0; 128];
        // SAFETY: the buffer is the size the call expects.
        unsafe {
            if self.controller.getParamStringByValue(id, value, &mut text) != kResultOk {
                return String::new();
            }
        }
        let end = text.iter().position(|c| *c == 0).unwrap_or(128);
        String::from_utf16_lossy(&text[..end])
    }

    pub fn save(&self) -> Result<Vec<u8>> {
        let stream = ComWrapper::new(Stream::default());
        let pointer = stream.to_com_ptr::<IBStream>().ok_or("no stream")?;
        // SAFETY: the stream outlives the call.
        ok(
            unsafe { self.component.getState(pointer.as_ptr()) },
            "getState",
        )?;
        Ok(stream.data.borrow().clone())
    }

    pub fn restore(&self, data: &[u8]) -> Result {
        let stream = ComWrapper::new(Stream::default());
        *stream.data.borrow_mut() = data.to_vec();
        let pointer = stream.to_com_ptr::<IBStream>().ok_or("no stream")?;
        // SAFETY: the stream outlives the call.
        ok(
            unsafe { self.component.setState(pointer.as_ptr()) },
            "setState",
        )
    }

    pub fn terminate(self) -> Result {
        // SAFETY: the standard shutdown sequence; the pointers are released on drop.
        unsafe {
            self.processor.setProcessing(0);
            self.component.setActive(0);
            self.controller.setComponentHandler(std::ptr::null_mut());
            ok(self.component.terminate(), "terminate")
        }
    }
}

/// Renders one block. Returns the left channel.
///
/// # Safety
/// `processor` must be an activated processor, and no other thread may be processing with it.
pub unsafe fn render(
    processor: &ComPtr<IAudioProcessor>,
    events: Vec<Event>,
    automation: Option<(ParamID, f64)>,
) -> Result<Vec<f32>> {
    let (mut left, mut right) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut channels = [left.as_mut_ptr(), right.as_mut_ptr()];
    let mut bus = AudioBusBuffers {
        numChannels: 2,
        silenceFlags: 0,
        __field0: AudioBusBuffers__type0 {
            channelBuffers32: channels.as_mut_ptr(),
        },
    };
    let events = ComWrapper::new(Events(events));
    let events = events.to_com_ptr::<IEventList>().ok_or("no events")?;
    let changes = automation
        .map(|(id, value)| ComWrapper::new(Changes(ComWrapper::new(Queue { id, value }))));
    let changes = changes.and_then(|c| c.to_com_ptr::<IParameterChanges>());
    // SAFETY: zero is a valid value for every field, and every pointer set below outlives the call.
    unsafe {
        let mut data: ProcessData = std::mem::zeroed();
        data.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as int32;
        data.numSamples = BLOCK as int32;
        data.numOutputs = 1;
        data.outputs = &mut bus;
        data.inputEvents = events.as_ptr();
        data.inputParameterChanges = changes
            .as_ref()
            .map_or(std::ptr::null_mut(), |c| c.as_ptr());
        ok(processor.process(&mut data), "process")?;
    }
    Ok(left)
}

pub fn note_on(offset: i32, pitch: i16) -> Event {
    // SAFETY: zero is valid for every field of an event.
    let mut event: Event = unsafe { std::mem::zeroed() };
    event.sampleOffset = offset;
    event.r#type = Event_::EventTypes_::kNoteOnEvent as u16;
    event.__field0.noteOn = NoteOnEvent {
        channel: 0,
        pitch,
        tuning: 0.0,
        velocity: 1.0,
        length: 0,
        noteId: -1,
    };
    event
}

pub fn note_off(offset: i32, pitch: i16) -> Event {
    // SAFETY: zero is valid for every field of an event.
    let mut event: Event = unsafe { std::mem::zeroed() };
    event.sampleOffset = offset;
    event.r#type = Event_::EventTypes_::kNoteOffEvent as u16;
    event.__field0.noteOff = NoteOffEvent {
        channel: 0,
        pitch,
        velocity: 0.0,
        noteId: -1,
        tuning: 0.0,
    };
    event
}
