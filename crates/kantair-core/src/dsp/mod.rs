//! Zero-allocation Karaoke Essentials DSP pipeline.
//!
//! Per-channel chain: Input Gain Trim -> 100 Hz HPF -> Gentle Noise Gate -> Volume/Mute -> Meter.
//! Master bus: Dry Sum + Parallel Schroeder Karaoke Reverb -> Master Gain -> Soft-Knee Limiter.

use std::f32::consts::PI;

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

#[inline]
pub fn linear_to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-6).log10()
}

/// 2nd-order Butterworth high-pass biquad (Direct Form II Transposed).
#[derive(Debug, Clone)]
pub struct HighPassBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl HighPassBiquad {
    pub fn new(sample_rate_hz: f32, cutoff_hz: f32) -> Self {
        let q = core::f32::consts::FRAC_1_SQRT_2;
        let omega = 2.0 * PI * cutoff_hz / sample_rate_hz;
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / (2.0 * q);

        let a0 = 1.0 + alpha;
        let b0 = ((1.0 + cos_w) * 0.5) / a0;
        let b1 = -(1.0 + cos_w) / a0;
        let b2 = ((1.0 + cos_w) * 0.5) / a0;
        let a1 = (-2.0 * cos_w) / a0;
        let a2 = (1.0 - alpha) / a0;

        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Smooth noise gate with hysteresis to silence idle phone mics near speakers.
#[derive(Debug, Clone)]
pub struct NoiseGate {
    open_threshold: f32,
    close_threshold: f32,
    attack_coeff: f32,
    release_coeff: f32,
    envelope: f32,
    gain: f32,
    is_open: bool,
}

impl NoiseGate {
    pub fn new(sample_rate_hz: f32, threshold_db: f32, attack_ms: f32, release_ms: f32) -> Self {
        let open_threshold = db_to_linear(threshold_db);
        let close_threshold = db_to_linear(threshold_db - 4.0);
        let attack_coeff = (-1.0 / (sample_rate_hz * (attack_ms * 0.001).max(0.0005))).exp();
        let release_coeff = (-1.0 / (sample_rate_hz * (release_ms * 0.001).max(0.005))).exp();

        Self {
            open_threshold,
            close_threshold,
            attack_coeff,
            release_coeff,
            envelope: 0.0,
            gain: 0.0,
            is_open: false,
        }
    }

    pub fn set_threshold_db(&mut self, threshold_db: f32) {
        self.open_threshold = db_to_linear(threshold_db);
        self.close_threshold = db_to_linear(threshold_db - 4.0);
    }

    #[inline]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let abs_x = x.abs();
        let env_coeff = if abs_x > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = env_coeff * self.envelope + (1.0 - env_coeff) * abs_x;

        if self.is_open {
            if self.envelope < self.close_threshold {
                self.is_open = false;
            }
        } else if self.envelope >= self.open_threshold {
            self.is_open = true;
        }

        let target = if self.is_open { 1.0 } else { 0.0 };
        let g_coeff = if target > self.gain {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.gain = g_coeff * self.gain + (1.0 - g_coeff) * target;
        x * self.gain
    }
}

/// Soft-knee brickwall limiter guaranteeing output stays within `[-ceiling, ceiling]`.
#[derive(Debug, Clone)]
pub struct SoftKneeLimiter {
    ceiling: f32,
    knee_start: f32,
    release_coeff: f32,
    gain_reduction: f32,
}

impl SoftKneeLimiter {
    pub fn new(sample_rate_hz: f32, ceiling_db: f32) -> Self {
        let ceiling = db_to_linear(ceiling_db).min(1.0);
        let knee_start = ceiling * 0.72;
        let release_coeff = (-1.0 / (sample_rate_hz * 0.08)).exp();
        Self {
            ceiling,
            knee_start,
            release_coeff,
            gain_reduction: 1.0,
        }
    }

    #[inline]
    pub fn gain_reduction(&self) -> f32 {
        self.gain_reduction
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let abs_x = x.abs();
        let shaped = if abs_x <= self.knee_start {
            x
        } else {
            // Smooth tanh compression into ceiling so sudden shouts never harshly clip.
            let span = (self.ceiling - self.knee_start).max(1e-4);
            let excess = (abs_x - self.knee_start) / span;
            let mag = self.knee_start + span * excess.tanh();
            x.signum() * mag
        };

        let target_gain = if shaped.abs() > self.ceiling {
            self.ceiling / shaped.abs()
        } else {
            1.0
        };
        if target_gain < self.gain_reduction {
            self.gain_reduction = target_gain;
        } else {
            self.gain_reduction =
                self.release_coeff * self.gain_reduction + (1.0 - self.release_coeff) * target_gain;
        }

        (shaped * self.gain_reduction).clamp(-self.ceiling, self.ceiling)
    }
}

#[derive(Debug, Clone)]
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
    damp: f32,
    filter_store: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
            damp,
            filter_store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = output * (1.0 - self.damp) + self.filter_store * self.damp;
        self.buf[self.idx] = input + self.filter_store * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

#[derive(Debug, Clone)]
struct AllPassFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl AllPassFilter {
    fn new(delay_samples: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = input + buf_out * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

/// Lightweight Schroeder/Freeverb-style parallel reverb (zero dry-path latency).
#[derive(Debug, Clone)]
pub struct KaraokeReverb {
    combs: [CombFilter; 4],
    allpasses: [AllPassFilter; 2],
    wet_mix: f32,
}

impl KaraokeReverb {
    pub fn new(sample_rate_hz: f32, wet_mix: f32) -> Self {
        let scale = sample_rate_hz / 48_000.0;
        let len = |base: usize| ((base as f32 * scale).round() as usize).max(16);
        Self {
            combs: [
                CombFilter::new(len(1217), 0.78, 0.25),
                CombFilter::new(len(1399), 0.80, 0.28),
                CombFilter::new(len(1613), 0.76, 0.22),
                CombFilter::new(len(1789), 0.82, 0.30),
            ],
            allpasses: [
                AllPassFilter::new(len(241), 0.5),
                AllPassFilter::new(len(557), 0.5),
            ],
            wet_mix: wet_mix.clamp(0.0, 1.0),
        }
    }

    pub fn set_wet_mix(&mut self, wet_mix: f32) {
        self.wet_mix = wet_mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn wet_mix(&self) -> f32 {
        self.wet_mix
    }

    #[inline]
    pub fn process_sample(&mut self, dry: f32) -> f32 {
        if self.wet_mix <= 0.0001 {
            return dry;
        }
        let mut wet = 0.0f32;
        for comb in &mut self.combs {
            wet += comb.process(dry * 0.25);
        }
        for ap in &mut self.allpasses {
            wet = ap.process(wet);
        }
        dry + wet * self.wet_mix
    }
}

/// Metering snapshot emitted by a channel strip after processing a frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelMeter {
    pub peak: f32,
    pub rms: f32,
    pub gate_open: bool,
}

/// Per-microphone Karaoke Essentials processing strip.
#[derive(Debug, Clone)]
pub struct ChannelStrip {
    pub input_gain: f32,
    pub volume: f32,
    pub muted: bool,
    pub hpf: HighPassBiquad,
    pub gate: NoiseGate,
    smoothed_gain: f32,
}

impl ChannelStrip {
    pub fn new(sample_rate_hz: f32) -> Self {
        Self {
            input_gain: 1.0,
            volume: 1.0,
            muted: false,
            hpf: HighPassBiquad::new(sample_rate_hz, 100.0),
            gate: NoiseGate::new(sample_rate_hz, -42.0, 2.0, 120.0),
            smoothed_gain: 1.0,
        }
    }

    /// Process a mono frame in-place with zero allocations.
    pub fn process_frame(&mut self, samples: &mut [f32]) -> ChannelMeter {
        let target_gain = if self.muted { 0.0 } else { self.volume };
        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f32;

        for s in samples.iter_mut() {
            self.smoothed_gain += (target_gain - self.smoothed_gain) * 0.02;
            let trimmed = *s * self.input_gain;
            let high_passed = self.hpf.process_sample(trimmed);
            let gated = self.gate.process_sample(high_passed);
            let out = gated * self.smoothed_gain;
            *s = out;

            let a = out.abs();
            if a > peak {
                peak = a;
            }
            sum_sq += out * out;
        }

        let rms = if samples.is_empty() {
            0.0
        } else {
            (sum_sq / samples.len() as f32).sqrt()
        };
        ChannelMeter {
            peak,
            rms,
            gate_open: self.gate.is_open(),
        }
    }
}

/// Zero-latency acoustic echo suppressor (double-talk safe) reducing speaker bleed
/// picked up by phone microphones between vocal phrases without adding buffer delay.
#[derive(Debug, Clone)]
pub struct EchoSuppressor {
    pub enabled: bool,
    gain: f32,
    attack_coeff: f32,
    release_coeff: f32,
}

impl EchoSuppressor {
    pub fn new(sample_rate_hz: f32) -> Self {
        let attack_coeff = (-1.0 / (sample_rate_hz * 0.008)).exp();
        let release_coeff = (-1.0 / (sample_rate_hz * 0.060)).exp();
        Self {
            enabled: true,
            gain: 1.0,
            attack_coeff,
            release_coeff,
        }
    }

    /// Process a mono frame in-place given the recent speaker output RMS reference.
    pub fn process_frame(&mut self, samples: &mut [f32], speaker_ref_rms: f32) {
        if samples.is_empty() {
            return;
        }
        let target = if !self.enabled || speaker_ref_rms <= 0.015 {
            1.0
        } else {
            let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
            let mic_rms = (sum_sq / samples.len() as f32).sqrt();
            let echo_est = speaker_ref_rms * 0.55;
            if mic_rms <= echo_est {
                0.08
            } else if mic_rms < echo_est * 1.25 {
                let t = (mic_rms - echo_est) / (echo_est * 0.25).max(1e-5);
                0.08 + t.clamp(0.0, 1.0) * 0.92
            } else {
                1.0
            }
        };

        if !self.enabled && (self.gain - 1.0).abs() < 1e-4 {
            self.gain = 1.0;
            return;
        }

        let coeff = if target < self.gain {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        for s in samples.iter_mut() {
            self.gain = coeff * self.gain + (1.0 - coeff) * target;
            *s *= self.gain;
        }
    }
}

/// Master vocal bus combining dry sum, parallel karaoke reverb, gain, and limiter.
#[derive(Debug, Clone)]
pub struct MasterBus {
    pub master_gain: f32,
    pub muted: bool,
    pub reverb: KaraokeReverb,
    pub limiter: SoftKneeLimiter,
}

impl MasterBus {
    pub fn new(sample_rate_hz: f32) -> Self {
        Self {
            master_gain: 1.0,
            muted: false,
            reverb: KaraokeReverb::new(sample_rate_hz, 0.0),
            limiter: SoftKneeLimiter::new(sample_rate_hz, -0.5),
        }
    }

    /// Process the summed mono mix in-place and return peak output level.
    pub fn process_frame(&mut self, mix: &mut [f32]) -> f32 {
        let gain = if self.muted { 0.0 } else { self.master_gain };
        let mut peak = 0.0f32;

        for s in mix.iter_mut() {
            let wet = self.reverb.process_sample(*s);
            let out = self.limiter.process_sample(wet * gain);
            *s = out;
            let a = out.abs();
            if a > peak {
                peak = a;
            }
        }
        peak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::SAMPLE_RATE_HZ;

    fn sine_rms(freq_hz: f32, samples: usize, hpf: &mut HighPassBiquad) -> f32 {
        let sr = SAMPLE_RATE_HZ as f32;
        let mut sum_sq = 0.0f32;
        let skip = samples / 4;
        for i in 0..samples {
            let x = (2.0 * PI * freq_hz * i as f32 / sr).sin();
            let y = hpf.process_sample(x);
            if i >= skip {
                sum_sq += y * y;
            }
        }
        (sum_sq / (samples - skip) as f32).sqrt()
    }

    #[test]
    fn hpf_attenuates_20hz_and_preserves_1khz() {
        let mut hpf_low = HighPassBiquad::new(SAMPLE_RATE_HZ as f32, 100.0);
        let mut hpf_mid = HighPassBiquad::new(SAMPLE_RATE_HZ as f32, 100.0);

        let rms_20 = sine_rms(20.0, 9600, &mut hpf_low);
        let rms_1k = sine_rms(1000.0, 9600, &mut hpf_mid);

        assert!(rms_20 < 0.05, "20 Hz should be heavily attenuated, got {rms_20}");
        assert!(rms_1k > 0.65, "1 kHz should pass cleanly, got {rms_1k}");
    }

    #[test]
    fn noise_gate_closes_on_quiet_and_opens_on_loud_signal() {
        let mut gate = NoiseGate::new(SAMPLE_RATE_HZ as f32, -30.0, 1.0, 10.0);
        let mut quiet_out = 0.0f32;
        for _ in 0..480 {
            quiet_out = gate.process_sample(0.002);
        }
        assert!(!gate.is_open());
        assert!(quiet_out.abs() < 0.001);

        for _ in 0..480 {
            let _ = gate.process_sample(0.5);
        }
        assert!(gate.is_open());
    }

    #[test]
    fn limiter_and_master_bus_stay_finite_and_bounded() {
        let mut strip = ChannelStrip::new(SAMPLE_RATE_HZ as f32);
        let mut bus = MasterBus::new(SAMPLE_RATE_HZ as f32);
        let mut frame = vec![0.0f32; 240];
        for (i, s) in frame.iter_mut().enumerate() {
            *s = (i as f32 * 0.1).sin() * 4.5; // extreme shout overdrive
        }

        let meter = strip.process_frame(&mut frame);
        assert!(meter.peak.is_finite());

        let out_peak = bus.process_frame(&mut frame);
        assert!(out_peak.is_finite());
        assert!(out_peak <= 1.0, "limiter peak exceeded 1.0: {out_peak}");
        assert!(frame.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn echo_suppressor_attenuates_bleed_and_preserves_double_talk() {
        let sr = SAMPLE_RATE_HZ as f32;
        let mut aec = EchoSuppressor::new(sr);
        let mut bleed = vec![0.0f32; 240];
        // Feed multiple frames of weak speaker bleed against a loud speaker reference (0.35 RMS).
        for _ in 0..16 {
            for (i, s) in bleed.iter_mut().enumerate() {
                *s = (2.0 * PI * 440.0 * i as f32 / sr).sin() * 0.08 * core::f32::consts::SQRT_2;
            }
            aec.process_frame(&mut bleed, 0.35);
        }
        let bleed_rms = (bleed.iter().map(|s| s * s).sum::<f32>() / bleed.len() as f32).sqrt();
        assert!(
            bleed_rms < 0.03,
            "expected weak speaker bleed to be attenuated below 0.03, got {bleed_rms}"
        );

        // Now simulate close-mic double-talk (0.40 RMS vocal over 0.35 RMS speaker ref).
        let mut vocal = vec![0.0f32; 240];
        for _ in 0..64 {
            for (i, s) in vocal.iter_mut().enumerate() {
                *s = (2.0 * PI * 440.0 * i as f32 / sr).sin() * 0.40 * core::f32::consts::SQRT_2;
            }
            aec.process_frame(&mut vocal, 0.35);
        }
        let vocal_rms = (vocal.iter().map(|s| s * s).sum::<f32>() / vocal.len() as f32).sqrt();
        assert!(
            vocal_rms > 0.35,
            "expected strong close-mic vocal to pass above 0.35, got {vocal_rms}"
        );
    }
}
