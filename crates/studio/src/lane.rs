//! Automation as the audio thread has it. Where a lane is at some moment follows from the song's
//! position alone, so it is the same wherever playing began.

use tern_engine::{Range, layout};
use tern_song::{Id, Point, QUIETEST, Target as Named};

/// Samples from one look at the lanes to the next. In between, values move in a straight line.
pub const STEP: u32 = 32;
/// How long a jump takes, so that it does not click.
const JUMP_SECONDS: f64 = 0.005;

/// What a lane moves. A parameter is known by its place in the synth's `layout`, or in its effect's own
/// list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Volume,
    Pan,
    Param(usize),
    Effect(Id, usize),
}

/// The volume at a place on its slider's travel, in dB.
pub fn volume_at(place: f32) -> f32 {
    QUIETEST + place * (tern_song::LOUDEST - QUIETEST)
}

pub fn pan_at(place: f32) -> f32 {
    place * 2.0 - 1.0
}

pub struct Lane {
    pub id: Id,
    pub target: Target,
    /// The parameter's.
    range: Option<Range>,
    /// By time.
    points: Vec<Point>,
    /// For what has no values in between: it holds each until the next.
    stepped: bool,
    /// Someone has moved the control by hand, and has it until `Track::give_back`.
    pub taken: bool,
    /// Steps left of a jump, in which there is nothing to do.
    wait: u32,
    /// The place it was last sent to.
    pub sent: Option<f32>,
}

/// Where to go, on the control's travel, and in how many samples.
pub struct Move {
    pub to: f32,
    pub samples: u32,
}

/// The moment a step begins, as every lane of a track needs it.
pub struct Now<'a> {
    /// Samples left in the step.
    pub left: u32,
    pub rate: f64,
    /// Where the song is so many samples from now, in ticks.
    pub ahead: &'a dyn Fn(u32) -> f64,
    /// It has come from somewhere else.
    pub jump: bool,
    /// Nothing sounds, so nothing can click.
    pub quiet: bool,
}

impl Lane {
    /// None if it moves something that this version does not have. `of` finds a parameter of an effect.
    pub fn new(
        lane: &tern_song::Lane,
        of: impl Fn(Id, &str) -> Option<(usize, Range)>,
    ) -> Option<Self> {
        let mut range = None;
        let target = match &lane.target {
            Named::Volume => Target::Volume,
            Named::Pan => Target::Pan,
            Named::Param { param } => {
                let index = layout().index_of(param)?;
                range = layout().params.get(index).map(|p| p.desc.range);
                Target::Param(index)
            }
            Named::Effect { effect, param } => {
                let (index, its) = of(*effect, param)?;
                range = Some(its);
                Target::Effect(*effect, index)
            }
            Named::Unknown(_) => return None,
        };
        Some(Self {
            id: lane.id,
            target,
            points: lane.points.clone(),
            stepped: range.is_some_and(|r| r.is_stepped()),
            range,
            taken: false,
            wait: 0,
            sent: None,
        })
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// A place on the travel of what it moves, in that one's own units.
    pub fn real(&self, place: f32) -> f32 {
        self.range.map_or(place, |r| r.from_position(place))
    }

    /// The value it was last sent to in the parameter's own units, if it moves one of the synth's.
    pub fn param(&self) -> Option<(usize, f32)> {
        let Target::Param(index) = self.target else {
            return None;
        };
        Some((index, self.real(self.sent?)))
    }

    /// Where it is at a time, on the control's travel.
    fn at(&self, tick: f64) -> f32 {
        let next = self.points.partition_point(|p| f64::from(p.at) <= tick);
        let before = next.checked_sub(1).and_then(|i| self.points.get(i));
        match (before, self.points.get(next)) {
            (Some(a), Some(b)) if !self.stepped => {
                let part = (tick - f64::from(a.at)) / f64::from(b.at - a.at);
                a.value + (b.value - a.value) * part as f32
            }
            (Some(a), _) => a.value,
            (None, Some(b)) => b.value,
            (None, None) => 0.0,
        }
    }

    /// Whether two points at one time lie after `from` and not after `to`.
    fn jumps(&self, from: f64, to: f64) -> bool {
        let first = self.points.partition_point(|p| f64::from(p.at) <= from);
        let last = self.points.partition_point(|p| f64::from(p.at) <= to);
        let some = self.points.get(first..last).unwrap_or_default();
        some.iter()
            .zip(some.iter().skip(1))
            .any(|(a, b)| a.at == b.at)
    }

    /// How many samples of a jump are left, if it is in one.
    pub fn rest(&self, left: u32) -> u32 {
        self.wait
            .checked_sub(1)
            .map_or(0, |more| left + more * STEP)
    }

    /// What to do in the step that begins now: go somewhere at once, and then somewhere by its end.
    pub fn step(&mut self, now: &Now) -> [Option<Move>; 2] {
        if self.taken {
            return [None, None];
        }
        if now.jump {
            self.wait = 0;
            self.sent = None;
        } else if self.wait > 0 {
            self.wait -= 1;
            if self.wait > 0 {
                return [None, None];
            }
        }
        let (here, next) = ((now.ahead)(0), (now.ahead)(now.left));
        let at_once = (now.jump && now.quiet).then(|| Move {
            to: self.at(here),
            samples: 0,
        });
        let mut samples = now.left;
        if !self.stepped && (self.jumps(here, next) || (now.jump && !now.quiet)) {
            let steps = (JUMP_SECONDS * now.rate / f64::from(STEP)).ceil() as u32;
            self.wait = steps.max(1);
            samples += (self.wait - 1) * STEP;
        }
        let to = self.at((now.ahead)(samples));
        let last = at_once.as_ref().map(|m| m.to).or(self.sent);
        let then = (last != Some(to)).then_some(Move { to, samples });
        self.sent = Some(to);
        [at_once, then]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(param: &str, points: &[(u32, f32)]) -> Lane {
        let points = points.iter().map(|&(at, value)| Point { at, value });
        let lane = tern_song::Lane {
            id: 1,
            target: Named::Param {
                param: param.into(),
            },
            points: points.collect(),
        };
        Lane::new(&lane, |_, _| None).unwrap()
    }

    #[test]
    fn it_goes_straight_from_point_to_point_and_is_level_outside_them() {
        let lane = lane(
            "filter1.cutoff",
            &[(100, 0.0), (200, 1.0), (200, 0.5), (300, 0.0)],
        );
        let found = [0.0, 100.0, 150.0, 200.0, 250.0, 300.0, 1e9].map(|t| lane.at(t));
        assert_eq!(found, [0.0, 0.0, 0.5, 0.5, 0.25, 0.0, 0.0]);
        assert!(lane.jumps(199.0, 200.0) && !lane.jumps(200.0, 300.0) && !lane.jumps(0.0, 199.9));
    }

    #[test]
    fn a_choice_holds_until_the_next() {
        let lane = lane("osc1.on", &[(0, 0.0), (100, 1.0)]);
        assert_eq!([0.0, 99.0, 100.0].map(|t| lane.at(t)), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn what_this_version_does_not_have_is_no_lane() {
        let unknown = tern_song::Lane {
            id: 1,
            target: Named::Param {
                param: "osc9.shine".into(),
            },
            points: vec![Point { at: 0, value: 0.0 }],
        };
        assert!(Lane::new(&unknown, |_, _| None).is_none());
    }
}
