//! Measures a shrunk model on recordings whose text is known, such as LibriSpeech's `test-clean`.
//!
//!     cargo run --release -p letters-speech --example measure -- MODEL RECORDINGS [THREADS] [MOST]
//!
//! Each recording is fed as a microphone would give it, a stretch at a time. Prints how many words came out
//! wrong and how long a stretch took, and writes what was said and what was heard to `heard.tsv`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use letters_speech::{Listener, Model, RATE};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asked: Vec<String> = std::env::args().collect();
    let [_, model, recordings, rest @ ..] = asked.as_slice() else {
        return Err("measure MODEL RECORDINGS [THREADS] [MOST]".into());
    };
    let threads = rest.first().map_or(Ok(2), |threads| threads.parse())?;
    let most = rest.get(1).map_or(Ok(usize::MAX), |most| most.parse())?;

    let opening = Instant::now();
    let model = Arc::new(Model::open(Path::new(model), threads)?);
    println!("opened in {:.1?} for {threads} threads", opening.elapsed());

    let mut said = BTreeMap::new();
    texts(Path::new(recordings), &mut said)?;
    let mut table = std::fs::File::create("heard.tsv")?;
    let (mut words, mut wrong, mut sound, mut spent) = (0, 0, Duration::ZERO, Duration::ZERO);
    let mut steps = Vec::new();
    for (name, (file, text)) in said.iter().take(most) {
        let samples = read(file)?;
        let mut listener = Listener::new(model.clone(), "en");
        let mut heard = String::new();
        // A hundredth of a second at a time: a call that takes long is one that ran the model.
        for part in samples.chunks(RATE / 100) {
            let started = Instant::now();
            heard += &listener.hear(part)?;
            let took = started.elapsed();
            spent += took;
            if took > Duration::from_millis(2) {
                steps.push(took);
            }
        }
        heard += &listener.end()?;
        let (want, got) = (plain(text), plain(&heard));
        words += want.len();
        wrong += distance(&want, &got);
        sound += Duration::from_secs_f64(samples.len() as f64 / RATE as f64);
        writeln!(table, "{name}\t{}\t{}\t{}", want.join(" "), got.join(" "), heard.trim())?;
    }
    steps.sort();
    let at = |part: f64| {
        let at = ((steps.len() as f64 * part) as usize).min(steps.len().saturating_sub(1));
        steps.get(at).copied().unwrap_or_default()
    };
    println!("{} recordings, {:.0?} of sound, {words} words", said.len().min(most), sound);
    println!("words wrong: {:.2}%", 100.0 * wrong as f64 / words.max(1) as f64);
    println!("time spent per second of sound: {:.3} s", spent.as_secs_f64() / sound.as_secs_f64().max(1e-9));
    println!("a stretch took {:.0?} at the median, {:.0?} at 95%, {:.0?} at most", at(0.5), at(0.95), at(1.0));
    Ok(())
}

/// The text of each recording under `folder`, from the `*.trans.txt` files beside them.
fn texts(folder: &Path, said: &mut BTreeMap<String, (PathBuf, String)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            texts(&path, said)?;
        } else if path.to_string_lossy().ends_with(".trans.txt") {
            for line in std::fs::read_to_string(&path)?.lines() {
                if let Some((name, text)) = line.split_once(' ') {
                    said.insert(name.to_owned(), (path.with_file_name(format!("{name}.flac")), text.to_owned()));
                }
            }
        }
    }
    Ok(())
}

fn read(file: &Path) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let mut reader = claxon::FlacReader::open(file)?;
    let info = reader.streaminfo();
    if info.sample_rate as usize != RATE || info.channels != 1 {
        return Err(format!("{} is not one channel at {RATE} Hz", file.display()).into());
    }
    let full = (1u32 << (info.bits_per_sample - 1)) as f32;
    Ok(reader.samples().map(|sample| sample.map(|sample| sample as f32 / full)).collect::<Result<_, _>>()?)
}

/// The words alone, as the recordings' texts have them: no capitals and no punctuation.
fn plain(text: &str) -> Vec<String> {
    let kept = |letter: char| letter.is_alphanumeric() || letter == '\'' || letter.is_whitespace();
    let text: String = text.to_lowercase().replace('-', " ").chars().filter(|letter| kept(*letter)).collect();
    text.split_whitespace().map(str::to_owned).collect()
}

/// How many words have to be changed, added or left out to make one text of the other.
fn distance(want: &[String], got: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=got.len()).collect();
    for (at, word) in want.iter().enumerate() {
        let mut before = row[0];
        row[0] = at + 1;
        for (to, other) in got.iter().enumerate() {
            let changed = before + usize::from(word != other);
            before = row[to + 1];
            row[to + 1] = changed.min(before + 1).min(row[to] + 1);
        }
    }
    row[got.len()]
}
