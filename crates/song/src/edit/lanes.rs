//! Edits to automation. A lane's points have no IDs: an edit replaces a stretch of the lane, as a
//! pencil would, and its opposite puts back what was there.

use super::{Change, Editor, point_in};
use crate::document::{Id, LONGEST, Lane, MOST_POINTS, Point, Target, settle_points};

const NO_LANE: &str = "there is no such automation";

fn check(points: &[Point]) -> Result<(), String> {
    let good = |p: &Point| p.at <= LONGEST && (0.0..=1.0).contains(&p.value);
    if !points.iter().all(good) || !points.is_sorted_by_key(|p| p.at) {
        return Err("those are not points of a lane".into());
    }
    Ok(())
}

impl Editor {
    /// Where a lane is: its track's place in the song, and its own in the track.
    pub(super) fn find_lane(&self, lane: Id) -> Result<(usize, usize), String> {
        let mut tracks = self.song.tracks.iter().enumerate();
        let found = tracks
            .find_map(|(at, track)| Some((at, track.lanes.iter().position(|l| l.id == lane)?)));
        found.ok_or_else(|| NO_LANE.into())
    }

    /// A lane with nothing in it would do nothing, so there are none.
    pub(super) fn add_lane(
        &mut self,
        track: Id,
        target: Target,
        mut points: Vec<Point>,
    ) -> Result<(Change, Id), String> {
        let its = &self.song.tracks[self.place(track)?];
        let lanes = &its.lanes;
        let at = lanes.len();
        if matches!(target, Target::Unknown(_)) {
            return Err("this version cannot automate that".into());
        }
        if let Target::Effect { effect, .. } = target
            && !its.effects.iter().any(|e| e.id == effect)
        {
            return Err("the track has no such effect".into());
        }
        if lanes.iter().any(|l| l.target == target) {
            return Err("that is automated already".into());
        }
        check(&points)?;
        settle_points(&mut points);
        if points.is_empty() || points.len() > MOST_POINTS {
            return Err("that is too few points, or too many".into());
        }
        let id = self.song.next_id;
        self.song.next_id = id.checked_add(1).ok_or("the song has run out of IDs")?;
        let change = Change::Lane {
            track,
            at,
            out: None,
            put: Some(Box::new(Lane { id, target, points })),
        };
        Ok((change, id))
    }

    pub(super) fn remove_lane(&self, lane: Id) -> Result<Change, String> {
        let (track, at) = self.find_lane(lane)?;
        let track = &self.song.tracks[track];
        Ok(Change::Lane {
            track: track.id,
            at,
            out: Some(Box::new(track.lanes[at].clone())),
            put: None,
        })
    }

    /// Puts `points` in place of all there are from `start` to `end`, both included.
    pub(super) fn draw_lane(
        &self,
        lane: Id,
        (start, end): (u32, u32),
        mut points: Vec<Point>,
    ) -> Result<Change, String> {
        let (track, at) = self.find_lane(lane)?;
        let now = &self.song.tracks[track].lanes[at].points;
        check(&points)?;
        if points.iter().any(|p| p.at < start || p.at > end) {
            return Err("the points are not where they are to go".into());
        }
        settle_points(&mut points);
        let out: Vec<Point> = now[point_in(now, start, end)].to_vec();
        let left = now.len() - out.len() + points.len();
        if left == 0 {
            return self.remove_lane(lane);
        }
        if left > MOST_POINTS {
            return Err("that is too many points for one lane".into());
        }
        Ok(Change::Points {
            lane,
            span: (start, end),
            out,
            put: points,
        })
    }
}
