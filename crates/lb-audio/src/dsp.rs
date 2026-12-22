//! Equaliser and volume normalisation, applied in the output callback so changes are instant.

use std::f32::consts::PI;

/// Band centre frequencies in Hz.
pub const EQ_BANDS: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];

const TARGET_RMS: f32 = 0.16;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    /// Peaking filter (RBJ cookbook), Q = 1.
    fn peaking(rate: f32, freq: f32, db: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * freq.min(rate * 0.45) / rate;
        let alpha = w.sin() / 2.0;
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: -2.0 * w.cos() / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }
}

pub(crate) struct Dsp {
    rate: f32,
    gains: [f32; 5],
    filters: [Biquad; 5],
    /// Two delay values per band per channel.
    state: Vec<[[f32; 2]; 5]>,
    power: f32,
    level: f32,
}

impl Dsp {
    pub(crate) fn new(rate: u32, channels: usize) -> Self {
        let mut d = Self {
            rate: rate as f32,
            gains: [f32::NAN; 5],
            filters: [Biquad::default(); 5],
            state: vec![[[0.0; 2]; 5]; channels.max(1)],
            power: TARGET_RMS * TARGET_RMS,
            level: 1.0,
        };
        d.set_gains([0.0; 5]);
        d
    }

    pub(crate) fn set_gains(&mut self, gains: [f32; 5]) {
        for i in 0..5 {
            if gains[i] != self.gains[i] {
                self.filters[i] = Biquad::peaking(self.rate, EQ_BANDS[i], gains[i]);
            }
        }
        self.gains = gains;
    }

    pub(crate) fn process(&mut self, channel: usize, mut x: f32, normalize: bool) -> f32 {
        for (i, f) in self.filters.iter().enumerate() {
            if self.gains[i] == 0.0 {
                continue;
            }
            let z = &mut self.state[channel][i];
            let y = f.b0 * x + z[0];
            z[0] = f.b1 * x - f.a1 * y + z[1];
            z[1] = f.b2 * x - f.a2 * y;
            x = y;
        }
        if normalize {
            // Slow loudness follower (about 1 s). Silence doesn't pull the gain up.
            if x.abs() > 0.01 {
                self.power += (x * x - self.power) / self.rate;
                let want = (TARGET_RMS / self.power.sqrt().max(0.001)).clamp(0.5, 2.0);
                self.level += (want - self.level) / self.rate;
            }
            x *= self.level;
        }
        x.clamp(-1.0, 1.0)
    }
}
