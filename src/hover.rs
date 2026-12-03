use std::time::{Duration, Instant};

pub const SETTLE: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverEvent {
    Settled { x: i32, y: i32 },
    HoverStarted { x: i32, y: i32 },
    HoverEnded,
}

/// Hover timing with jitter tolerance. Call [`HoverDetector::poll`] with a virtual clock.
pub struct HoverDetector {
    hover_threshold: Duration,
    jitter_px: i32,
    anchor_x: i32,
    anchor_y: i32,
    anchor_at: Option<Instant>,
    settled_sent: bool,
    hover_sent: bool,
}

impl HoverDetector {
    pub fn new(hover_threshold: Duration, jitter_px: i32) -> Self {
        Self {
            hover_threshold: hover_threshold.max(SETTLE),
            jitter_px: jitter_px.max(0),
            anchor_x: i32::MIN,
            anchor_y: i32::MIN,
            anchor_at: None,
            settled_sent: false,
            hover_sent: false,
        }
    }

    pub fn update_settings(&mut self, hover_threshold: Duration, jitter_px: i32) {
        self.hover_threshold = hover_threshold.max(SETTLE);
        self.jitter_px = jitter_px.max(0);
    }

    /// Returns `HoverEnded` when a previously fired hover is broken by movement.
    pub fn on_move(&mut self, x: i32, y: i32, now: Instant) -> Option<HoverEvent> {
        let dx = (x as i64 - self.anchor_x as i64).abs();
        let dy = (y as i64 - self.anchor_y as i64).abs();
        if dx <= self.jitter_px as i64 && dy <= self.jitter_px as i64 {
            return None;
        }
        self.anchor_x = x;
        self.anchor_y = y;
        self.anchor_at = Some(now);
        self.settled_sent = false;
        let ended = self.hover_sent;
        self.hover_sent = false;
        ended.then_some(HoverEvent::HoverEnded)
    }

    pub fn poll(&mut self, now: Instant) -> Option<HoverEvent> {
        let started = self.anchor_at?;
        let elapsed = now.saturating_duration_since(started);
        if !self.settled_sent && elapsed >= SETTLE {
            self.settled_sent = true;
            return Some(HoverEvent::Settled {
                x: self.anchor_x,
                y: self.anchor_y,
            });
        }
        if self.settled_sent && !self.hover_sent && elapsed >= self.hover_threshold {
            self.hover_sent = true;
            return Some(HoverEvent::HoverStarted {
                x: self.anchor_x,
                y: self.anchor_y,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_does_not_reset_the_timer() {
        let start = Instant::now();
        let mut det = HoverDetector::new(Duration::from_millis(400), 8);
        assert!(det.on_move(10, 10, start).is_none());
        assert!(det.on_move(14, 12, start + Duration::from_millis(30)).is_none());
        assert!(matches!(
            det.poll(start + Duration::from_millis(60)),
            Some(HoverEvent::Settled { x: 10, y: 10 })
        ));
    }

    #[test]
    fn movement_after_hover_emits_ended_and_restarts() {
        let start = Instant::now();
        let mut det = HoverDetector::new(Duration::from_millis(100), 2);
        det.on_move(0, 0, start);
        assert!(det.poll(start + SETTLE).is_some());
        assert!(matches!(
            det.poll(start + Duration::from_millis(100)),
            Some(HoverEvent::HoverStarted { .. })
        ));
        assert_eq!(
            det.on_move(20, 0, start + Duration::from_millis(150)),
            Some(HoverEvent::HoverEnded)
        );
        assert!(det.poll(start + Duration::from_millis(150) + SETTLE).is_some());
    }
}
