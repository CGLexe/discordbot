//! Pure 15-band equalizer helpers on top of Lavalink's native filter model.

use lavalink_rs::model::player::{Equalizer, Filters};

/// Number of equalizer bands exposed by Lavalink.
pub const BANDS: usize = 15;
/// Minimum gain accepted per band.
pub const MIN_GAIN: f64 = -0.25;
/// Maximum gain accepted per band.
pub const MAX_GAIN: f64 = 1.0;

/// Gains for every band, all flat by default.
pub type Bands = [f64; BANDS];

/// Convert a user-facing band number (1..=15) into a zero-based index.
pub fn band_index(band: u8) -> Option<usize> {
    (1..=BANDS as u8)
        .contains(&band)
        .then(|| usize::from(band - 1))
}

/// Clamp a gain into Lavalink's accepted range; non-finite values become flat.
pub fn clamp_gain(gain: f64) -> f64 {
    if gain.is_finite() {
        gain.clamp(MIN_GAIN, MAX_GAIN)
    } else {
        0.0
    }
}

/// Set one band, returning the clamped gain that was stored.
pub fn set_band(bands: &mut Bands, band: u8, gain: f64) -> Option<f64> {
    let index = band_index(band)?;
    let gain = clamp_gain(gain);
    bands[index] = gain;
    Some(gain)
}

/// Build the Lavalink filter set for the current gains.
///
/// Flat bands are omitted so a reset sends an empty equalizer.
pub fn to_filters(bands: &Bands) -> Filters {
    let equalizer = bands
        .iter()
        .enumerate()
        .filter(|(_, gain)| **gain != 0.0)
        .map(|(band, gain)| Equalizer {
            band: band as u8,
            gain: *gain,
        })
        .collect::<Vec<_>>();
    Filters {
        equalizer: Some(equalizer),
        ..Filters::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{band_index, clamp_gain, set_band, to_filters, Bands, BANDS, MAX_GAIN, MIN_GAIN};

    #[test]
    fn validates_user_facing_bands() {
        assert_eq!(band_index(1), Some(0));
        assert_eq!(band_index(BANDS as u8), Some(BANDS - 1));
        assert_eq!(band_index(0), None);
        assert_eq!(band_index(BANDS as u8 + 1), None);
    }

    #[test]
    fn clamps_gains() {
        assert_eq!(clamp_gain(0.5), 0.5);
        assert_eq!(clamp_gain(9.0), MAX_GAIN);
        assert_eq!(clamp_gain(-9.0), MIN_GAIN);
        assert_eq!(clamp_gain(f64::NAN), 0.0);
        assert_eq!(clamp_gain(f64::INFINITY), 0.0);
    }

    #[test]
    fn applies_bands_and_skips_flat_ones() {
        let mut bands: Bands = [0.0; BANDS];
        assert_eq!(set_band(&mut bands, 1, 2.0), Some(MAX_GAIN));
        assert_eq!(set_band(&mut bands, 2, 0.0), Some(0.0));
        assert_eq!(set_band(&mut bands, 0, 0.5), None);
        let filters = to_filters(&bands);
        let equalizer = filters.equalizer.expect("equalizer is always set");
        assert_eq!(equalizer.len(), 1);
        assert_eq!(equalizer[0].band, 0);
        assert_eq!(equalizer[0].gain, MAX_GAIN);
    }
}
