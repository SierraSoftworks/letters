//! What a microphone gives, made into what the model hears and what the bars show.

use std::f64::consts::PI;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

use crate::RATE;

/// How many of its waves the filter keeps on each side of a sample.
const WAVES: f64 = 16.0;
/// Where the filter starts to take pitches out, as a part of the highest one that the slower rate can hold.
const KEEPS: f64 = 0.92;

/// Turns one channel at any rate into one at [`RATE`], as it comes.
pub struct Resampler {
    /// What each sample to come still needs of the past.
    held: Vec<f32>,
    /// For each place that a sample can have between two that were given, how much of those around it it takes.
    tables: Vec<Vec<f32>>,
    /// How far apart two samples to give are, in steps of which `tables` has one each to a given sample.
    stride: usize,
    /// Where the next sample lies, in those steps after the first one held.
    at: usize,
}

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let rate = (rate as usize).max(1);
        let shared = greatest(rate, RATE);
        let (places, stride) = (RATE / shared, rate / shared);
        // Pitches above what the slower of the two rates holds would come back as others.
        let cutoff = (RATE as f64 / rate as f64).min(1.0) * KEEPS;
        let reach = (WAVES / cutoff).ceil() as usize;
        let tables = (0..places).map(|place| table(place as f64 / places as f64, cutoff, reach)).collect();
        Self { held: vec![0.0; reach - 1], tables, stride, at: 0 }
    }

    /// Adds `sound`, and gives back what is now ready.
    pub fn hear(&mut self, sound: &[f32]) -> Vec<f32> {
        self.held.extend_from_slice(sound);
        let (places, taps) = (self.tables.len(), self.tables[0].len());
        let mut made = Vec::with_capacity(sound.len() * places / self.stride + 1);
        while self.at / places + taps <= self.held.len() {
            let around = &self.held[self.at / places..];
            made.push(self.tables[self.at % places].iter().zip(around).map(|(takes, sample)| takes * sample).sum());
            self.at += self.stride;
        }
        let done = (self.at / places).min(self.held.len());
        self.held.drain(..done);
        self.at -= done * places;
        made
    }
}

fn greatest(one: usize, other: usize) -> usize {
    if other == 0 { one } else { greatest(other, one % other) }
}

/// How much a sample that lies `past` the `reach`th of those around it takes of each: a wave that fades out to
/// both sides.
fn table(past: f64, cutoff: f64, reach: usize) -> Vec<f32> {
    let takes = |at: usize| {
        let far = at as f64 - (reach - 1) as f64 - past;
        let wave = if far == 0.0 { 1.0 } else { (PI * cutoff * far).sin() / (PI * cutoff * far) };
        let turn = PI * (far / reach as f64).clamp(-1.0, 1.0);
        wave * (0.42 + 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos())
    };
    let takes: Vec<f64> = (0..2 * reach).map(takes).collect();
    // Together they are 1, so that nothing gets louder.
    let whole: f64 = takes.iter().sum();
    takes.iter().map(|takes| (takes / whole) as f32).collect()
}

/// Where each bar's pitches start and end, in Hz.
const BANDS: [(f32, f32); 5] = [(100.0, 250.0), (250.0, 500.0), (500.0, 1000.0), (1000.0, 2500.0), (2500.0, 8000.0)];
/// How loud a sound is for a bar to be empty and to be full, in dB below the loudest there is.
const QUIET: f32 = -60.0;
const LOUD: f32 = -10.0;
/// How much sound the bars look at: 32 ms.
const LOOKS: usize = 512;

/// How loud a sound is just now, in five bands of pitch.
pub struct Levels {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    held: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
}

impl Default for Levels {
    fn default() -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(LOOKS);
        let turn = |at: usize| std::f32::consts::TAU * at as f32 / LOOKS as f32;
        Self {
            window: (0..LOOKS).map(|at| 0.5 - 0.5 * turn(at).cos()).collect(),
            held: vec![0.0; LOOKS],
            spectrum: fft.make_output_vec(),
            fft,
        }
    }
}

impl Levels {
    /// Adds `sound`, at [`RATE`], and says how loud its end is in each band, from 0 to 1.
    pub fn hear(&mut self, sound: &[f32]) -> [f32; 5] {
        self.held.extend_from_slice(sound);
        self.held.drain(..self.held.len() - LOOKS);
        let mut cut: Vec<f32> = self.held.iter().zip(&self.window).map(|(sample, window)| sample * window).collect();
        self.fft.process(&mut cut, &mut self.spectrum).expect("both are made for this length");
        BANDS.map(|(low, high)| {
            let bin = |pitch: f32| (pitch * LOOKS as f32 / RATE as f32).round() as usize;
            let power: f32 = self.spectrum[bin(low)..bin(high)].iter().map(|bin| bin.norm_sqr()).sum();
            // The loudest wave there is comes to three eighths of a quarter of the window's square.
            let full = (LOOKS * LOOKS) as f32 * 3.0 / 32.0;
            let loud = 10.0 * (power / full).max(1e-12).log10();
            ((loud - QUIET) / (LOUD - QUIET)).clamp(0.0, 1.0)
        })
    }
}
