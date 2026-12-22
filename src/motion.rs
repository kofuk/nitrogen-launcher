//! Carousel coordinates are in item spacings, independent of output scale.
use crate::{Launcher, Slide};
use slint::{ComponentHandle, Model, Timer, TimerMode, VecModel};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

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

/// Timing for icons sliding in from the right edge.
struct Pace {
    /// Frequency of a critically damped spring, so icons do not overshoot.
    frequency: f64,
    /// Extra wait for each icon to the right of the first visible one.
    stagger: Duration,
}

const STARTUP: Pace = Pace {
    frequency: 14.,
    stagger: Duration::from_millis(60),
};
const RETURN: Pace = Pace {
    frequency: 24.,
    stagger: Duration::from_millis(20),
};

// Icons further than this from the selection are fully transparent.
const HORIZON: i32 = 3;

struct Entrance {
    icons: Vec<(Duration, Carousel)>,
}

impl Entrance {
    fn new(count: usize, selected: i32, pace: &Pace) -> Self {
        let place = |index: i32| (index - selected).clamp(-HORIZON, HORIZON);
        let icons = (0..count as i32)
            .map(|index| {
                let mut scroll = Spring::new(pace.frequency * pace.frequency, 2. * pace.frequency);
                scroll.position = f64::from(HORIZON - place(index).min(0));
                let icon = Carousel {
                    scroll,
                    ..Default::default()
                };
                (pace.stagger * (place(index) - place(0)) as u32, icon)
            })
            .collect();
        Self { icons }
    }

    fn slides(&self) -> Vec<Slide> {
        self.icons
            .iter()
            .map(|(_, icon)| Slide {
                offset: icon.scroll.position as f32,
                stretch: icon.shape.position as f32,
            })
            .collect()
    }

    /// Returns false once every icon is at rest.
    fn advance(&mut self, elapsed: Duration) -> bool {
        let mut moving = false;
        for (delay, icon) in &mut self.icons {
            let remaining = elapsed.saturating_sub(*delay);
            *delay = delay.saturating_sub(elapsed);
            moving |= icon.update(0, true, remaining).is_some();
        }
        moving
    }
}

/// Slides the icons in at startup and whenever the launcher returns to the front.
struct Stage {
    entrance: Option<Entrance>,
    pace: Pace,
    slides: Rc<VecModel<Slide>>,
}

impl Stage {
    fn new(launcher: &Launcher) -> Self {
        let slides = Rc::new(VecModel::default());
        launcher.set_slides(slides.clone().into());
        Self {
            entrance: None,
            pace: STARTUP,
            slides,
        }
    }

    fn update(&mut self, ui: &Launcher, animated: bool, elapsed: Duration) {
        if ui.get_background_session() || ui.get_playing() {
            if ui.get_entered() {
                // Hide the icons now so that they are not visible before sliding in again.
                ui.set_entered(false);
                self.pace = RETURN;
            }
            return;
        }
        if !ui.get_entered() {
            let count = ui.get_apps().row_count();
            if count == 0 {
                return;
            }
            self.entrance = Some(Entrance::new(count, ui.get_selected(), &self.pace));
            ui.set_entered(true);
        } else if let Some(entrance) = &mut self.entrance
            && !entrance.advance(elapsed)
        {
            self.entrance = None;
            self.slides.clear();
        }
        if !animated {
            self.entrance = None;
            self.slides.clear();
        }
        if let Some(entrance) = &self.entrance {
            self.slides.set_vec(entrance.slides());
        }
    }
}

pub fn animate(launcher: &Launcher) -> Timer {
    let mut home = Carousel::default();
    let mut settings = Carousel::default();
    let mut stage = Stage::new(launcher);
    let weak = launcher.as_weak();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(ui) = weak.upgrade() else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(last);
        last = now;
        let animated = ui.get_preferences().animations;
        stage.update(&ui, animated, elapsed);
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
    fn icons_enter_in_order_without_overshooting() {
        for (pace, limit) in [(STARTUP, 1000), (RETURN, 600)] {
            let mut entrance = Entrance::new(6, 2, &pace);
            // Every icon starts beyond the visible range.
            for (index, slide) in entrance.slides().iter().enumerate() {
                assert!(index as f32 - 2. + slide.offset >= HORIZON as f32);
            }
            let frame = Duration::from_millis(16);
            let mut near = [None; 6];
            for step in 0..200 {
                entrance.advance(frame);
                for (index, slide) in entrance.slides().iter().enumerate() {
                    assert!(slide.offset > -0.01);
                    if slide.offset < 0.05 {
                        near[index].get_or_insert(step * 16);
                    }
                }
            }
            assert!(!entrance.advance(frame));
            assert!(near.is_sorted(), "{near:?}");
            assert!(near[5].unwrap() < limit, "{near:?}");
        }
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
