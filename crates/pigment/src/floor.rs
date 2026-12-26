//! The blend-aware contrast floor, ported 1:1 from theme.sh's
//! PALETTE_FLOOR_PY (reviewer-hardened; see theme/theme.sh lines 591-663 in
//! snaraj/dotfiles). The original text-floor semantics are retained:
//!
//! - effective background = opacity * palette bg + (1 - opacity) * wallpaper
//!   average, per channel, rounded;
//! - a color below the floor takes the SMALLEST binary-search mix toward
//!   whichever of white/black can ACHIEVABLY reach the floor (choosing by
//!   background lightness alone picked the wrong side on mid-tones and
//!   shipped 2.3:1 under a 4.5 request — the proven bug);
//! - when neither endpoint reaches it, the strongest endpoint wins rather
//!   than silently keeping an unreadable color;
//! - slots 1-15 and the foreground are floored; slot 0 (the background)
//!   never is. The cursor now receives the same floor as text.
//!
//! One deliberate difference: rounding uses Rust's round-half-away-from-zero
//! where Python used round-half-even. Off-by-one on exact .5 midpoints only;
//! the floor invariant (documented above, tested below) is unaffected.

use crate::{Palette, Rgb};

const ITERATIONS: u32 = 24;

/// An estimated background for a translucent terminal over the image average:
/// `opacity * palette_bg + (1 - opacity) * wallpaper_avg`. At opacity 1.0
/// this reduces to the palette background itself.
pub fn effective_background(palette_bg: Rgb, opacity: f64, wallpaper_avg: Rgb) -> Rgb {
    let blend =
        |b: u8, w: u8| (opacity * f64::from(b) + (1.0 - opacity) * f64::from(w)).round() as u8;
    Rgb {
        r: blend(palette_bg.r, wallpaper_avg.r),
        g: blend(palette_bg.g, wallpaper_avg.g),
        b: blend(palette_bg.b, wallpaper_avg.b),
    }
}

/// Smallest mix toward `target` that reaches `floor` against fixed background luminance, or None
/// when even the endpoint itself cannot.
fn solve(c: Rgb, target: Rgb, background: (f64, f64), floor: f64) -> Option<(f64, Rgb)> {
    if contrast(target, background) < floor {
        return None;
    }
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..ITERATIONS {
        let m = (lo + hi) / 2.0;
        if contrast(c.mix(target, m), background) >= floor {
            hi = m;
        } else {
            lo = m;
        }
    }
    Some((hi, c.mix(target, hi)))
}

pub(crate) fn floor_color(c: Rgb, eff: Rgb, floor: f64) -> Rgb {
    floor_luminance(c, eff.luminance(), floor)
}

// The background stays fixed throughout every binary search. Compute its
// luminance once; retain the original operations and comparison order.
fn contrast(color: Rgb, background: (f64, f64)) -> f64 {
    let foreground = color.luminance();
    let (low, high) = background;
    let (hi, lo) = if foreground > high {
        (foreground, high)
    } else if foreground < low {
        (low, foreground)
    } else {
        return 1.0;
    };
    (hi + 0.05) / (lo + 0.05)
}

fn floor_luminance(c: Rgb, background: f64, floor: f64) -> Rgb {
    floor_range(c, (background, background), floor)
}

fn floor_range(c: Rgb, background: (f64, f64), floor: f64) -> Rgb {
    if contrast(c, background) >= floor {
        return c;
    }
    let best = [Rgb::WHITE, Rgb::BLACK]
        .into_iter()
        .filter_map(|t| solve(c, t, background, floor))
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    match best {
        Some((_, mixed)) => mixed,
        None => {
            if contrast(Rgb::WHITE, background) >= contrast(Rgb::BLACK, background) {
                Rgb::WHITE
            } else {
                Rgb::BLACK
            }
        }
    }
}

/// A palette whose text colors have undergone contrast adjustment — the only
/// type the terminal emitters accept. Constructing one IS the proof the
/// floor ran; a palette that skipped it cannot reach a terminal. Reads
/// deref to [`Palette`].
#[derive(Clone, Debug, PartialEq)]
pub struct Floored {
    pub(crate) palette: Palette,
    pub(crate) target: f64,
}

/// Kitty interface colors derived from the final palette, with readable pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterfaceColors {
    /// Selection text.
    pub selection_foreground: Rgb,
    /// Selection fill.
    pub selection_background: Rgb,
    /// Active tab text.
    pub active_tab_foreground: Rgb,
    /// Active tab fill.
    pub active_tab_background: Rgb,
    /// Inactive tab text.
    pub inactive_tab_foreground: Rgb,
    /// Inactive tab fill.
    pub inactive_tab_background: Rgb,
    /// Active border, contrasted with the palette background.
    pub active_border_color: Rgb,
    /// Inactive border, contrasted with the palette background.
    pub inactive_border_color: Rgb,
    /// Text drawn under the cursor.
    pub cursor_text_color: Rgb,
}

fn strongest_text(background: Rgb) -> Rgb {
    if Rgb::WHITE.contrast(background) >= Rgb::BLACK.contrast(background) {
        Rgb::WHITE
    } else {
        Rgb::BLACK
    }
}

impl Floored {
    /// Resolve interface pairs after contrast adjustment. The accent fills have
    /// already been floored, so their strongest black/white text meets target.
    pub fn interface(&self) -> InterfaceColors {
        let target = self.target.clamp(1.0, 21.0);
        let selection_foreground = strongest_text(self.colors[4]);
        let selection_background = self.colors[4];
        let active_tab_foreground = strongest_text(self.colors[6]);
        let active_tab_background = self.colors[6];
        let inactive_tab_foreground = floor_color(self.colors[8], self.background(), target);
        let inactive_tab_background =
            floor_color(self.background(), inactive_tab_foreground, target);
        InterfaceColors {
            selection_foreground,
            selection_background,
            active_tab_foreground,
            active_tab_background,
            inactive_tab_foreground,
            inactive_tab_background,
            active_border_color: floor_color(self.colors[4], self.background(), 3.0),
            inactive_border_color: floor_color(
                self.background().mix(self.foreground, 0.25),
                self.background(),
                1.5,
            ),
            cursor_text_color: strongest_text(self.cursor),
        }
    }
}

impl std::ops::Deref for Floored {
    type Target = Palette;
    fn deref(&self) -> &Palette {
        &self.palette
    }
}

impl Palette {
    /// Adjust text across the conservative luminance range of all image pixels
    /// and the solid background used by applications. The boolean says whether
    /// that range can meet the target. If not, retain a colored palette safe on
    /// the solid background; collapsing every accent to white/black would still
    /// leave the translucent view unreadable. Per-channel extrema preserve
    /// small highlights that regional averages hide; blending and luminance
    /// are monotone in each channel, so these bound the full image.
    pub fn floor_for_image(mut self, opacity: f64, floor: f64) -> (Floored, bool) {
        let solid = self.background();
        let luminance = solid.luminance();
        // Opaque windows have one background regardless of the image. Avoid
        // blending and converting all 256 regions on every filtered row.
        if opacity == 1.0 {
            let achievable = (1.05 / (luminance + 0.05)).max((luminance + 0.05) / 0.05) >= floor;
            return (self.floor_against(solid, floor), achievable);
        }
        let range =
            self.profile
                .bounds
                .iter()
                .fold((luminance, luminance), |(low, high), &region| {
                    let value = effective_background(solid, opacity, region).luminance();
                    (low.min(value), high.max(value))
                });
        let achievable = contrast(Rgb::WHITE, range).max(contrast(Rgb::BLACK, range)) >= floor;
        if !achievable {
            return (self.floor_against(solid, floor), false);
        }
        let originals: Vec<_> = self.colors[1..]
            .iter()
            .chain([&self.foreground, &self.cursor])
            .copied()
            .collect();
        let mut adjusted: Vec<_> = originals
            .iter()
            .map(|&c| floor_range(c, range, floor))
            .collect();
        // Independent minimum adjustments can collapse distinct grayscale
        // tones onto the same threshold. Lift each such group together so
        // its original differences survive while every member meets target.
        let mut grouped = [false; 17];
        for i in 0..adjusted.len() {
            if grouped[i] {
                continue;
            }
            let group: Vec<_> = (i..adjusted.len())
                .filter(|&j| adjusted[j] == adjusted[i])
                .collect();
            for &j in &group {
                grouped[j] = true;
            }
            if group.iter().all(|&j| originals[j] == originals[i]) {
                continue;
            }
            let lift = [Rgb::WHITE, Rgb::BLACK]
                .into_iter()
                .filter_map(|target| {
                    group
                        .iter()
                        .try_fold(0.0f64, |mix, &j| {
                            solve(originals[j], target, range, floor)
                                .map(|(needed, _)| mix.max(needed))
                        })
                        .map(|mix| (mix, target))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((mix, target)) = lift {
                for j in group {
                    adjusted[j] = originals[j].mix(target, mix);
                }
            }
        }
        for (color, adjusted) in self.colors[1..]
            .iter_mut()
            .chain([&mut self.foreground, &mut self.cursor])
            .zip(adjusted)
        {
            *color = adjusted;
        }
        (
            Floored {
                palette: self,
                target: floor,
            },
            true,
        )
    }

    /// Floor every text color (slots 1-15 and the foreground) to at least
    /// `floor` contrast against `eff` — normally
    /// [`effective_background`]`(self.background(), opacity, self.wallpaper_average)`
    /// — and return the proof-of-floor wrapper the emitters require.
    pub fn floor_against(mut self, eff: Rgb, floor: f64) -> Floored {
        let background = eff.luminance();
        for color in &mut self.colors[1..] {
            *color = floor_luminance(*color, background, floor);
        }
        self.foreground = floor_luminance(self.foreground, background, floor);
        self.cursor = floor_luminance(self.cursor, background, floor);
        Floored {
            palette: self,
            target: floor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, Palette};

    #[test]
    fn translucent_floor_keeps_distinct_source_tones() {
        let gray = |v| Rgb { r: v, g: v, b: v };
        let mut raw = crate::derive::palette(&[], gray(30), crate::ModePref::Dark);
        raw.colors = std::array::from_fn(|i| gray(20 + i as u8 * 12));
        raw.profile = crate::ImageProfile::new(2, 1, 2, 1, vec![Rgb::BLACK, Rgb::WHITE]).unwrap();
        let (palette, achievable) = raw.floor_for_image(0.7, 4.5);
        assert!(achievable);
        let unique = palette
            .colors
            .iter()
            .enumerate()
            .filter(|(i, color)| !palette.colors[..*i].contains(color))
            .count();
        assert!(
            unique >= 12,
            "distinct source tones collapsed to {unique} colors"
        );
        for shade in 0..=255 {
            let background = effective_background(palette.background(), 0.7, gray(shade));
            for color in &palette.colors[1..] {
                assert!(color.contrast(background) >= 4.5);
            }
        }
    }

    #[test]
    fn interval_interior_is_not_mistaken_for_readable_endpoints() {
        let middle = Rgb {
            r: 117,
            g: 117,
            b: 117,
        };
        assert!(middle.contrast(Rgb::BLACK) >= 4.5);
        assert!(middle.contrast(Rgb::WHITE) >= 4.5);
        assert_eq!(contrast(middle, (0.0, 1.0)), 1.0);
        for range in [(0.0, 0.05), (0.6, 1.0)] {
            let floored = floor_range(middle, range, 4.5);
            for step in 0..=100 {
                let background = range.0 + (range.1 - range.0) * f64::from(step) / 100.0;
                let text = floored.luminance();
                assert!((text.max(background) + 0.05) / (text.min(background) + 0.05) >= 4.5);
            }
        }
    }

    #[test]
    fn image_floor_uses_regions_preserves_colors_and_reports_unreachable_transparency() {
        let average = Rgb {
            r: 128,
            g: 128,
            b: 128,
        };
        let raw = crate::derive::palette(&[], average, crate::ModePref::Dark);
        let mut mixed = raw.clone();
        mixed.profile = crate::ImageProfile::new(2, 1, 2, 1, vec![Rgb::BLACK, Rgb::WHITE]).unwrap();
        let solid = raw.background();
        // Equal averages do not conceal the brighter region.
        let (uniform, uniform_ok) = raw.clone().floor_for_image(0.65, 4.5);
        let (regional, regional_ok) = mixed.clone().floor_for_image(0.65, 4.5);
        assert!(uniform_ok && regional_ok);
        assert_ne!(uniform, regional);
        for region in [Rgb::BLACK, Rgb::WHITE] {
            let effective = effective_background(solid, 0.65, region);
            for color in regional.colors[1..]
                .iter()
                .chain([&regional.foreground, &regional.cursor])
            {
                assert!(color.contrast(effective) >= 4.5);
                assert!(color.contrast(solid) >= 4.5);
            }
        }
        let (limited, achievable) = mixed.clone().floor_for_image(0.1, 7.0);
        assert!(!achievable);
        assert_eq!(limited, mixed.clone().floor_against(solid, 7.0));
        assert!(
            limited.colors[1..]
                .windows(2)
                .any(|pair| pair[0] != pair[1])
        );
        let (opaque, achievable) = mixed.clone().floor_for_image(1.0, 4.5);
        assert!(achievable);
        assert_eq!(opaque, mixed.clone().floor_against(solid, 4.5));
        let (identity, achievable) = mixed.clone().floor_for_image(0.1, 1.0);
        assert!(achievable);
        assert_eq!(*identity, mixed);
        let passing = Rgb::WHITE;
        assert_eq!(floor_range(passing, (0.0, 0.05), 4.5), passing);
    }

    fn prng_color(state: &mut u64) -> Rgb {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let v = *state;
        Rgb {
            r: (v >> 16) as u8,
            g: (v >> 32) as u8,
            b: (v >> 48) as u8,
        }
    }

    #[test]
    fn cached_background_matches_scalar_floor_exactly() {
        let mut state = 53;
        for target in [1.0, 1.5, 3.0, 4.5, 7.0, 15.0, 21.0] {
            for _ in 0..256 {
                let color = prng_color(&mut state);
                let background = prng_color(&mut state);
                assert_eq!(
                    floor_color(color, background, target),
                    reference_floor(color, background, target)
                );
                let boundary = color.contrast(background);
                for target in [boundary.next_down(), boundary, boundary.next_up()] {
                    assert_eq!(
                        floor_color(color, background, target),
                        reference_floor(color, background, target)
                    );
                }
            }
        }
    }

    fn reference_solve(c: Rgb, target: Rgb, eff: Rgb, floor: f64) -> Option<(f64, Rgb)> {
        if target.contrast(eff) < floor {
            return None;
        }
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..ITERATIONS {
            let m = (lo + hi) / 2.0;
            if c.mix(target, m).contrast(eff) >= floor {
                hi = m;
            } else {
                lo = m;
            }
        }
        Some((hi, c.mix(target, hi)))
    }

    fn reference_floor(c: Rgb, eff: Rgb, floor: f64) -> Rgb {
        if c.contrast(eff) >= floor {
            return c;
        }
        let best = [Rgb::WHITE, Rgb::BLACK]
            .into_iter()
            .filter_map(|t| reference_solve(c, t, eff, floor))
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        match best {
            Some((_, mixed)) => mixed,
            None => {
                if Rgb::WHITE.contrast(eff) >= Rgb::BLACK.contrast(eff) {
                    Rgb::WHITE
                } else {
                    Rgb::BLACK
                }
            }
        }
    }

    /// The floor invariant over 500 deterministic pseudo-random cases:
    /// post-floor contrast reaches the target, or the target is proven
    /// unreachable from both endpoints and the strongest endpoint was taken.
    #[test]
    fn floor_invariant_holds() {
        let mut state = 7u64;
        for floor in [1.5, 3.0, 4.5, 7.0, 15.0] {
            for _ in 0..100 {
                let c = prng_color(&mut state);
                let eff = prng_color(&mut state);
                let out = floor_color(c, eff, floor);
                let reachable =
                    Rgb::WHITE.contrast(eff) >= floor || Rgb::BLACK.contrast(eff) >= floor;
                if reachable {
                    assert!(
                        out.contrast(eff) >= floor,
                        "{c:?} vs {eff:?} floored to {out:?}: {} < {floor}",
                        out.contrast(eff)
                    );
                } else {
                    let strongest = if Rgb::WHITE.contrast(eff) >= Rgb::BLACK.contrast(eff) {
                        Rgb::WHITE
                    } else {
                        Rgb::BLACK
                    };
                    assert_eq!(out, strongest);
                }
            }
        }
    }

    #[test]
    fn passing_colors_are_untouched() {
        let eff = Rgb::BLACK;
        let c = Rgb::WHITE;
        assert_eq!(floor_color(c, eff, 4.5), c);
    }

    #[test]
    fn effective_background_blends_and_reduces_when_opaque() {
        let bg = Rgb {
            r: 20,
            g: 20,
            b: 30,
        };
        let wp = Rgb {
            r: 200,
            g: 150,
            b: 180,
        };
        assert_eq!(effective_background(bg, 1.0, wp), bg);
        assert_eq!(effective_background(bg, 0.0, wp), wp);
        let half = effective_background(bg, 0.5, wp);
        assert_eq!(
            half,
            Rgb {
                r: 110,
                g: 85,
                b: 105
            }
        );
    }

    #[test]
    fn background_slot_never_floored() {
        let p = Palette {
            colors: [Rgb {
                r: 18,
                g: 18,
                b: 24,
            }; 16],
            foreground: Rgb {
                r: 30,
                g: 30,
                b: 30,
            },
            cursor: Rgb {
                r: 30,
                g: 30,
                b: 30,
            },
            wallpaper_average: Rgb {
                r: 18,
                g: 18,
                b: 24,
            },
            mode: Mode::Dark,
            profile: crate::ImageProfile::uniform(Rgb {
                r: 18,
                g: 18,
                b: 24,
            }),
        };
        let eff = effective_background(p.background(), 1.0, p.wallpaper_average);
        let f = p.floor_against(eff, 4.5);
        assert_eq!(
            f.colors[0],
            Rgb {
                r: 18,
                g: 18,
                b: 24
            }
        );
        assert!(f.foreground.contrast(eff) >= 4.5);
        for color in &f.colors[1..] {
            assert!(color.contrast(eff) >= 4.5);
        }
        assert!(f.cursor.contrast(eff) >= 4.5);
    }

    /// The measured shell scenario: light art under 0.60 opacity — mid-tone
    /// accents must be pushed until they read.
    #[test]
    fn translucent_light_wallpaper_case() {
        let bg = Rgb {
            r: 40,
            g: 30,
            b: 45,
        };
        let wp = Rgb {
            r: 235,
            g: 180,
            b: 200,
        }; // pink sky
        let eff = effective_background(bg, 0.60, wp);
        let accent = Rgb {
            r: 150,
            g: 120,
            b: 140,
        }; // mid-tone, unreadable
        let out = floor_color(accent, eff, 4.5);
        assert!(out.contrast(eff) >= 4.5);
    }

    #[test]
    fn interface_pairs_and_borders_meet_their_contrast_targets() {
        for mode in [crate::ModePref::Dark, crate::ModePref::Light] {
            for average in [
                Rgb::BLACK,
                Rgb::WHITE,
                Rgb {
                    r: 90,
                    g: 110,
                    b: 150,
                },
            ] {
                for (target, opacity) in [(4.5, 0.2), (4.5, 0.65), (7.0, 0.65), (21.0, 0.65)] {
                    let raw = crate::derive::palette(&[], average, mode);
                    let eff = effective_background(raw.background(), opacity, average);
                    let palette = raw.floor_against(eff, target);
                    let ui = palette.interface();
                    assert!(ui.selection_foreground.contrast(ui.selection_background) >= target);
                    assert!(ui.active_tab_foreground.contrast(ui.active_tab_background) >= target);
                    assert!(
                        ui.inactive_tab_foreground
                            .contrast(ui.inactive_tab_background)
                            >= target
                    );
                    assert!(ui.active_border_color.contrast(palette.background()) >= 3.0);
                    assert!(ui.inactive_border_color.contrast(palette.background()) >= 1.5);
                    assert_ne!(ui.active_border_color, ui.inactive_border_color);
                    assert!(ui.cursor_text_color.contrast(palette.cursor) >= 4.5);
                    let kitty = palette.to_kitty();
                    assert!(kitty.contains(&format!(
                        "selection_background {}",
                        ui.selection_background.hex()
                    )));
                    assert!(kitty.contains(&format!(
                        "active_border_color {}",
                        ui.active_border_color.hex()
                    )));
                    assert!(
                        !kitty
                            .lines()
                            .any(|line| line.starts_with("map ") || line.starts_with("mouse_map "))
                    );
                }
            }
        }
    }
}
