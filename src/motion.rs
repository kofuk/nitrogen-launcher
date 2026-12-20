//! Carousel coordinates are in item spacings, independent of output scale.
use crate::Launcher;
use slint::{ComponentHandle, Timer, TimerMode};
use std::time::{Duration, Instant};

struct Spring {
    position: f64,
    velocity: f64,
    target: f64,
    stiffness: f64,
    damping: f64,
}

impl Spring {
    fn new(stiffness: f64, damping: f64) -> Self {
        Self {
            position: 0.,
            velocity: 0.,
            target: 0.,
            stiffness,
            damping,
        }
    }

    fn step(&mut self, dt: f64) {
        // Unit mass, semi-implicit Euler.
        let acceleration =
            self.stiffness * (self.target - self.position) - self.damping * self.velocity;
        self.velocity += acceleration * dt;
        self.position += self.velocity * dt;
    }

    fn settled(&self) -> bool {
        (self.target - self.position).abs() < 0.0001 && self.velocity.abs() < 0.001
    }
}

struct Carousel {
    scroll: Spring,
    shape: Spring,
}

impl Default for Carousel {
    fn default() -> Self {
        Self {
            scroll: Spring::new(320., 17.),
            shape: Spring::new(1100., 32.),
        }
    }
}

impl Carousel {
    fn advance(&mut self, elapsed: Duration) {
        let mut remaining = elapsed.as_secs_f64().min(1.);
        while remaining > 0. {
            let dt = remaining.min(0.004);
            let speed = self.scroll.velocity.abs();
            self.scroll.step(dt);
            let next = self.scroll.velocity.abs();
            // The second spring stretches along the travel axis and compresses
            // under braking. Neither spring loses momentum when retargeted.
            let braking = ((speed - next) / dt).max(0.);
            self.shape.target = 0.105 * (next / 10.).tanh() - 0.14 * (braking / 100.).tanh();
            self.shape.step(dt);
            remaining -= dt;
        }
    }

    fn update(&mut self, index: i32, animated: bool, elapsed: Duration) -> Option<(f32, f32)> {
        self.scroll.target = f64::from(index);
        if self.scroll.settled() && self.shape.settled() {
            return None;
        }
        if animated {
            self.advance(elapsed);
        } else {
            self.scroll.position = self.scroll.target;
            self.scroll.velocity = 0.;
            self.shape = Spring::new(1100., 32.);
        }
        Some((self.scroll.position as f32, self.shape.position as f32))
    }
}

pub fn animate(launcher: &Launcher) -> Timer {
    let mut home = Carousel::default();
    let mut settings = Carousel::default();
    let weak = launcher.as_weak();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(ui) = weak.upgrade() else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(last);
        last = now;
        let animated = ui.get_preferences().animations;
        if let Some((position, stretch)) = home.update(ui.get_selected(), animated, elapsed) {
            ui.set_scroll_position(position);
            ui.set_stretch(stretch);
        }
        let open = ui.get_configuring();
        let row = if open { ui.get_settings_row() } else { 0 };
        if let Some((position, stretch)) = settings.update(row, open && animated, elapsed) {
            ui.set_settings_position(position);
            ui.set_settings_stretch(stretch);
        }
    });
    timer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_motion_is_independent_and_can_snap_back_on_close() {
        let mut home = Carousel::default();
        let mut settings = Carousel::default();
        let frame = Duration::from_millis(16);
        assert_eq!(home.update(3, false, frame), Some((3., 0.)));
        let (position, stretch) = settings.update(1, true, frame).unwrap();
        assert!(position > 0. && position < 1. && stretch > 0.);
        assert_eq!(settings.update(0, false, frame), Some((0., 0.)));
        assert_eq!(home.update(3, true, frame), None);
        assert_eq!(home.scroll.position, 3.);
    }

    #[test]
    fn reversal_preserves_momentum_and_settles() {
        let mut m = Carousel::default();
        m.scroll.target = 1.;
        m.advance(Duration::from_millis(60));
        assert!(m.shape.position > 0.);
        m.scroll.target = 2.;
        m.advance(Duration::from_millis(40));
        let before = m.scroll.position;
        m.scroll.target = 0.;
        m.advance(Duration::from_millis(4));
        assert!(m.scroll.position > before);
        m.advance(Duration::from_secs(1));
        m.advance(Duration::from_secs(1));
        assert!(m.scroll.settled() && m.shape.settled());
    }

    #[test]
    fn substeps_produce_stretch_compression_and_rebound() {
        let mut m = Carousel::default();
        m.scroll.target = 1.;
        let mut samples = Vec::new();
        for _ in 0..100 {
            m.advance(Duration::from_millis(4));
            samples.push(m.shape.position);
        }
        let low = samples.iter().position(|v| *v < -0.01).unwrap();
        assert!(samples[..low].iter().any(|v| *v > 0.01));
        assert!(samples[low..].iter().any(|v| *v > 0.001));
        let mut other = Carousel::default();
        other.scroll.target = 1.;
        other.advance(Duration::from_millis(400));
        assert!((other.scroll.position - m.scroll.position).abs() < 1e-8);
    }
}
