//! Page CUSUM detector for slow-motion playback on a starved progressive stream.
//!
//! When a progressive (direct-play / remux) stream's link is slower than the file bitrate,
//! Starfish's decoder/sink can drain its queues and play in slow motion rather than pausing cleanly.
//! `ClockDebt` tracks the cumulative shortfall between wall-clock elapsed time and media-position
//! progress, firing once debt reaches `DEBT_THRESHOLD_NS` (100 ms) with slack `k = 0.05`.
//! Whenever the application video queue holds more than 1 MiB, the link is ahead of the decoder
//! and any accumulated debt resets.

/// 5% slack (`k = 0.05`) absorbs normal 5 Hz position-callback jitter.
const SLACK_DENOM: i64 = 20;

/// Cumulative debt threshold (`h = 100 ms`).
pub(crate) const DEBT_THRESHOLD_NS: i64 = 100_000_000;

/// App video queue depth above which link starvation is disproven (1 MiB).
pub(crate) const QUEUE_RESET_BYTES: i64 = 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ClockDebt {
    prev_pos_ns: Option<i64>,
    prev_wall_ns: Option<u64>,
    debt_ns: i64,
}

impl ClockDebt {
    pub(crate) const fn new() -> Self {
        Self {
            prev_pos_ns: None,
            prev_wall_ns: None,
            debt_ns: 0,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.prev_pos_ns = None;
        self.prev_wall_ns = None;
        self.debt_ns = 0;
    }

    #[cfg(test)]
    pub(crate) fn debt_ns(&self) -> i64 {
        self.debt_ns
    }

    /// Record one native position sample `(pos_ns, wall_ns)` with the current app video queue depth
    /// in bytes. Returns `true` when cumulative clock debt reaches [`DEBT_THRESHOLD_NS`].
    pub(crate) fn step(&mut self, pos_ns: i64, wall_ns: u64, video_queued_bytes: i64) -> bool {
        if video_queued_bytes > QUEUE_RESET_BYTES {
            self.debt_ns = 0;
            self.prev_pos_ns = Some(pos_ns);
            self.prev_wall_ns = Some(wall_ns);
            return false;
        }
        let (Some(prev_pos), Some(prev_wall)) = (self.prev_pos_ns, self.prev_wall_ns) else {
            self.prev_pos_ns = Some(pos_ns);
            self.prev_wall_ns = Some(wall_ns);
            return false;
        };
        if pos_ns < prev_pos {
            self.debt_ns = 0;
            self.prev_pos_ns = Some(pos_ns);
            self.prev_wall_ns = Some(wall_ns);
            return false;
        }
        if wall_ns <= prev_wall {
            return self.debt_ns >= DEBT_THRESHOLD_NS;
        }
        let dt_wall = (wall_ns - prev_wall).min(i64::MAX as u64) as i64;
        let dt_pos = pos_ns.saturating_sub(prev_pos);
        self.prev_pos_ns = Some(pos_ns);
        self.prev_wall_ns = Some(wall_ns);

        let slack = dt_wall / SLACK_DENOM;
        let delta = dt_wall.saturating_sub(dt_pos).saturating_sub(slack);
        self.debt_ns = self.debt_ns.saturating_add(delta).max(0);
        self.debt_ns >= DEBT_THRESHOLD_NS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK_NS: u64 = 200_000_000; // 200 ms

    #[test]
    fn healthy_realtime_playback_never_fires() {
        let mut debt = ClockDebt::new();
        let mut pos = 1_000_000_000i64;
        let mut wall = 10_000_000_000u64;
        assert!(!debt.step(pos, wall, 0));

        // 1.0x with +/- 4% jitter (within k = 5% slack)
        let deltas = [192_000_000i64, 208_000_000, 195_000_000, 205_000_000];
        for _ in 0..10 {
            for &dp in &deltas {
                wall += TICK_NS;
                pos += dp;
                assert!(!debt.step(pos, wall, 0));
            }
        }
        assert_eq!(debt.debt_ns(), 0);
    }

    #[test]
    fn slow_motion_accumulates_debt_and_fires_at_100ms() {
        let mut debt = ClockDebt::new();
        let mut pos = 0i64;
        let mut wall = 1_000_000_000u64;
        assert!(!debt.step(pos, wall, 512 * 1024));

        // 0.8x playback: each 200ms wall tick advances media by 160ms.
        // shortfall = 40ms, slack = 10ms, net = +30ms/tick.
        // Ticks: 30ms, 60ms, 90ms, 120ms (>= 100ms -> fires on 4th tick).
        for tick in 1..=3 {
            wall += TICK_NS;
            pos += 160_000_000;
            assert!(!debt.step(pos, wall, 512 * 1024), "tick {tick} should not fire yet");
        }
        wall += TICK_NS;
        pos += 160_000_000;
        assert!(debt.step(pos, wall, 512 * 1024), "4th tick reaches 120ms >= 100ms");
    }

    #[test]
    fn video_queue_above_1mib_resets_debt() {
        let mut debt = ClockDebt::new();
        assert!(!debt.step(0, 1_000_000_000, 0));
        // Accumulate 90ms of debt (one 200ms tick at 0.5x: 100ms - 10ms = 90ms).
        assert!(!debt.step(100_000_000, 1_200_000_000, 0));
        assert_eq!(debt.debt_ns(), 90_000_000);

        // Video queue > 1 MiB resets debt even if the tick was slow.
        assert!(!debt.step(150_000_000, 1_400_000_000, QUEUE_RESET_BYTES + 1));
        assert_eq!(debt.debt_ns(), 0);

        // Next slow tick starts from 0, not 90ms, so it does not fire.
        assert!(!debt.step(250_000_000, 1_600_000_000, 0));
        assert_eq!(debt.debt_ns(), 90_000_000);
    }

    #[test]
    fn backward_position_or_reset_clears_debt() {
        let mut debt = ClockDebt::new();
        assert!(!debt.step(1_000_000_000, 1_000_000_000, 0));
        assert!(!debt.step(1_100_000_000, 1_200_000_000, 0));
        assert_eq!(debt.debt_ns(), 90_000_000);

        // Seek backward clears debt.
        assert!(!debt.step(500_000_000, 1_400_000_000, 0));
        assert_eq!(debt.debt_ns(), 0);

        // Accumulate again, then explicit reset().
        assert!(!debt.step(600_000_000, 1_600_000_000, 0));
        assert_eq!(debt.debt_ns(), 90_000_000);
        debt.reset();
        assert_eq!(debt.debt_ns(), 0);
    }
}
