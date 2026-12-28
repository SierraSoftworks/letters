//! What a microphone gives reaches the model whole, whatever its rate, and moves the right bars.

use letters_speech::{Levels, RATE, Resampler};

/// A second of one pitch at half the loudest there is.
fn wave(pitch: f32, rate: u32) -> Vec<f32> {
    let turn = std::f32::consts::TAU * pitch / rate as f32;
    (0..rate).map(|at| 0.5 * (turn * at as f32).sin()).collect()
}

/// How loud a sound is on average, without its ends.
fn loudness(sound: &[f32]) -> f32 {
    let middle = &sound[sound.len() / 4..sound.len() * 3 / 4];
    (middle.iter().map(|sample| sample * sample).sum::<f32>() / middle.len() as f32).sqrt()
}

#[test]
fn speech_keeps_its_length_and_loudness_from_every_rate() {
    for rate in [8_000, 16_000, 22_050, 44_100, 48_000, 96_000] {
        let mut resampler = Resampler::new(rate);
        // As a microphone gives it: in pieces that fit nothing.
        let made: Vec<f32> = wave(440.0, rate).chunks(441).flat_map(|piece| resampler.hear(piece)).collect();
        assert!(made.len().abs_diff(RATE) < 100, "{rate}: {} samples", made.len());
        assert!((loudness(&made) - loudness(&wave(440.0, 16_000))).abs() < 0.005, "{rate}: {}", loudness(&made));
    }
}

#[test]
fn a_pitch_too_high_for_the_model_does_not_come_back_as_another() {
    let made = Resampler::new(48_000).hear(&wave(11_000.0, 48_000));
    assert!(loudness(&made) < 0.001, "{}", loudness(&made));
}

#[test]
fn each_bar_answers_to_its_own_pitches() {
    for (bar, pitch) in [170.0, 370.0, 750.0, 1_700.0, 5_000.0].into_iter().enumerate() {
        let levels = Levels::default().hear(&wave(pitch, 16_000));
        assert!(levels[bar] > 0.9, "{pitch} Hz: {levels:?}");
        let others = levels.iter().enumerate().filter(|(other, _)| *other != bar);
        assert!(others.into_iter().all(|(_, level)| *level < 0.5), "{pitch} Hz: {levels:?}");
    }
    assert_eq!(Levels::default().hear(&vec![0.0; RATE]), [0.0; 5], "silence moves none");
}
