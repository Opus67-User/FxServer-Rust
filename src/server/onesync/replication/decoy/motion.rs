use super::{
    learning::{CLIP_STEPS, Clip, Moment},
    *,
};

const RECALLED: usize = 256;
const RECALL_TRIES: usize = 16;
const ALIKE: usize = 8;
const SPEED_WEIGHT: f32 = 6.0;
const TURN_WEIGHT: f32 = 4.0;
const VIEW_WEIGHT: f32 = 0.5;
const WISH_WEIGHT: f32 = 0.3;
const FRESH_START: u64 = 4;

pub(super) struct Habits<'a> {
    changes: Vec<[&'a Moment; 2]>,
}

fn difference(a: &Moment, b: &Moment) -> f32 {
    let speed = (a.ahead[0] - b.ahead[0]).hypot(a.ahead[1] - b.ahead[1]);
    let look = (a.look - b.look).abs();
    speed * SPEED_WEIGHT
        + (a.turn - b.turn).abs() * TURN_WEIGHT
        + (look.min(TAU - look) + (a.pitch - b.pitch).abs()) * VIEW_WEIGHT
}

fn blend(a: &Moment, b: &Moment, part: f32) -> Moment {
    let mix = |a: f32, b: f32| a + (b - a) * part;
    let nearer = if part < 0.5 { a } else { b };
    Moment {
        ahead: [0, 1].map(|axis| mix(a.ahead[axis], b.ahead[axis])),
        turn: mix(a.turn, b.turn),
        pitch: mix(a.pitch, b.pitch),
        look: wrap_angle(a.look + wrap_angle(b.look - a.look) * part),
        movement: nearer.movement.clone(),
    }
}

impl<'a> Habits<'a> {
    pub(super) fn recall(learner: &'a Learner, fits: impl Fn(&Clip) -> bool) -> Self {
        let lessons = &learner.lessons;
        let tries = if lessons.is_empty() {
            0
        } else {
            RECALLED * RECALL_TRIES
        };
        let changes = (0..tries)
            .map(|_| &*lessons[random(lessons.len() as u64) as usize].clip)
            .filter(|clip| fits(clip))
            .take(RECALLED)
            .map(|clip| {
                let step = random(CLIP_STEPS as u64 - 1) as usize;
                [&clip[step], &clip[step + 1]]
            })
            .collect();
        Self { changes }
    }

    fn next(&self, now: &Moment, wish: &Moment) -> Option<Moment> {
        let mut alike: Vec<_> = self
            .changes
            .iter()
            .map(|[before, after]| {
                let fit = difference(now, before) + difference(after, wish) * WISH_WEIGHT;
                (fit, *after)
            })
            .collect();
        if alike.len() < ALIKE {
            return None;
        }
        alike.select_nth_unstable_by(ALIKE - 1, |(a, _), (b, _)| a.total_cmp(b));
        alike.truncate(ALIKE);
        let (_, first) = alike.swap_remove(random(ALIKE as u64) as usize);
        let (_, second) = alike
            .into_iter()
            .min_by(|(_, a), (_, b)| difference(first, a).total_cmp(&difference(first, b)))?;
        Some(blend(first, second, random_part()))
    }

    pub(super) fn imagine(&self, last: &Moment) -> Option<Clip> {
        let count = self.changes.len().max(1) as u64;
        let [before, wish] = self.changes.get(random(count) as usize)?;
        let start = if random(FRESH_START) == 0 {
            before
        } else {
            last
        };
        let mut clip = Clip::with_capacity(CLIP_STEPS);
        for _ in 0..CLIP_STEPS {
            clip.push(self.next(clip.last().unwrap_or(start), wish)?);
        }
        Some(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walking(front: f32) -> Moment {
        Moment {
            ahead: [0.0, front],
            turn: front / 10.0,
            ..Moment::default()
        }
    }

    #[test]
    fn movement_is_new_but_stays_within_what_was_learned() {
        let learned: Vec<_> = (0..=RECALLED)
            .map(|step| walking(step as f32 * 0.001))
            .collect();
        let changes = (0..RECALLED)
            .map(|index| [&learned[index], &learned[index + 1]])
            .collect();
        let habits = Habits { changes };
        let clips: Vec<_> = (0..50)
            .map(|_| habits.imagine(&learned[10]).unwrap())
            .collect();
        let moments = || clips.iter().flatten();
        assert!(clips.iter().all(|clip| clip.len() == CLIP_STEPS));
        let fastest = learned[RECALLED].speed();
        assert!(moments().all(|moment| (0.0..=fastest).contains(&moment.speed())));
        let invented = moments().filter(|moment| {
            learned
                .iter()
                .all(|known| (known.speed() - moment.speed()).abs() > 0.0001)
        });
        assert!(invented.count() > 100);
        let nothing = Habits {
            changes: Vec::new(),
        };
        assert!(nothing.imagine(&learned[0]).is_none());
    }
}
