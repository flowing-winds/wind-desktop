use std::time::{Duration, Instant};

pub const REORDER_DURATION: Duration = Duration::from_millis(190);
pub const LAND_DURATION: Duration = Duration::from_millis(230);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CardPose {
    pub x: f32,
    pub y: f32,
    pub lift: f32,
}

#[derive(Clone, Copy)]
pub struct CardMotion {
    pub from: CardPose,
    pub target: CardPose,
    started: Instant,
    duration: Duration,
    final_frame: bool,
}

impl CardMotion {
    pub fn resting(pose: CardPose, now: Instant) -> Self {
        Self { from: pose, target: pose, started: now, duration: Duration::ZERO, final_frame: false }
    }

    pub fn value(&self, now: Instant) -> CardPose {
        if self.duration.is_zero() { return self.target; }
        let progress = (now.saturating_duration_since(self.started).as_secs_f32()
            / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        if progress >= 1.0 { return self.target; }
        let eased = 1.0 - (1.0 - progress).powi(3);
        CardPose {
            x: self.from.x + (self.target.x - self.from.x) * eased,
            y: self.from.y + (self.target.y - self.from.y) * eased,
            lift: self.from.lift + (self.target.lift - self.from.lift) * eased,
        }
    }

    pub fn retarget(&mut self, target: CardPose, duration: Duration, now: Instant) {
        if self.target == target { return; }
        self.from = self.value(now);
        self.target = target;
        self.started = now;
        self.duration = duration;
        self.final_frame = true;
    }

    // Position follows the hand exactly. Only the lift eases in, and repeated
    // mouse events must not restart that easing or add a positional lag.
    pub fn follow(&mut self, target: CardPose, now: Instant) {
        self.from.x = target.x;
        self.from.y = target.y;
        self.target.x = target.x;
        self.target.y = target.y;
        self.retarget(target, REORDER_DURATION, now);
    }

    pub fn active(&self, now: Instant) -> bool {
        self.from != self.target && now.saturating_duration_since(self.started) < self.duration
    }

    pub fn needs_frame(&self, now: Instant) -> bool {
        self.active(now) || self.final_frame
    }

    // Return the final frame once as well, so the last moving pixels and shadow
    // are erased even when the timer arrives after the animation has ended.
    pub fn take_redraw(&mut self, now: Instant) -> bool {
        let active = self.active(now);
        let redraw = self.needs_frame(now);
        if !active { self.final_frame = false; }
        redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_reorder_starts_at_the_current_visual_position() {
        let now = Instant::now();
        let mut motion = CardMotion::resting(CardPose::default(), now);
        motion.retarget(CardPose { x: 140.0, y: 150.0, lift: 0.0 }, REORDER_DURATION, now);
        let halfway = now + REORDER_DURATION / 2;
        let before = motion.value(halfway);
        assert!(before.x > 0.0 && before.x < 140.0);
        motion.retarget(CardPose { x: -140.0, y: 0.0, lift: 0.0 }, REORDER_DURATION, halfway);
        assert_eq!(motion.value(halfway), before);
        assert_eq!(motion.value(halfway + REORDER_DURATION), motion.target);
    }

    #[test]
    fn mouse_follow_has_no_lag_and_does_not_restart_lift() {
        let now = Instant::now();
        let mut motion = CardMotion::resting(CardPose::default(), now);
        motion.follow(CardPose { x: 30.0, y: 40.0, lift: 1.0 }, now);
        let halfway = now + REORDER_DURATION / 2;
        let lift = motion.value(halfway).lift;
        motion.follow(CardPose { x: 130.0, y: 240.0, lift: 1.0 }, halfway);
        assert_eq!(motion.value(halfway), CardPose { x: 130.0, y: 240.0, lift });
        assert_eq!(motion.value(now + REORDER_DURATION).lift, 1.0);
    }

    #[test]
    fn release_lands_from_the_cursor_position_and_repaints_the_last_frame_once() {
        let now = Instant::now();
        let start = CardPose { x: 93.0, y: 76.0, lift: 1.0 };
        let mut motion = CardMotion::resting(start, now);
        motion.retarget(CardPose { x: 140.0, y: 150.0, lift: 0.0 }, LAND_DURATION, now);
        assert_eq!(motion.value(now), start);
        for elapsed in [0, 50, 100, 150, 230] {
            let pose = motion.value(now + Duration::from_millis(elapsed));
            assert!((start.x..=140.0).contains(&pose.x));
            assert!((start.y..=150.0).contains(&pose.y));
            assert!((0.0..=1.0).contains(&pose.lift));
        }
        let finished = now + LAND_DURATION + Duration::from_millis(20);
        assert!(!motion.active(finished));
        assert!(motion.needs_frame(finished));
        assert!(motion.take_redraw(finished));
        assert!(!motion.needs_frame(finished));
        assert!(!motion.take_redraw(finished));
        assert_eq!(motion.value(finished), motion.target);
    }

    #[test]
    fn identical_targets_do_not_extend_animation_time() {
        let now = Instant::now();
        let mut motion = CardMotion::resting(CardPose::default(), now);
        let target = CardPose { x: 100.0, y: 0.0, lift: 0.0 };
        motion.retarget(target, REORDER_DURATION, now);
        motion.retarget(target, REORDER_DURATION, now + REORDER_DURATION / 2);
        assert_eq!(motion.value(now + REORDER_DURATION), target);
        assert!(!motion.active(now + REORDER_DURATION));
    }
}
