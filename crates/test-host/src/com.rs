//! The objects a host hands to a plugin.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

use vst3::{Class, Steinberg::Vst::*, Steinberg::*};

pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: the plugin passes a valid 128-character buffer.
        let name = unsafe { &mut *name };
        name.fill(0);
        for (to, from) in name.iter_mut().zip("Tern test host".encode_utf16()) {
            *to = from;
        }
        kResultOk
    }

    unsafe fn createInstance(&self, _: *mut TUID, _: *mut TUID, _: *mut *mut c_void) -> tresult {
        kNotImplemented
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    Begin(ParamID),
    Perform(ParamID, f64),
    End(ParamID),
}

/// Records what the plugin tells the host about its parameters.
#[derive(Default)]
pub struct Handler {
    pub edits: RefCell<Vec<Edit>>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.edits.borrow_mut().push(Edit::Begin(id));
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.edits.borrow_mut().push(Edit::Perform(id, value));
        kResultOk
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.edits.borrow_mut().push(Edit::End(id));
        kResultOk
    }

    unsafe fn restartComponent(&self, _: int32) -> tresult {
        kResultOk
    }
}

/// Plugin state in memory.
#[derive(Default)]
pub struct Stream {
    pub data: RefCell<Vec<u8>>,
    pub position: Cell<usize>,
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, bytes: int32, done: *mut int32) -> tresult {
        let data = self.data.borrow();
        let start = self.position.get().min(data.len());
        let count = (bytes.max(0) as usize).min(data.len() - start);
        // SAFETY: the plugin's buffer holds at least `bytes`, and `done` may be null.
        unsafe {
            std::ptr::copy_nonoverlapping(data[start..].as_ptr(), buffer.cast(), count);
            if !done.is_null() {
                *done = count as int32;
            }
        }
        self.position.set(start + count);
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, bytes: int32, done: *mut int32) -> tresult {
        // SAFETY: the plugin's buffer holds `bytes`, and `done` may be null.
        unsafe {
            let source = std::slice::from_raw_parts(buffer.cast::<u8>(), bytes.max(0) as usize);
            let mut data = self.data.borrow_mut();
            let start = self.position.get();
            let end = start + source.len();
            if data.len() < end {
                data.resize(end, 0);
            }
            data[start..end].copy_from_slice(source);
            self.position.set(end);
            if !done.is_null() {
                *done = bytes;
            }
        }
        kResultOk
    }

    unsafe fn seek(&self, offset: int64, mode: int32, result: *mut int64) -> tresult {
        // 0: from the start, 1: from here, 2: from the end.
        let base = match mode {
            0 => 0,
            1 => self.position.get() as int64,
            _ => self.data.borrow().len() as int64,
        };
        let target = (base + offset).max(0);
        self.position.set(target as usize);
        if !result.is_null() {
            // SAFETY: checked for null.
            unsafe { *result = target };
        }
        kResultOk
    }

    unsafe fn tell(&self, position: *mut int64) -> tresult {
        // SAFETY: the plugin passes a valid pointer.
        unsafe { *position = self.position.get() as int64 };
        kResultOk
    }
}

#[derive(Default)]
pub struct Events(pub Vec<Event>);

impl Class for Events {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for Events {
    unsafe fn getEventCount(&self) -> int32 {
        self.0.len() as int32
    }

    unsafe fn getEvent(&self, index: int32, event: *mut Event) -> tresult {
        match self.0.get(index as usize) {
            // SAFETY: the plugin passes a valid pointer.
            Some(found) => unsafe {
                *event = *found;
                kResultOk
            },
            None => kResultFalse,
        }
    }

    unsafe fn addEvent(&self, _: *mut Event) -> tresult {
        kResultFalse
    }
}

/// One automated value at the start of a block.
pub struct Queue {
    pub id: ParamID,
    pub value: f64,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id
    }

    unsafe fn getPointCount(&self) -> int32 {
        1
    }

    unsafe fn getPoint(&self, _: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        // SAFETY: the plugin passes valid pointers.
        unsafe {
            *offset = 0;
            *value = self.value;
        }
        kResultOk
    }

    unsafe fn addPoint(&self, _: int32, _: ParamValue, _: *mut int32) -> tresult {
        kResultFalse
    }
}

pub struct Changes(pub vst3::ComWrapper<Queue>);

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        1
    }

    unsafe fn getParameterData(&self, _: int32) -> *mut IParamValueQueue {
        let queue = self.0.as_com_ref::<IParamValueQueue>();
        queue.map_or(std::ptr::null_mut(), |q| q.as_ptr())
    }

    unsafe fn addParameterData(&self, _: *const ParamID, _: *mut int32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}
