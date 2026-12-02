//! Windowed stereo power, never a generated animation or a serialized waveform.
pub const BANDS: usize = 24;
pub const RATE: u32 = 44_100;
const N: usize = 4096;

pub struct Spectrum {
    samples: Box<[[f64; 2]; N]>,
    window: Box<[f64; N]>,
    work: Box<[[f64; 2]; N]>,
    power: Box<[f64; N / 2 + 1]>,
    position: usize,
    filled: usize,
    energy: f64,
}

impl Spectrum {
    pub fn new() -> Self {
        let window: Box<[f64; N]> = Box::new(std::array::from_fn(|i| {
            0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (N - 1) as f64).cos()
        }));
        let energy = window.iter().map(|v| v * v).sum();
        Self {
            samples: Box::new([[0.0; 2]; N]),
            window,
            work: Box::new([[0.0; 2]; N]),
            power: Box::new([0.0; N / 2 + 1]),
            position: 0,
            filled: 0,
            energy,
        }
    }
    pub fn clear(&mut self) {
        self.samples.fill([0.0; 2]);
        self.position = 0;
        self.filled = 0;
    }
    pub fn push(&mut self, left: i16, right: i16) {
        self.samples[self.position] = [f64::from(left) / 32768.0, f64::from(right) / 32768.0];
        self.position = (self.position + 1) % N;
        self.filled = (self.filled + 1).min(N);
    }
    pub fn bands(&mut self) -> [f32; BANDS] {
        if self.filled < N {
            return [0.0; BANDS];
        }
        self.power.fill(0.0);
        for channel in 0..2 {
            for i in 0..N {
                self.work[i] = [
                    self.samples[(self.position + i) % N][channel] * self.window[i],
                    0.0,
                ];
            }
            fft(&mut self.work);
            for k in 0..=N / 2 {
                self.power[k] += (self.work[k][0].powi(2) + self.work[k][1].powi(2)) / 2.0;
            }
        }
        std::array::from_fn(|band| {
            let low = 64.0 * 250.0_f64.powf(band as f64 / BANDS as f64);
            let high = 64.0 * 250.0_f64.powf((band + 1) as f64 / BANDS as f64);
            let first = ((low * N as f64 / f64::from(RATE)).ceil() as usize).max(1);
            let end = ((high * N as f64 / f64::from(RATE)).ceil() as usize).min(N / 2 + 1);
            let square =
                self.power[first..end].iter().sum::<f64>() * 2.0 / (N as f64 * self.energy);
            if square <= 1e-12 {
                0.0
            } else {
                ((10.0 * square.log10() + 72.0) / 72.0).clamp(0.0, 1.0) as f32
            }
        })
    }
}
fn fft(values: &mut [[f64; 2]; N]) {
    let mut j = 0;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            values.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= N {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let step = [angle.cos(), angle.sin()];
        for start in (0..N).step_by(len) {
            let mut w = [1.0, 0.0];
            for offset in 0..len / 2 {
                let a = values[start + offset];
                let b = values[start + offset + len / 2];
                let t = [b[0] * w[0] - b[1] * w[1], b[0] * w[1] + b[1] * w[0]];
                values[start + offset] = [a[0] + t[0], a[1] + t[1]];
                values[start + offset + len / 2] = [a[0] - t[0], a[1] - t[1]];
                w = [
                    w[0] * step[0] - w[1] * step[1],
                    w[0] * step[1] + w[1] * step[0],
                ];
            }
        }
        len *= 2;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn tone(opposite: bool) -> [f32; BANDS] {
        let mut spectrum = Spectrum::new();
        for i in 0..N * 2 {
            let value = (0.5
                * 32767.0
                * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / f64::from(RATE)).sin())
                as i16;
            spectrum.push(value, if opposite { -value } else { value });
        }
        spectrum.bands()
    }
    #[test]
    fn silence_and_cleared_capture_stay_flat() {
        let mut spectrum = Spectrum::new();
        for _ in 0..N {
            spectrum.push(0, 0);
        }
        assert_eq!(spectrum.bands(), [0.0; BANDS]);
        spectrum.push(i16::MIN, i16::MAX);
        spectrum.clear();
        assert_eq!(spectrum.bands(), [0.0; BANDS]);
    }
    #[test]
    fn real_tone_is_in_its_frequency_band_and_antiphase_does_not_cancel() {
        let ordinary = tone(false);
        let opposite = tone(true);
        let peak = ordinary
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(peak, 8); // 64 * 250^(8/24) .. 64 * 250^(9/24) contains 440 Hz.
        assert!(ordinary[peak] > 0.7);
        for (a, b) in ordinary.into_iter().zip(opposite) {
            assert!((a - b).abs() < 0.001);
        }
    }
    #[test]
    fn full_scale_and_impulses_are_finite_and_bounded() {
        let mut spectrum = Spectrum::new();
        for i in 0..N {
            spectrum.push(if i % 2 == 0 { i16::MIN } else { i16::MAX }, 0);
        }
        assert!(spectrum
            .bands()
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }
}
