//! Unpacks imported wavetables and recordings for the page's audio thread, on a worker with its own
//! copy of this module. A large one takes a hundred milliseconds, and the audio thread has under
//! three for each block. They share no memory, so the result is copied over.

use std::cell::RefCell;

use tern_engine::{TableData, UserSample, UserTable};
use tern_session::Job;

/// Longest input: more than the longest table or recording, as base64, if it did not pack at all.
const LONGEST: usize = 1 << 22;

struct Builder {
    input: Vec<u8>,
    output: TableData,
}

thread_local! {
    static BUILDER: RefCell<Builder> = const {
        RefCell::new(Builder {
            input: Vec::new(),
            output: TableData::Whole(Vec::new()),
        })
    };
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

/// Does the job in the input. Returns how many bytes there are at `builder_output`, or 0 if its
/// data is damaged. A table comes in half the room it takes elsewhere, or a few large ones would be
/// too much for a phone.
#[unsafe(no_mangle)]
pub extern "C" fn builder_run() -> usize {
    BUILDER.with_borrow_mut(|builder| {
        let job = unpack(&builder.input);
        let table = matches!(job, Some(Job::Table(_)));
        let built = job.and_then(|job| job.run().ok());
        let built = built.unwrap_or(TableData::Whole(Vec::new()));
        builder.output = if table { built.halved() } else { built };
        match &builder.output {
            TableData::Whole(data) => data.len() * 4,
            TableData::Half(_, data) => data.len() * 2,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn builder_output() -> *const u8 {
    BUILDER.with_borrow(|builder| match &builder.output {
        TableData::Whole(data) => data.as_ptr().cast(),
        TableData::Half(_, data) => data.as_ptr().cast(),
    })
}

/// What a 1 in the output stands for, if it is 16-bit numbers, or 0 if it is 32-bit floats.
#[unsafe(no_mangle)]
pub extern "C" fn builder_scale() -> f32 {
    BUILDER.with_borrow(|builder| match &builder.output {
        TableData::Whole(_) => 0.0,
        TableData::Half(scale, _) => *scale,
    })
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
pub(crate) fn run(job: &[u8]) -> (Vec<u8>, f32) {
    builder_input(job.len());
    BUILDER.with_borrow_mut(|builder| builder.input.copy_from_slice(job));
    builder_run();
    let bytes = BUILDER.with_borrow(|builder| match &builder.output {
        TableData::Whole(data) => data.iter().flat_map(|v| v.to_le_bytes()).collect(),
        TableData::Half(_, data) => data.iter().flat_map(|v| v.to_le_bytes()).collect(),
    });
    (bytes, builder_scale())
}
