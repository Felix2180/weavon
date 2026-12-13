//! The reader: the folded page of the mark as a small character. It reacts
//! only to the real events of a job and says nothing.

use std::hash::{BuildHasher, RandomState};

/// The parameters of one frame of [`super::mark::frame`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub left: f32,
    pub right: f32,
    pub gaze: f32,
    pub eyes: f32,
    pub face: f32,
    pub bend: f32,
    pub blush: f32,
}

impl Pose {
    pub(super) fn rows(self, width: usize) -> Vec<String> {
        super::mark::frame(width, self)
    }
}

/// A real event of the job that the reader sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Something changed, for example a file of `weavon watch`.
    Poke,
    /// A job or a part of it finished well.
    Success,
    /// A job or a part of it failed.
    Failure,
}

/// What the job does at a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Activity {
    /// The job works. The share of the job that is done, when it is known.
    Working(Option<f32>),
    /// The job waits for a change.
    Waiting,
}

/// The values of one channel at times in seconds from the start of a
/// gesture. The value eases between two keys.
type Keys = &'static [(f32, f32)];

/// A short movement. A channel with no keys keeps the value of the mood.
struct Gesture {
    left: Keys,
    right: Keys,
    gaze: Keys,
    eyes: Keys,
    face: Keys,
    bend: Keys,
    blush: Keys,
    symbol: Option<(char, std::ops::Range<f32>)>,
}

impl Gesture {
    fn length(&self) -> f32 {
        [
            self.left, self.right, self.gaze, self.eyes, self.face, self.bend, self.blush,
        ]
        .iter()
        .filter_map(|keys| keys.last())
        .map(|key| key.0)
        .fold(0.0, f32::max)
    }
}

pub(super) fn welcome_bend(at: f32) -> f32 {
    ease(
        &[
            (0.0, 0.39),
            (0.3, 0.39),
            (0.78, 0.0),
            (0.95, -0.14),
            (1.22, 0.0),
        ],
        at,
    )
}

const STILL: Gesture = Gesture {
    left: &[],
    right: &[],
    gaze: &[],
    eyes: &[],
    face: &[],
    bend: &[],
    blush: &[],
    symbol: None,
};

const ARRIVE: Gesture = Gesture {
    left: &[(0.0, 0.0), (0.08, 0.0), (0.38, 1.0)],
    right: &[(0.0, 0.0), (0.2, 0.0), (0.5, 1.0)],
    gaze: &[(0.0, 0.0)],
    eyes: &[(0.0, 0.0), (0.62, 0.0), (0.82, 1.23), (1.02, 1.0)],
    face: &[(0.0, 0.0), (0.5, 0.0), (0.66, 1.0)],
    bend: &[(0.0, 0.31), (0.5, 0.0), (0.63, -0.12), (0.86, 0.0)],
    ..STILL
};

const GLANCE: Gesture = Gesture {
    right: &[(0.0, 1.0), (0.21, 0.32), (0.42, 0.32), (0.73, 1.0)],
    gaze: &[(0.0, 0.0), (0.18, 0.75), (0.53, 0.75), (0.88, 0.0)],
    eyes: &[(0.0, 1.0), (0.22, 1.32), (0.33, 1.32), (0.58, 1.0)],
    ..STILL
};

const ASLEEP_BEND: f32 = -0.23;
const DROOP_BEND: f32 = -0.18;

const OOPS: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.26, 0.61), (0.72, 1.0)],
    bend: &[(0.0, 0.0), (0.23, -0.31), (0.56, DROOP_BEND)],
    ..STILL
};

const WAKE: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.23, 0.37), (0.6, 1.0)],
    gaze: &[(0.0, 0.0)],
    eyes: &[(0.0, 0.0), (0.24, 1.33), (0.37, 1.33), (0.72, 1.0)],
    bend: &[(0.0, ASLEEP_BEND), (0.31, 0.115), (0.66, 0.0)],
    ..STILL
};

const YAWN: Gesture = Gesture {
    right: &[(0.0, 1.0), (0.58, 0.68), (1.18, 1.0)],
    gaze: &[(0.0, 0.0)],
    eyes: &[(0.0, 1.0), (0.42, 0.25), (0.82, 0.24), (1.25, 0.0)],
    bend: &[(0.0, 0.0), (0.39, 0.11), (1.06, -0.29), (1.48, ASLEEP_BEND)],
    ..STILL
};

const NOD: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.24, 0.78), (0.6, 1.0)],
    right: &[(0.0, 1.0), (0.24, 0.78), (0.6, 1.0)],
    bend: &[(0.0, 0.0), (0.21, -0.34), (0.58, 0.0)],
    blush: &[(0.26, 0.0), (0.45, 1.0), (0.78, 1.0), (1.02, 0.0)],
    ..STILL
};

const LISTEN: Gesture = Gesture {
    right: &[(0.0, 1.0), (0.27, 0.36), (0.46, 0.36), (0.81, 1.0)],
    ..STILL
};

const HMM: Gesture = Gesture {
    right: &[(0.0, 1.0), (0.36, 0.46), (1.02, 0.46), (1.45, 1.0)],
    gaze: &[(0.0, 0.0), (0.35, 0.92), (1.12, 0.92), (1.55, 0.0)],
    eyes: &[(0.0, 1.0), (0.36, 0.48), (1.03, 0.48), (1.4, 1.0)],
    bend: &[(0.0, 0.0), (0.42, 0.16), (1.04, 0.16), (1.49, 0.0)],
    symbol: Some(('…', 0.30..1.25)),
    ..STILL
};

const HUM: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.36, 0.66), (0.73, 1.0)],
    right: &[(0.0, 1.0), (0.64, 1.0), (1.0, 0.66), (1.38, 1.0)],
    eyes: &[(0.0, 1.0), (0.32, -0.82), (1.24, -0.82), (1.65, 1.0)],
    bend: &[
        (0.0, 0.0),
        (0.33, -0.16),
        (0.66, 0.0),
        (1.0, -0.19),
        (1.42, 0.0),
    ],
    symbol: Some(('♪', 0.25..1.40)),
    ..STILL
};

const HICCUP: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.16, 0.65), (0.39, 1.0)],
    right: &[(0.0, 1.0), (0.16, 0.65), (0.39, 1.0)],
    eyes: &[
        (0.0, 0.3),
        (0.14, 0.0),
        (0.28, 1.31),
        (0.56, 1.31),
        (0.91, 1.0),
    ],
    bend: &[(0.0, DROOP_BEND), (0.14, -0.34), (0.35, 0.11), (0.62, 0.0)],
    symbol: Some(('!', 0.20..0.65)),
    ..STILL
};

const PHEW: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.42, 0.77), (1.05, 1.0)],
    right: &[(0.0, 1.0), (0.42, 0.77), (1.05, 1.0)],
    eyes: &[(0.0, 1.0), (0.28, 0.0), (0.8, 0.0), (1.18, -1.0)],
    bend: &[(0.0, 0.0), (0.46, -0.26), (1.14, 0.0)],
    symbol: Some(('≋', 0.30..1.05)),
    ..STILL
};

const DREAM: Gesture = Gesture {
    left: &[(0.0, 1.0), (0.68, 0.73), (1.27, 0.73), (1.98, 1.0)],
    eyes: &[(0.0, 0.0), (0.51, -0.72), (1.55, -0.72), (2.24, 0.0)],
    bend: &[
        (0.0, ASLEEP_BEND),
        (0.91, -0.06),
        (1.23, -0.06),
        (2.24, ASLEEP_BEND),
    ],
    symbol: Some(('☾', 0.30..1.85)),
    ..STILL
};

/// The eyes close and open again. The reader multiplies the eyes of the
/// pose by this channel.
const BLINK: Keys = &[(0.0, 1.0), (0.06, 0.0), (0.15, 1.0)];
/// The time without an event after which a waiting reader yawns and
/// sleeps.
const DOZE: f32 = 25.0;
/// How long the reader beams after a success.
const BEAM: f32 = 1.8;
/// How long one `z` takes to rise above a sleeping reader.
const SNORE: f32 = 2.4;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mood {
    Calm,
    Beaming { until: f32 },
    Drooping,
    Asleep,
}

pub(super) struct Reader {
    random: u64,
    mood: Mood,
    gesture: Option<(&'static Gesture, f32, f32)>,
    blink: Option<(Keys, f32)>,
    /// The end of the arrival, which no event cuts short.
    arrived: f32,
    last_event: f32,
    next_blink: f32,
    next_flick: f32,
    next_glance: f32,
    glance: f32,
    gaze: f32,
    eyes: f32,
    last_frame: f32,
}

impl Reader {
    /// A reader that arrives at `now`: the page folds its corners and
    /// opens its eyes.
    pub(super) fn new(now: f32) -> Reader {
        Reader::with_seed(now, RandomState::new().hash_one(now.to_bits()))
    }

    /// A reader that arrives at `now` and draws each random time from
    /// `seed`, so that one seed always gives the same motion.
    pub(super) fn with_seed(now: f32, seed: u64) -> Reader {
        let mut reader = Reader {
            random: seed | 1,
            mood: Mood::Calm,
            gesture: Some((&ARRIVE, now, 1.0)),
            blink: None,
            arrived: now + ARRIVE.length(),
            last_event: now,
            next_blink: 0.0,
            next_flick: 0.0,
            next_glance: 0.0,
            glance: 0.0,
            gaze: 0.0,
            eyes: 1.0,
            last_frame: now,
        };
        reader.next_blink = now + reader.between(4.0, 7.0);
        reader.next_flick = now + reader.between(7.0, 10.0);
        reader.next_glance = now + reader.between(3.0, 6.0);
        reader
    }

    /// Returns a number from `low` to `high`.
    fn between(&mut self, low: f32, high: f32) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        let unit = (self.random >> 40) as f32 / (1u64 << 24) as f32;
        low + (high - low) * unit
    }

    /// Replaces the gesture that runs, except the arrival.
    fn start(&mut self, gesture: &'static Gesture, now: f32, side: f32) {
        if now >= self.arrived {
            self.gesture = Some((gesture, now, side));
        }
    }

    /// Reacts to an event of the job.
    pub(super) fn react(&mut self, event: Event, now: f32) {
        let elapsed = now - self.last_event;
        self.last_event = now;
        match (event, self.mood) {
            (Event::Poke, Mood::Asleep) => {
                self.mood = Mood::Calm;
                self.eyes = 1.0;
                self.start(&WAKE, now, 1.0);
            }
            (Event::Poke, Mood::Drooping) => {
                self.mood = Mood::Calm;
                self.start(&HICCUP, now, 1.0);
            }
            (Event::Poke, _) => {
                self.mood = Mood::Calm;
                let side = if self.between(0.0, 1.0) < 0.5 {
                    -1.0
                } else {
                    1.0
                };
                self.start(&GLANCE, now, side);
            }
            (Event::Success, _) => {
                self.mood = Mood::Beaming { until: now + BEAM };
                let gesture = if elapsed >= 3.0 { &PHEW } else { &NOD };
                self.start(gesture, now, 1.0);
            }
            (Event::Failure, _) => {
                self.mood = Mood::Drooping;
                self.start(&OOPS, now, 1.0);
            }
        }
    }

    pub(super) fn symbol(&self, now: f32, rows: usize) -> Option<(usize, char)> {
        if rows < 3 {
            return None;
        }
        if let Some((gesture, start, _)) = self.gesture
            && let Some((mark, during)) = &gesture.symbol
            && during.contains(&(now - start))
        {
            return Some((1, *mark));
        }
        if self.mood == Mood::Drooping && (0.45..1.4).contains(&(now - self.last_event)) {
            return Some((1, '?'));
        }
        if self.mood != Mood::Asleep {
            return None;
        }
        let rise = ((now - self.last_event) % SNORE) / SNORE;
        let start = rows / 2;
        let row = start - ((start as f32 * rise) as usize).min(start);
        Some((row, if rise < 0.5 { 'z' } else { 'Z' }))
    }

    /// Returns the pose at `now`, in seconds, for a job that does
    /// `activity`.
    pub(super) fn pose(&mut self, now: f32, activity: Activity) -> Pose {
        let step = (now - self.last_frame).clamp(0.0, 0.25);
        self.last_frame = now;
        self.schedule(now, activity);
        let (gaze_target, eyes_target) = match (self.mood, activity) {
            (Mood::Asleep, _) => (0.0, 0.0),
            (Mood::Drooping, _) => (-0.35, 0.3),
            (Mood::Beaming { .. }, _) => (0.0, -1.0),
            (Mood::Calm, Activity::Working(Some(share))) => {
                ((share.clamp(0.0, 1.0) * 2.0 - 1.0) * 0.9, 1.0)
            }
            (Mood::Calm, _) => (self.glance, 1.0),
        };
        let follow = 1.0 - (-step * 7.0).exp();
        self.gaze += (gaze_target - self.gaze) * follow;
        self.eyes += (eyes_target - self.eyes) * (1.0 - (-step * 9.0).exp());
        let mut pose = Pose {
            left: 1.0,
            right: 1.0,
            gaze: self.gaze,
            eyes: self.eyes,
            face: 1.0,
            blush: 0.0,
            bend: match self.mood {
                Mood::Asleep => ASLEEP_BEND,
                Mood::Drooping => DROOP_BEND,
                _ => 0.0,
            },
        };
        if let Some((gesture, started, side)) = self.gesture {
            let at = now - started;
            if at > gesture.length() {
                self.gesture = None;
            } else {
                let value = |keys: Keys, rest: f32| {
                    if keys.is_empty() {
                        rest
                    } else {
                        ease(keys, at)
                    }
                };
                pose.left = value(gesture.left, pose.left);
                pose.right = value(gesture.right, pose.right);
                if side < 0.0 {
                    std::mem::swap(&mut pose.left, &mut pose.right);
                }
                pose.gaze = value(gesture.gaze, pose.gaze / side) * side;
                pose.eyes = value(gesture.eyes, pose.eyes);
                pose.face = value(gesture.face, pose.face);
                pose.bend = value(gesture.bend, pose.bend);
                pose.blush = value(gesture.blush, 0.0);
                if !gesture.gaze.is_empty() {
                    self.gaze = pose.gaze;
                }
            }
        }
        if let Some((keys, started)) = self.blink {
            let at = now - started;
            if at > keys.last().map_or(0.0, |key| key.0) {
                self.blink = None;
            } else if pose.eyes > 0.0 {
                pose.eyes *= ease(keys, at);
            }
        }
        pose
    }

    /// Starts the blinks, the glances, the ear flicks and the sleep that
    /// come from time alone.
    fn schedule(&mut self, now: f32, activity: Activity) {
        if let Mood::Beaming { until } = self.mood
            && now >= until
        {
            self.mood = Mood::Calm;
        }
        if self.mood == Mood::Asleep && now >= self.next_flick {
            self.start(&DREAM, now, 1.0);
            self.next_flick = now + self.between(16.0, 24.0);
        }
        let calm = self.mood == Mood::Calm;
        if now >= self.next_blink {
            if calm && self.gesture.is_none() {
                self.blink = Some((BLINK, now));
            }
            self.next_blink = now + self.between(5.0, 8.0);
        }
        if !calm || self.gesture.is_some() {
            return;
        }
        match activity {
            Activity::Working(_) if now >= self.next_flick => {
                let side = if self.between(0.0, 1.0) < 0.5 {
                    -1.0
                } else {
                    1.0
                };
                self.start(&LISTEN, now, side);
                self.next_flick = now + self.between(12.0, 20.0);
            }
            Activity::Waiting if now - self.last_event >= DOZE => {
                self.mood = Mood::Asleep;
                self.next_flick = now + self.between(7.0, 10.0);
                self.start(&YAWN, now, 1.0);
            }
            Activity::Waiting if now >= self.next_glance => {
                if self.glance != 0.0 {
                    self.glance = 0.0;
                } else {
                    let choice = self.between(-1.0, 1.0);
                    if choice < -0.65 {
                        self.start(&HMM, now, 1.0);
                    } else if choice > 0.65 {
                        self.start(&HUM, now, 1.0);
                    } else {
                        self.glance = choice;
                    }
                }
                self.next_glance = now + self.between(5.0, 9.0);
            }
            _ => {}
        }
    }
}

/// Returns the value of `keys` at `at`, with a smooth step between two
/// keys.
pub(super) fn ease(keys: &[(f32, f32)], at: f32) -> f32 {
    let Some(&(first_at, first)) = keys.first() else {
        return 0.0;
    };
    if at <= first_at {
        return first;
    }
    for pair in keys.windows(2) {
        let [(from_at, from), (to_at, to)] = [pair[0], pair[1]];
        if at <= to_at {
            let x = ((at - from_at) / (to_at - from_at).max(f32::EPSILON)).clamp(0.0, 1.0);
            return from + (to - from) * x * x * (3.0 - 2.0 * x);
        }
    }
    keys.last().map_or(first, |key| key.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(reader: &mut Reader, from: f32, to: f32, activity: Activity) -> Vec<Pose> {
        let mut poses = Vec::new();
        let mut now = from;
        while now < to {
            poses.push(reader.pose(now, activity));
            now += 0.07;
        }
        poses
    }

    #[test]
    fn the_reader_arrives_with_open_corners_and_settles_at_rest() {
        let mut reader = Reader::with_seed(0.0, 7);
        let first = reader.pose(0.0, Activity::Working(None));
        assert_eq!((first.left, first.right, first.face), (0.0, 0.0, 0.0));
        let poses = run(&mut reader, 0.07, 1.2, Activity::Working(None));
        let last = poses.last().copied().unwrap();
        assert_eq!((last.left, last.right, last.face), (1.0, 1.0, 1.0));
        assert!(
            poses.iter().any(|pose| pose.eyes > 1.2),
            "the eyes open wide once"
        );
    }

    #[test]
    fn only_a_short_part_of_a_smile_has_blush() {
        let mut reader = Reader::with_seed(0.0, 7);
        let waiting = run(&mut reader, 0.0, 2.0, Activity::Waiting);
        assert!(waiting.iter().all(|pose| pose.blush == 0.0));
        reader.react(Event::Success, 2.0);
        let smile = run(&mut reader, 2.0, 3.5, Activity::Waiting);
        assert_eq!(smile.first().unwrap().blush, 0.0);
        let last = smile.last().unwrap();
        assert!(last.eyes < -0.9);
        assert_eq!(last.blush, 0.0);
        for width in [20, 24] {
            let full = smile.iter().find(|pose| pose.blush == 1.0).unwrap();
            let plain = Pose {
                blush: 0.0,
                ..*full
            };
            let added: Vec<_> = full
                .rows(width)
                .join("")
                .chars()
                .zip(plain.rows(width).join("").chars())
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .collect();
            assert!(added.iter().any(|(i, _)| i % width < width / 2));
            assert!(added.iter().any(|(i, _)| i % width > width / 2));
            assert!(added.iter().all(|(_, (_, b))| *b == ' '));
        }
    }

    #[test]
    fn the_gaze_follows_the_share_of_the_job() {
        let mut reader = Reader::with_seed(0.0, 3);
        run(&mut reader, 0.0, 1.2, Activity::Working(Some(0.0)));
        let start = reader.pose(1.2, Activity::Working(Some(0.0))).gaze;
        run(&mut reader, 1.27, 2.4, Activity::Working(Some(1.0)));
        let end = reader.pose(2.4, Activity::Working(Some(1.0))).gaze;
        assert!(start < -0.6 && end > 0.6, "{start} {end}");
    }

    #[test]
    fn a_long_job_flicks_an_ear_and_folds_both_ears_back() {
        let poses = |seed| {
            run(
                &mut Reader::with_seed(0.0, seed),
                0.0,
                12.0,
                Activity::Working(Some(0.5)),
            )
        };
        let first = poses(11);
        assert_eq!(first, poses(11), "one seed gives one motion");
        let arrived = (ARRIVE.length() / 0.07) as usize + 1;
        let flick = arrived
            + first[arrived..]
                .iter()
                .position(|pose| pose.left < 0.5 || pose.right < 0.5)
                .unwrap();
        assert!(
            first[flick..]
                .iter()
                .any(|pose| pose.left == 1.0 && pose.right == 1.0),
            "both ears fold back after the flick at {flick}"
        );
    }

    #[test]
    fn a_failure_droops_and_a_success_beams() {
        let mut reader = Reader::with_seed(0.0, 5);
        run(&mut reader, 0.0, 1.2, Activity::Working(None));
        reader.react(Event::Failure, 1.2);
        let drooped = run(&mut reader, 1.2, 2.2, Activity::Working(None));
        let eyes = drooped.last().unwrap().eyes;
        assert!((0.2..0.4).contains(&eyes), "{eyes}");
        reader.react(Event::Success, 2.2);
        let beamed = run(&mut reader, 2.2, 3.0, Activity::Waiting);
        assert!(beamed.last().unwrap().eyes < -0.8);
        let calm = run(&mut reader, 3.0, 4.6, Activity::Waiting);
        assert!(calm.last().unwrap().eyes > 0.0);
    }

    #[test]
    fn a_waiting_reader_sleeps_and_a_change_wakes_it() {
        let mut reader = Reader::with_seed(0.0, 9);
        run(&mut reader, 0.0, 30.0, Activity::Waiting);
        let asleep = reader.pose(30.0, Activity::Waiting);
        assert!(asleep.eyes.abs() < 0.05, "{}", asleep.eyes);
        assert!(reader.symbol(30.0, 9).is_some());
        reader.react(Event::Poke, 30.0);
        let woken = run(&mut reader, 30.0, 30.5, Activity::Working(None));
        assert!(woken.iter().any(|pose| pose.eyes > 1.3));
        assert!(reader.symbol(30.5, 9).is_none());
    }

    #[test]
    fn the_sheet_dips_after_a_failure_and_springs_back_on_retry() {
        let mut reader = Reader::with_seed(0.0, 7);
        let waiting = |r: &mut Reader, now| r.pose(now, Activity::Waiting);
        let rest = waiting(&mut reader, 1.5);
        reader.react(Event::Failure, 2.0);
        let dip = waiting(&mut reader, 2.23);
        let droop = waiting(&mut reader, 3.0);
        reader.react(Event::Poke, 3.0);
        let rebound = waiting(&mut reader, 3.35);
        let settled = waiting(&mut reader, 4.0);
        for width in [12, 16, 20, 24] {
            let top = |p: Pose| p.rows(width)[0].chars().nth(width / 2).unwrap();
            assert!(matches!(top(rest), '█' | '▀'));
            assert!(matches!(top(dip), ' ' | '▄'));
            assert!(matches!(top(droop), ' ' | '▄'));
            assert_eq!(top(settled), top(rest));
            assert_ne!(rebound.rows(width).last(), settled.rows(width).last());
        }
    }

    #[test]
    fn a_dream_ends_when_a_file_changes() {
        let mut reader = Reader::with_seed(0.0, 17);
        let mut now = 0.0;
        while now < 40.0 {
            let pose = reader.pose(now, Activity::Waiting);
            if reader.symbol(now, 12) == Some((1, '☾')) && pose.eyes < -0.5 {
                assert!(pose.left < pose.right);
                assert_eq!(pose.blush, 0.0);
                reader.react(Event::Poke, now);
                assert!(reader.symbol(now, 12).is_none());
                assert!(reader.pose(now + 0.3, Activity::Working(None)).eyes > 1.0);
                return;
            }
            now += 0.07;
        }
        panic!("no sleeping smile");
    }

    #[test]
    fn a_retry_opens_the_eyes_and_a_long_build_ends_with_a_sigh() {
        let mut reader = Reader::with_seed(0.0, 31);
        run(&mut reader, 0.0, 2.0, Activity::Waiting);
        reader.react(Event::Failure, 2.0);
        run(&mut reader, 2.0, 3.0, Activity::Waiting);
        assert_eq!(reader.symbol(2.9, 12), Some((1, '?')));
        reader.react(Event::Poke, 3.0);
        let retry = run(&mut reader, 3.0, 3.4, Activity::Working(None));
        assert!(retry.iter().any(|pose| pose.bend < -0.2));
        assert!(retry.last().unwrap().eyes > 1.2);
        assert_eq!(reader.symbol(3.4, 12), Some((1, '!')));
        run(&mut reader, 3.4, 7.0, Activity::Working(None));
        reader.react(Event::Success, 7.0);
        let sigh = run(&mut reader, 7.0, 7.6, Activity::Waiting);
        assert_eq!(sigh.last().unwrap().eyes, 0.0);
        assert_eq!(reader.symbol(7.6, 12), Some((1, '≋')));
        let relaxed = run(&mut reader, 7.6, 8.4, Activity::Waiting);
        assert!(relaxed.last().unwrap().eyes < -0.9);
        assert!(reader.symbol(8.4, 12).is_none());
    }

    #[test]
    fn waiting_can_give_a_thoughtful_glance_or_a_tune() {
        let (mut glance, mut tune) = (false, false);
        for seed in 1..=32 {
            let mut reader = Reader::with_seed(0.0, seed);
            for step in 0..330 {
                let now = step as f32 * 0.07;
                let pose = reader.pose(now, Activity::Waiting);
                assert_eq!(pose.blush, 0.0);
                match reader.symbol(now, 12) {
                    Some((_, '…')) => glance |= pose.gaze > 0.8 && pose.right < 0.7,
                    Some((_, '♪')) => tune |= pose.eyes < -0.7 && pose.left < pose.right,
                    _ => {}
                }
            }
        }
        assert!(glance && tune);
    }

    #[test]
    fn a_poke_lifts_only_the_ear_on_the_side_of_the_glance() {
        let mut reader = Reader::with_seed(0.0, 13);
        run(&mut reader, 0.0, 1.2, Activity::Waiting);
        reader.react(Event::Poke, 1.2);
        let poses = run(&mut reader, 1.2, 2.7, Activity::Waiting);
        let looks = poses.iter().filter(|pose| pose.gaze.abs() > 0.6).count();
        assert!(looks > 3);
        for pose in &poses {
            assert_eq!(pose.bend, 0.0);
            if pose.gaze < -0.6 {
                assert_eq!(pose.right, 1.0);
                assert!(pose.left < 1.0);
            }
            if pose.gaze > 0.6 {
                assert_eq!(pose.left, 1.0);
                assert!(pose.right < 1.0);
            }
        }
        assert!(poses.iter().any(|pose| pose.eyes > 1.3));
    }

    #[test]
    fn each_pose_stays_in_the_range_of_the_renderer() {
        let mut reader = Reader::with_seed(0.0, 17);
        let mut poses = run(&mut reader, 0.0, 40.0, Activity::Waiting);
        reader.react(Event::Poke, 40.0);
        poses.extend(run(&mut reader, 40.0, 60.0, Activity::Working(Some(0.3))));
        for pose in poses {
            assert!((0.0..=1.0).contains(&pose.left) && (0.0..=1.0).contains(&pose.right));
            assert!((-1.0..=1.0).contains(&pose.gaze), "{}", pose.gaze);
            assert!((-1.0..=1.35).contains(&pose.eyes), "{}", pose.eyes);
            assert!((0.0..=1.0).contains(&pose.face));
            assert!((-1.0..=1.0).contains(&pose.bend));
        }
    }
    #[test]
    fn the_sheet_opens_then_nods_once_after_a_success() {
        let mut person = Reader::with_seed(0.0, 123);
        let arriving = run(&mut person, 0.0, 1.2, Activity::Waiting);
        let first = arriving[0];
        let open = *arriving.last().unwrap();
        person.react(Event::Success, 1.2);
        let happy = run(&mut person, 1.2, 2.5, Activity::Waiting);
        let pressed = *happy
            .iter()
            .min_by(|a, b| a.bend.total_cmp(&b.bend))
            .unwrap();
        assert!(happy.iter().all(|pose| (-0.35..=0.0).contains(&pose.bend)));
        assert!(pressed.bend < -0.3);
        assert_eq!(happy.last().unwrap().bend, 0.0);
        for width in [12, 16, 20, 24] {
            let bounds = |pose: Pose| {
                let rows = pose.rows(width);
                let ink = super::super::mark::paint(width, pose);
                assert_eq!(rows.len(), super::super::mark::height(width));
                assert_eq!(rows.len(), ink.len());
                assert!(ink.iter().all(|row| row.len() == width));
                assert!(rows.iter().all(|row| row.chars().count() == width));
                let span = rows
                    .iter()
                    .map(|row| row.trim().chars().count())
                    .max()
                    .unwrap();
                let height = rows.iter().filter(|row| !row.trim().is_empty()).count();
                (span, height)
            };
            let (span, height) = bounds(open);
            assert_eq!(span, width);
            assert!((width * 4 / 5..=width).contains(&bounds(first).0));
            if width >= 16 {
                assert!(bounds(first).0 < width);
            }
            let nod_height = bounds(pressed).1;
            assert!((height - 1..=height).contains(&nod_height));
            assert!(
                pressed.rows(width)[0]
                    .chars()
                    .all(|c| matches!(c, ' ' | '▖' | '▗' | '▄'))
            );
            if width >= 16 {
                assert_eq!(nod_height, height - 1);
            }
        }
    }
}
