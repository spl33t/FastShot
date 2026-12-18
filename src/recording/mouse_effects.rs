use super::Region;
use std::{collections::VecDeque, time::Instant};

const PRESS_SECONDS: f32 = 0.10;
const RELEASE_SECONDS: f32 = 0.42;
const MAX_RELEASES: usize = 32;

#[derive(Clone, Copy)]
pub(super) enum Button {
    Left,
    Right,
    Middle,
}
impl Button {
    fn index(self) -> usize {
        self as usize
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Left => [168, 102, 255],
            Self::Right => [255, 158, 55],
            Self::Middle => [48, 190, 255],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Halo {
    position: [i32; 2],
    color: [u8; 3],
    radius: f32,
    opacity: f32,
}
impl Halo {
    fn pressed(button: Button, position: [i32; 2], seconds: f32) -> Self {
        let progress = (seconds / PRESS_SECONDS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        Self {
            position,
            color: button.color(),
            radius: 20.0 - 6.0 * eased,
            opacity: 0.42 + 0.36 * eased,
        }
    }
}

struct Release {
    started: Instant,
    from: Halo,
}
impl Release {
    fn sample(&self, now: Instant) -> Option<Halo> {
        let progress = now.saturating_duration_since(self.started).as_secs_f32() / RELEASE_SECONDS;
        if progress >= 1.0 {
            return None;
        }
        let eased = 1.0 - (1.0 - progress).powi(3);
        Some(Halo {
            radius: self.from.radius + (34.0 - self.from.radius) * eased,
            opacity: self.from.opacity * (1.0 - progress).powi(2),
            ..self.from
        })
    }
}

/// Input callbacks update this small model; pixel rendering never holds its lock.
/// Release starts from the actual press phase, including clicks shorter than a frame.
pub(super) struct Effects {
    enabled: bool,
    position: Option<[i32; 2]>,
    color: [u8; 3],
    held: [Option<Instant>; 3],
    releases: VecDeque<Release>,
}
impl Default for Effects {
    fn default() -> Self {
        Self {
            enabled: true,
            position: None,
            color: Button::Left.color(),
            held: [None; 3],
            releases: VecDeque::new(),
        }
    }
}
impl Effects {
    pub fn pointer(&mut self, position: [i32; 2]) {
        self.position = Some(position);
    }

    pub fn press(&mut self, button: Button, position: [i32; 2], now: Instant) {
        self.pointer(position);
        if self.enabled && self.held[button.index()].is_none() {
            self.held[button.index()] = Some(now);
            self.color = button.color();
        }
    }

    pub fn release(&mut self, button: Button, position: [i32; 2], now: Instant) {
        self.pointer(position);
        if let Some(started) = self.held[button.index()].take() {
            // Bound history even if encoding stalls or a device produces a click burst.
            if self.releases.len() == MAX_RELEASES {
                self.releases.pop_front();
            }
            self.releases.push_back(Release {
                started: now,
                from: Halo::pressed(
                    button,
                    position,
                    now.saturating_duration_since(started).as_secs_f32(),
                ),
            });
        }
    }

    pub fn pause(&mut self, paused: bool) {
        self.enabled = !paused;
        self.held = [None; 3];
        self.releases.clear();
    }

    pub fn sample(&mut self, now: Instant) -> Vec<Halo> {
        self.releases
            .retain(|release| release.sample(now).is_some());
        if !self.enabled {
            return Vec::new();
        }
        let mut halos = Vec::with_capacity(4 + self.releases.len());
        if let Some(position) = self.position {
            halos.push(Halo {
                position,
                color: self.color,
                radius: 20.0,
                opacity: 0.22,
            });
            for button in [Button::Left, Button::Right, Button::Middle] {
                if let Some(started) = self.held[button.index()] {
                    halos.push(Halo::pressed(
                        button,
                        position,
                        now.saturating_duration_since(started).as_secs_f32(),
                    ));
                }
            }
        }
        halos.extend(
            self.releases
                .iter()
                .filter_map(|release| release.sample(now)),
        );
        halos
    }
}

/// Blend only the small halo bounds into BGRA, clipped to content rather than MP4 padding.
pub(super) fn composite(frame: &mut [u8], stride: u32, region: Region, halos: &[Halo]) {
    if stride == 0 {
        return;
    }
    let width = region.width.min(stride) as i64;
    let height = (region.height as usize).min(frame.len() / (stride as usize * 4)) as i64;
    for halo in halos {
        let x = halo.position[0] as i64 - region.x as i64;
        let y = halo.position[1] as i64 - region.y as i64;
        let reach = (halo.radius + 5.0).ceil() as i64;
        for py in (y - reach).max(0)..(y + reach + 1).min(height) {
            for px in (x - reach).max(0)..(x + reach + 1).min(width) {
                let distance = ((px - x) as f32).hypot((py - y) as f32);
                let edge_distance = (distance - halo.radius).abs();
                let ring = (1.0 - edge_distance / 1.4).clamp(0.0, 1.0);
                let glow = (1.0 - edge_distance / 5.0).clamp(0.0, 1.0).powi(2) * 0.18;
                let fill = (halo.radius - distance).clamp(0.0, 1.0) * 0.28;
                let alpha = (ring + glow + fill).min(1.0) * halo.opacity;
                if alpha <= 0.0 {
                    continue;
                }
                let offset = (py as usize * stride as usize + px as usize) * 4;
                for (channel, color) in halo.color.into_iter().rev().enumerate() {
                    let old = frame[offset + channel] as f32;
                    frame[offset + channel] = (old + (color as f32 - old) * alpha).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn release_continues_the_press_at_any_point_in_its_animation() {
        for hold_ms in [0, 4, 33, 75, 100, 5_000] {
            let start = Instant::now();
            let release = start + Duration::from_millis(hold_ms);
            let mut effects = Effects::default();
            effects.press(Button::Left, [50, 60], start);
            let before = effects.sample(release)[1];
            effects.release(Button::Left, [50, 60], release);
            let after = effects.sample(release)[1];
            assert_eq!(before, after, "release after {hold_ms} ms must not jump");
            let expanding = effects.sample(release + Duration::from_millis(80))[1];
            assert!(expanding.radius > after.radius && expanding.opacity < after.opacity);
            assert_eq!(effects.sample(release + Duration::from_secs(1)).len(), 1);
        }
    }

    #[test]
    fn dragging_follows_the_pointer_and_each_button_releases_independently() {
        let start = Instant::now();
        let mut effects = Effects::default();
        effects.press(Button::Left, [-400, 50], start);
        effects.press(Button::Right, [-400, 50], start);
        effects.press(Button::Middle, [-400, 50], start);
        effects.pointer([-300, 120]);
        let held = effects.sample(start + Duration::from_secs(5));
        assert_eq!(held.len(), 4);
        assert!(held.iter().all(|halo| halo.position == [-300, 120]));
        assert_ne!(held[1].color, held[2].color);
        assert_ne!(held[2].color, held[3].color);
        effects.release(Button::Left, [-300, 120], start + Duration::from_secs(5));
        effects.pointer([-250, 140]);
        let released = effects.sample(start + Duration::from_millis(5_020));
        assert_eq!(released[1].color, Button::Right.color());
        assert_eq!(released[1].position, [-250, 140]);
        assert_eq!(released[3].position, [-300, 120]);
        assert_eq!(effects.sample(start + Duration::from_secs(6)).len(), 3);
    }

    #[test]
    fn quick_clicks_survive_between_frames_and_paused_input_does_not_leak() {
        let start = Instant::now();
        let mut effects = Effects::default();
        for offset in [1, 8] {
            effects.press(
                Button::Left,
                [30, 40],
                start + Duration::from_millis(offset),
            );
            effects.release(
                Button::Left,
                [30, 40],
                start + Duration::from_millis(offset + 2),
            );
        }
        assert_eq!(effects.sample(start + Duration::from_millis(33)).len(), 3);
        effects.pause(true);
        effects.press(Button::Right, [30, 40], start);
        effects.release(Button::Right, [30, 40], start);
        assert!(effects.sample(start).is_empty());
        effects.pause(false);
        assert_eq!(effects.sample(start).len(), 1);
        for _ in 0..100 {
            effects.press(Button::Middle, [30, 40], start);
            effects.release(Button::Middle, [30, 40], start);
        }
        assert_eq!(effects.sample(start).len(), MAX_RELEASES + 1);
    }

    #[test]
    fn rendering_preserves_bgra_alpha_negative_origins_and_odd_size_padding() {
        let region = Region {
            x: -300,
            y: -200,
            width: 61,
            height: 51,
        };
        let mut effects = Effects::default();
        let start = Instant::now();
        effects.press(Button::Right, [-300, -200], start);
        let halos = effects.sample(start + Duration::from_secs(1));
        let mut frame = vec![0_u8; 62 * 52 * 4];
        composite(&mut frame, 62, region, &halos);
        assert!(
            frame[2] > frame[1] && frame[1] > frame[0],
            "orange must remain orange in BGRA"
        );
        assert!(frame.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0));
        for y in 0..52 {
            assert_eq!(&frame[(y * 62 + 61) * 4..(y * 62 + 62) * 4], &[0; 4]);
        }
        assert!(frame[51 * 62 * 4..].iter().all(|byte| *byte == 0));
        assert_eq!(&frame[(50 * 62 + 60) * 4..(50 * 62 + 61) * 4], &[0; 4]);
        let untouched = frame.clone();
        effects.pointer([i32::MAX, i32::MIN]);
        // Release at the new position so no old held halo remains inside the frame.
        effects.release(Button::Right, [i32::MAX, i32::MIN], start);
        composite(&mut frame, 62, region, &effects.sample(start));
        assert_eq!(frame, untouched);
    }
}
