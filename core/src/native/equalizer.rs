use super::*;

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
                if rounded == 0.0 {
                    0.0
                } else {
                    rounded
                }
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
}

impl Default for Equalizer {
    fn default() -> Self {
        Self::DEFAULT
    }
}
