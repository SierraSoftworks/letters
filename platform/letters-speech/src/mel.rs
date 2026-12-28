//! What the model is shown of a sound: how loud each pitch is, a hundred times a second.
//!
//! It has to be what the model was trained on, so the numbers here are those of NeMo's preprocessor.

use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use serde::Deserialize;

use crate::RATE;

/// How much of each sample the next one loses, which lifts the high pitches of speech.
const LIFT: f32 = 0.97;
/// Keeps the logarithm of silence finite.
const FLOOR: f32 = 1.0 / (1 << 24) as f32;

#[derive(Deserialize)]
pub struct Shape {
    pub bands: usize,
    pub fft: usize,
    pub window: usize,
    pub hop: usize,
}

/// The tables that every sound is measured with.
pub struct Filters {
    pub shape: Shape,
    window: Vec<f32>,
    /// For each band, its first bin and how much of each bin from there on it takes.
    bands: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn RealToComplex<f32>>,
}

impl Filters {
    pub fn new(shape: Shape) -> Self {
        let last = shape.window as f32 - 1.0;
        let window = (0..shape.window).map(|at| 0.5 - 0.5 * (TAU * at as f32 / last).cos()).collect();
        let step = pitch(RATE as f64 / 2.0) / (shape.bands + 1) as f64;
        let edges: Vec<f64> = (0..shape.bands + 2).map(|at| frequency(step * at as f64)).collect();
        let bands = edges.windows(3).map(|edges| band(edges, shape.fft)).collect();
        let fft = RealFftPlanner::new().plan_fft_forward(shape.fft);
        Self { shape, window, bands, fft }
    }
}

/// How much a band that rises from the first of three frequencies to the second, and falls to the third,
/// takes of each bin.
fn band(edges: &[f64], fft: usize) -> (usize, Vec<f32>) {
    let (low, peak, high) = (edges[0], edges[1], edges[2]);
    let takes = |bin: usize| {
        let at = bin as f64 * RATE as f64 / fft as f64;
        ((at - low) / (peak - low)).min((high - at) / (high - peak)).max(0.0)
    };
    let first = (0..=fft / 2).find(|bin| takes(*bin) > 0.0).unwrap_or_default();
    let bins = (first..=fft / 2).map(takes).take_while(|takes| *takes > 0.0);
    // A wide band weighs no more than a narrow one.
    (first, bins.map(|takes| (takes * 2.0 / (high - low)) as f32).collect())
}

/// Slaney's scale of pitch: even steps of frequency up to 1 kHz, and even ratios above.
fn pitch(frequency: f64) -> f64 {
    if frequency < 1000.0 { frequency * 3.0 / 200.0 } else { 15.0 + (frequency / 1000.0).ln() * 27.0 / 6.4_f64.ln() }
}

fn frequency(pitch: f64) -> f64 {
    if pitch < 15.0 { pitch * 200.0 / 3.0 } else { 1000.0 * ((pitch - 15.0) * 6.4_f64.ln() / 27.0).exp() }
}

/// Measures one sound as it comes.
pub struct Mel {
    /// The samples that windows to come still look at, lifted.
    held: Vec<f32>,
    last: f32,
    spectrum: Vec<Complex<f32>>,
}

impl Mel {
    pub fn new(filters: &Filters) -> Self {
        // The first window has its middle on the first sample.
        let held = vec![0.0; filters.shape.window / 2];
        Self { held, last: 0.0, spectrum: filters.fft.make_output_vec() }
    }

    /// Adds `sound`, and gives `each` the bands of every moment that is now complete.
    pub fn hear(&mut self, filters: &Filters, sound: &[f32], mut each: impl FnMut(&[f32])) {
        for sample in sound {
            self.held.push(sample - LIFT * self.last);
            self.last = *sample;
        }
        let shape = &filters.shape;
        let before = (shape.fft - shape.window) / 2;
        let (mut cut, mut bands) = (vec![0.0; shape.fft], vec![0.0; shape.bands]);
        let mut start = 0;
        while start + shape.window <= self.held.len() {
            cut.fill(0.0);
            for ((cut, sample), window) in cut[before..].iter_mut().zip(&self.held[start..]).zip(&filters.window) {
                *cut = sample * window;
            }
            filters.fft.process(&mut cut, &mut self.spectrum).expect("both are made for this length");
            for (band, (first, takes)) in bands.iter_mut().zip(&filters.bands) {
                let power = takes.iter().zip(&self.spectrum[*first..]).map(|(takes, bin)| takes * bin.norm_sqr());
                *band = (power.sum::<f32>() + FLOOR).ln();
            }
            each(&bands);
            start += shape.hop;
        }
        self.held.drain(..start);
    }
}
