//! One dictation.

use std::sync::Arc;

use crate::mel::Mel;
use crate::model::{Memory, Model, Recall};
use crate::{Error, RATE};

/// More pieces than one step of 80 ms can hold, for a model that would not stop.
const MOST: usize = 10;

/// Hears one dictation, a stretch of about half a second at a time.
///
/// What it has written it never takes back.
pub struct Listener {
    model: Arc<Model>,
    prompt: Option<i32>,
    mel: Mel,
    /// The moments that are yet to be heard, after those that the next stretch looks back at.
    rows: Vec<f32>,
    /// Empty only while a step runs, and after one that failed.
    memory: Option<Memory>,
    recall: Recall,
    last: usize,
}

impl Listener {
    /// Starts a dictation in `language`, a tag such as `en-GB`.
    pub fn new(model: Arc<Model>, language: &str) -> Self {
        let (memory, recall) = model.blank();
        Self {
            prompt: model.prompt(language),
            mel: Mel::new(&model.filters),
            rows: vec![0.0; model.again * model.filters.shape.bands],
            memory: Some(memory),
            recall,
            last: model.pieces.len(),
            model,
        }
    }

    /// Adds `sound`, one channel at [`RATE`] with samples from -1 to 1. Gives back what was said since the last
    /// time, which starts with a space where it starts a word.
    pub fn hear(&mut self, sound: &[f32]) -> Result<String, Error> {
        let model = self.model.clone();
        let rows = &mut self.rows;
        self.mel.hear(&model.filters, sound, |bands| rows.extend_from_slice(bands));
        let bands = model.filters.shape.bands;
        let (step, whole) = (model.frames * bands, (model.again + model.frames) * bands);
        let mut said = String::new();
        while self.rows.len() >= whole {
            let memory = self.memory.take().ok_or_else(|| Error::new("The model failed before"))?;
            let (heard, memory) = model.encode(&self.rows[..whole], memory, self.prompt)?;
            self.memory = Some(memory);
            self.rows.drain(..step);
            for step in &heard {
                self.write(&model, step, &mut said)?;
            }
        }
        Ok(said)
    }

    /// Hears out what was said last. The model has to hear that nothing follows.
    pub fn end(&mut self) -> Result<String, Error> {
        self.hear(&vec![0.0; RATE + RATE / 5])
    }

    fn write(&mut self, model: &Model, step: &[f32], said: &mut String) -> Result<(), Error> {
        for _ in 0..MOST {
            let (piece, recall) = model.decode(step, self.last as i32, &self.recall)?;
            let Some(written) = model.pieces.get(piece) else { break };
            (self.last, self.recall) = (piece, recall);
            // A model of many languages also names the one it hears, as `<en-US>`.
            if !(written.starts_with('<') && written.ends_with('>')) {
                said.push_str(&written.replace('\u{2581}', " "));
            }
        }
        Ok(())
    }
}
