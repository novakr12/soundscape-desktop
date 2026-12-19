use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqPreset {
    pub name: &'static str,
    pub bands: [f64; EQ_BAND_COUNT],
}

pub const EQ_PRESETS: [EqPreset; 11] = [
    EqPreset {
        name: "Flat",
        bands: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    EqPreset {
        name: "Bass Boost",
        bands: [5.0, 4.5, 3.5, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    EqPreset {
        name: "Treble Boost",
        bands: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.5, 4.5, 5.0],
    },
    EqPreset {
        name: "Vocal",
        bands: [-2.0, -1.5, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0],
    },
    EqPreset {
        name: "Rock",
        bands: [4.0, 3.0, 1.5, -0.5, -1.5, -0.5, 1.5, 3.0, 3.5, 4.0],
    },
    EqPreset {
        name: "Electronic",
        bands: [4.5, 3.5, 1.5, 0.0, -1.5, 1.0, 0.5, 1.5, 3.5, 4.5],
    },
    EqPreset {
        name: "Acoustic",
        bands: [2.5, 2.0, 1.0, 0.5, 1.5, 1.5, 2.5, 2.5, 2.0, 1.0],
    },
    EqPreset {
        name: "Classical",
        bands: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.5, -2.5, -2.5, -3.0],
    },
    EqPreset {
        name: "Jazz",
        bands: [2.5, 2.0, 1.0, 1.5, -1.0, -1.0, 0.0, 1.5, 2.5, 3.0],
    },
    EqPreset {
        name: "Pop",
        bands: [-1.0, 1.5, 3.0, 3.5, 2.0, 0.0, -1.0, -1.0, 1.0, 1.5],
    },
    EqPreset {
        name: "Late Night",
        bands: [3.0, 2.5, 1.0, 0.0, -0.5, -0.5, 0.0, 1.0, 1.5, 1.0],
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Equalizer {
    pub on: bool,
    pub bands: [f64; EQ_BAND_COUNT],
}

impl Equalizer {
    pub const DEFAULT: Equalizer = Equalizer {
        on: false,
        bands: [0.0; EQ_BAND_COUNT],
    };

    pub fn new(on: bool, bands: &[f64]) -> Equalizer {
        let mut clamped = [0.0; EQ_BAND_COUNT];
        for (dst, &src) in clamped.iter_mut().zip(bands.iter()) {
            *dst = if src.is_finite() {
                let rounded = (src.clamp(EQ_MIN_DB, EQ_MAX_DB) * 2.0).round() / 2.0;
                if rounded == 0.0 { 0.0 } else { rounded }
            } else {
                0.0
            };
        }
        Equalizer { on, bands: clamped }
    }

    pub fn effective_gains(&self) -> [f64; EQ_BAND_COUNT] {
        if self.on {
            self.bands
        } else {
            [0.0; EQ_BAND_COUNT]
        }
    }

    pub fn to_saved(&self) -> crate::config::SavedEqualizer {
        crate::config::SavedEqualizer {
            on: self.on,
            bands: self
                .bands
                .map(|value| (value.clamp(EQ_MIN_DB, EQ_MAX_DB) * 10.0).round() as i16),
        }
    }

    pub fn from_saved(saved: crate::config::SavedEqualizer) -> Equalizer {
        let bands = saved.bands.map(|value| f64::from(value) / 10.0);
        Equalizer::new(saved.on, &bands)
    }

    pub fn matching_preset_name(&self, custom: &[crate::config::SavedEqPreset]) -> Option<String> {
        if let Some(preset) = EQ_PRESETS.iter().find(|preset| {
            preset
                .bands
                .iter()
                .zip(self.bands.iter())
                .all(|(a, b)| (a - b).abs() < 0.01)
        }) {
            return Some(preset.name.to_string());
        }
        custom
            .iter()
            .find(|preset| {
                preset
                    .bands
                    .iter()
                    .zip(self.bands.iter())
                    .all(|(a, b)| (f64::from(*a) / 10.0 - b).abs() < 0.01)
            })
            .map(|preset| preset.name.clone())
    }
}

impl Default for Equalizer {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SavedEqPreset;

    #[test]
    fn matches_builtin_and_custom_eq_presets() {
        for preset in EQ_PRESETS {
            let eq = Equalizer::new(true, &preset.bands);
            assert_eq!(eq.matching_preset_name(&[]).as_deref(), Some(preset.name));
        }
        let custom = vec![SavedEqPreset {
            name: "Studio".into(),
            bands: [20, 10, 0, -10, -20, 0, 10, 15, 20, 5],
        }];
        let eq = Equalizer::new(true, &[2.0, 1.0, 0.0, -1.0, -2.0, 0.0, 1.0, 1.5, 2.0, 0.5]);
        assert_eq!(eq.matching_preset_name(&custom).as_deref(), Some("Studio"));
        let unmatched = Equalizer::new(true, &[6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(unmatched.matching_preset_name(&custom), None);
    }
}
