//! Edits to a drum track's pads. There are few of them, so what is kept for undo is the whole list
//! before and after.

use super::{Change, Editor};
use crate::document::{Id, Instrument, Track};
use crate::pads::{Pad, PadSource, settle_pads};

const NO_PAD: &str = "there is no such pad";

/// The patch of a pad's synth and what it is called, if it has one.
fn synth(pad: &Pad) -> Option<(&String, &String)> {
    match &pad.source {
        PadSource::Tern { patch, preset, .. } => Some((patch, preset)),
        _ => None,
    }
}

fn on(pads: &[Pad], note: u8) -> Option<&Pad> {
    pads.iter().find(|p| p.note == note)
}

fn pads_of(track: &Track) -> Option<&[Pad]> {
    match &track.instrument {
        Instrument::Drums { pads } => Some(pads),
        _ => None,
    }
}

/// Puts `to` in place of `now`, which were `from` when the edit was made. A pad whose synth the edit
/// did not choose keeps what it plays now, as that is not the edit's to take back.
pub(super) fn put(now: &mut Vec<Pad>, from: &[Pad], to: &[Pad]) {
    let mut next = to.to_vec();
    for pad in &mut next {
        let was = on(from, pad.note).and_then(synth);
        if was.is_none() || was != synth(pad) {
            continue;
        }
        let Some((patch, preset)) = on(now, pad.note).and_then(synth) else {
            continue;
        };
        if let PadSource::Tern {
            patch: to_patch,
            preset: to_preset,
            ..
        } = &mut pad.source
        {
            to_patch.clone_from(patch);
            to_preset.clone_from(preset);
        }
    }
    *now = next;
}

impl Editor {
    fn drum_pads(&self, track: Id) -> Result<&[Pad], String> {
        let track = &self.song.tracks[self.place(track)?];
        pads_of(track).ok_or_else(|| "that is not a drum track".into())
    }

    fn change_pads(&self, track: Id, mut to: Vec<Pad>) -> Result<Change, String> {
        let from = self.drum_pads(track)?.to_vec();
        settle_pads(&mut to)?;
        Ok(Change::Pads { track, from, to })
    }

    pub(super) fn add_pad(&self, track: Id, pad: Pad) -> Result<Change, String> {
        let mut to = self.drum_pads(track)?.to_vec();
        to.push(pad);
        self.change_pads(track, to)
    }

    pub(super) fn remove_pad(&self, track: Id, note: u8) -> Result<Change, String> {
        let mut to = self.drum_pads(track)?.to_vec();
        on(&to, note).ok_or(NO_PAD)?;
        to.retain(|p| p.note != note);
        self.change_pads(track, to)
    }

    pub(super) fn set_pad(&self, track: Id, note: u8, pad: Pad) -> Result<Change, String> {
        let mut to = self.drum_pads(track)?.to_vec();
        let at = to.iter().position(|p| p.note == note).ok_or(NO_PAD)?;
        to[at] = pad;
        self.change_pads(track, to)
    }

    pub(super) fn set_kit(&self, track: Id, pads: Vec<Pad>) -> Result<Change, String> {
        self.change_pads(track, pads)
    }

    /// Every list of a track's pads that there is: the song's, and those that undo or redo would
    /// bring back. The song's comes first, and then the latest.
    fn kept_pads(&mut self, track: Id) -> impl Iterator<Item = &mut Vec<Pad>> {
        let song = self.song.tracks.iter_mut().filter(move |t| t.id == track);
        let song = song.filter_map(|t| match &mut t.instrument {
            Instrument::Drums { pads } => Some(pads),
            _ => None,
        });
        let steps = self
            .done
            .iter_mut()
            .rev()
            .chain(self.undone.iter_mut().rev());
        let kept = steps.flat_map(move |step| match &mut step.change {
            Change::Pads {
                track: of,
                from,
                to,
            } if *of == track => [Some(to), Some(from)],
            Change::Added { track: t, .. } | Change::Removed { track: t, .. } if t.id == track => {
                match &mut t.instrument {
                    Instrument::Drums { pads } => [Some(pads), None],
                    _ => [None, None],
                }
            }
            _ => [None, None],
        });
        song.chain(kept.flatten())
    }

    /// Changes what a pad's synth plays, also where undo or redo would bring the pad back with the
    /// same patch.
    pub(super) fn set_pad_synth(
        &mut self,
        track: Id,
        note: u8,
        set: impl Fn(&mut String, &mut String),
    ) -> Result<(), String> {
        // A pad that has gone is known by the last that was kept of it.
        let last = self.kept_pads(track).find_map(|pads| {
            let pad = on(pads, note)?;
            Some(synth(pad).map(|(patch, _)| patch.clone()))
        });
        let old = last.flatten().ok_or("there is no such synth")?;
        for pads in self.kept_pads(track) {
            for pad in pads.iter_mut().filter(|p| p.note == note) {
                if let PadSource::Tern { patch, preset, .. } = &mut pad.source
                    && *patch == old
                {
                    set(patch, preset);
                }
            }
        }
        Ok(())
    }
}
