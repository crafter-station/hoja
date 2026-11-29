use std::time::{Duration, Instant};

pub const BURST_REPEAT_MS: u64 = 150;
pub const BURST_SETTLE_MS: u64 = 120;

#[derive(Default, Debug)]
pub struct BurstGate {
    last_nav: Option<Instant>,
    settle_at: Option<Instant>,
    deferred: bool,
}

impl BurstGate {
    pub fn on_nav_key(&mut self, now: Instant, is_repeat: bool) -> bool {
        let within_repeat_window = self
            .last_nav
            .is_some_and(|last| now.saturating_duration_since(last) < repeat_window());
        let defer = is_repeat || within_repeat_window;

        self.last_nav = Some(now);
        if defer {
            self.deferred = true;
            self.settle_at = Some(now + settle_delay());
        }
        defer
    }

    pub fn render_allowed(&self, now: Instant) -> bool {
        !self.deferred || self.settle_at.is_some_and(|settle_at| settle_at <= now)
    }

    pub fn take_settled(&mut self, now: Instant) -> bool {
        if self.deferred && self.settle_at.is_some_and(|settle_at| settle_at <= now) {
            self.deferred = false;
            self.settle_at = None;
            return true;
        }
        false
    }

    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        if !self.deferred {
            return None;
        }
        self.settle_at
            .map(|settle_at| settle_at.saturating_duration_since(now))
    }

    pub fn reset(&mut self) {
        self.last_nav = None;
        self.settle_at = None;
        self.deferred = false;
    }
}

fn repeat_window() -> Duration {
    Duration::from_millis(BURST_REPEAT_MS)
}

fn settle_delay() -> Duration {
    Duration::from_millis(BURST_SETTLE_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn first_nav_key_renders_immediately() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        assert!(!gate.on_nav_key(base, false));
        assert!(gate.render_allowed(base));
        assert_eq!(gate.wake_in(base), None);
        assert!(!gate.take_settled(at(base, 10_000)));
    }

    #[test]
    fn repeat_at_100ms_defers() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        assert!(!gate.on_nav_key(base, false));
        assert!(gate.on_nav_key(at(base, 100), false));
        assert!(!gate.render_allowed(at(base, 100)));
        assert_eq!(
            gate.wake_in(at(base, 100)),
            Some(Duration::from_millis(BURST_SETTLE_MS))
        );
    }

    #[test]
    fn key_after_window_does_not_defer() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        assert!(!gate.on_nav_key(base, false));
        assert!(!gate.on_nav_key(at(base, 200), false));
        assert!(gate.render_allowed(at(base, 200)));
    }

    #[test]
    fn repeat_flag_always_defers() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        assert!(!gate.on_nav_key(base, false));
        assert!(gate.on_nav_key(at(base, 1_000), true));
        assert!(!gate.render_allowed(at(base, 1_000)));
    }

    #[test]
    fn settle_fires_once_when_timer_elapses() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        gate.on_nav_key(base, false);
        gate.on_nav_key(at(base, 100), false);

        assert!(!gate.render_allowed(at(base, 219)));
        assert!(!gate.take_settled(at(base, 219)));

        assert!(gate.render_allowed(at(base, 220)));
        assert!(gate.take_settled(at(base, 220)));
        assert!(!gate.take_settled(at(base, 221)));
        assert_eq!(gate.wake_in(at(base, 220)), None);
    }

    #[test]
    fn wake_in_reports_remaining_settle_time() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        gate.on_nav_key(base, false);
        gate.on_nav_key(at(base, 100), false);

        assert_eq!(
            gate.wake_in(at(base, 100)),
            Some(Duration::from_millis(120))
        );
        assert_eq!(gate.wake_in(at(base, 170)), Some(Duration::from_millis(50)));
        assert_eq!(gate.wake_in(at(base, 400)), Some(Duration::ZERO));
    }

    #[test]
    fn reset_clears_pending_state() {
        let base = Instant::now();
        let mut gate = BurstGate::default();

        gate.on_nav_key(base, false);
        gate.on_nav_key(at(base, 10), false);
        assert!(!gate.render_allowed(at(base, 10)));

        gate.reset();
        assert!(gate.render_allowed(at(base, 10)));
        assert_eq!(gate.wake_in(at(base, 10)), None);
        assert!(!gate.take_settled(at(base, 10_000)));

        assert!(!gate.on_nav_key(at(base, 20), false));
    }
}
