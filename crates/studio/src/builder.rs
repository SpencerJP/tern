//! Unpacks imported wavetables and recordings for the page's audio thread, on a worker with its own
//! copy of this module. A large one takes a hundred milliseconds, and the audio thread has under
//! three for each block. They share no memory, so the result is copied over.

use std::cell::RefCell;

use tern_engine::{UserSample, UserTable};
use tern_session::Job;

/// Longest input: more than the longest table or recording, as base64, if it did not pack at all.
const LONGEST: usize = 1 << 22;

#[derive(Default)]
struct Builder {
    input: Vec<u8>,
    output: Vec<f32>,
}

thread_local! {
    static BUILDER: RefCell<Builder> = RefCell::default();
}

/// Makes room for a job, as `studio_job` gives it after the number, and says where to write it.
#[unsafe(no_mangle)]
pub extern "C" fn builder_input(len: usize) -> *mut u8 {
    BUILDER.with_borrow_mut(|builder| {
        builder.input.clear();
        builder.input.resize(len.min(LONGEST), 0);
        builder.input.as_mut_ptr()
    })
}

/// Does the job in the input. Returns how many floats there are at `builder_output`, or 0 if its
/// data is damaged.
#[unsafe(no_mangle)]
pub extern "C" fn builder_run() -> usize {
    BUILDER.with_borrow_mut(|builder| {
        let job = unpack(&builder.input);
        builder.output = job.and_then(|job| job.run().ok()).unwrap_or_default();
        builder.output.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn builder_output() -> *const f32 {
    BUILDER.with_borrow(|builder| builder.output.as_ptr())
}

/// Writes a job as bytes: a recording's channels or, for a table, 0; and then its data. The rest
/// makes no difference to the work.
pub(crate) fn pack(job: &Job, out: &mut Vec<u8>) {
    let (channels, data) = match job {
        Job::Table(table) => (0, &table.data),
        Job::Sample(sample) => (sample.channels, &sample.data),
    };
    out.push(channels);
    out.extend_from_slice(data.as_bytes());
}

fn unpack(bytes: &[u8]) -> Option<Job> {
    let (&channels, data) = bytes.split_first()?;
    let (name, data) = (String::new(), String::from_utf8_lossy(data).into_owned());
    Some(match channels {
        0 => Job::Table(UserTable { name, data }.into()),
        _ => {
            let rate = 1;
            let sample = UserSample {
                name,
                rate,
                channels,
                data,
            };
            Job::Sample(sample.into())
        }
    })
}

#[cfg(test)]
pub(crate) fn run(job: &[u8]) -> Vec<f32> {
    builder_input(job.len());
    BUILDER.with_borrow_mut(|builder| builder.input.copy_from_slice(job));
    builder_run();
    BUILDER.with_borrow(|builder| builder.output.clone())
}
