//! The model on disk, and one step of each of its halves.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use rten::{ModelOptions, NodeId, RunOptions, ThreadPool, Value, ValueOrView};
use rten_tensor::Tensor;
use rten_tensor::prelude::*;
use serde::Deserialize;

use crate::Error;
use crate::mel::{Filters, Shape};

/// The files of a model, which lie in one folder.
pub const FILES: [&str; 4] = ["speech.json", "decoder.onnx", "encoder.onnx", "encoder.data"];

/// What `speech.json` says.
#[derive(Deserialize)]
struct Told {
    pieces: Vec<String>,
    frames: usize,
    again: usize,
    channel: Vec<usize>,
    time: Vec<usize>,
    state: Vec<usize>,
    mel: Shape,
    prompts: BTreeMap<String, i32>,
}

/// A speech model that has been read. It serves any number of listeners.
pub struct Model {
    pub(crate) filters: Filters,
    /// The words are written with these. The number after the last means that nothing was said.
    pub(crate) pieces: Vec<String>,
    /// How many moments the encoder takes at a time, after how many that it has seen already.
    pub(crate) frames: usize,
    pub(crate) again: usize,
    /// The number of each language, for a model that has to be told what it hears.
    prompts: BTreeMap<String, i32>,
    encoder: Half,
    decoder: Half,
    /// How large what the halves remember is.
    remembers: [Vec<usize>; 2],
    recalls: Vec<usize>,
    options: RunOptions,
}

struct Half {
    model: rten::Model,
    takes: Vec<NodeId>,
    gives: Vec<NodeId>,
}

impl Half {
    fn new(model: rten::Model, takes: &[&str], gives: &[&str]) -> Result<Self, Error> {
        let ids = |names: &[&str]| names.iter().map(|name| model.node_id(name)).collect::<Result<_, _>>();
        let (takes, gives) = (ids(takes).map_err(Error::new)?, ids(gives).map_err(Error::new)?);
        Ok(Self { model, takes, gives })
    }

    fn run<const N: usize>(&self, given: Vec<ValueOrView>, options: &RunOptions) -> Result<[Value; N], Error> {
        let given = self.takes.iter().copied().zip(given).collect();
        let made = self.model.run(given, &self.gives, Some(options.clone())).map_err(Error::new)?;
        made.try_into().map_err(|_| Error::new("The model gives something else"))
    }
}

/// What the encoder remembers of the sound so far.
pub(crate) struct Memory(Value, Value, Value);

/// What the decoder remembers of the words so far.
pub(crate) struct Recall(Value, Value);

impl Model {
    /// Reads the model in `folder`, to be run on this many `threads`.
    pub fn open(folder: &Path, threads: usize) -> Result<Self, Error> {
        let told = fs::read(folder.join("speech.json")).map_err(Error::new)?;
        let told: Told = serde_json::from_slice(&told).map_err(Error::new)?;
        let mut options = ModelOptions::with_all_ops();
        let decoder = options.load_file(folder.join("decoder.onnx")).map_err(Error::new)?;
        // Laid out for the processor once, the weights are multiplied more than twice as fast. The system can
        // drop the mapped file from memory after that.
        options.prepack_weights(true);
        // SAFETY: nothing in Letters writes to a model once it is in its folder: a download is moved there
        // when it is whole, and taking one out unlinks it, which leaves the mapping as it is.
        let encoder = unsafe { options.load_mmap(folder.join("encoder.onnx")) }.map_err(Error::new)?;
        let mut sound = vec!["sound", "real", "channel", "time", "length"];
        if !told.prompts.is_empty() {
            sound.push("prompt");
        }
        let heard = ["heard", "steps", "channel_next", "time_next", "length_next"];
        let words = (["heard", "last", "count", "state", "cell"], ["scores", "state_next", "cell_next"]);
        Ok(Self {
            filters: Filters::new(told.mel),
            pieces: told.pieces,
            frames: told.frames,
            again: told.again,
            prompts: told.prompts,
            encoder: Half::new(encoder, &sound, &heard)?,
            decoder: Half::new(decoder, &words.0, &words.1)?,
            remembers: [told.channel, told.time],
            recalls: told.state,
            options: RunOptions::default().with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(threads)))),
        })
    }

    /// The number of `language`, a tag such as `en-GB`: its own, or that of its first part alone. A model that
    /// knows many languages finds out by itself which one is spoken when it has neither.
    pub(crate) fn prompt(&self, language: &str) -> Option<i32> {
        let first = language.split('-').next().unwrap_or_default();
        [language, first, "auto"].iter().find_map(|tag| self.prompts.get(*tag)).copied()
    }

    pub(crate) fn blank(&self) -> (Memory, Recall) {
        let zeros = |shape: &[usize]| Value::from(Tensor::<f32>::zeros(shape));
        let [channel, time] = &self.remembers;
        let memory = Memory(zeros(channel), zeros(time), Tensor::<i32>::zeros(&[1]).into());
        (memory, Recall(zeros(&self.recalls), zeros(&self.recalls)))
    }

    /// What the encoder makes of the next stretch of sound, given as rows of bands: a row for each step of 80 ms.
    /// Only the first `real` rows are sound, where a dictation ends within the stretch.
    pub(crate) fn encode(
        &self,
        rows: &[f32],
        real: usize,
        memory: Memory,
        prompt: Option<i32>,
    ) -> Result<(Vec<Vec<f32>>, Memory), Error> {
        let sound = Tensor::from_data(&[1, self.again + self.frames, self.filters.shape.bands], rows.to_vec());
        let sound = sound.permuted(&[0, 2, 1]).to_tensor();
        let Memory(channel, time, length) = memory;
        let real = Tensor::from([real as i32]);
        let mut given = vec![sound.into(), real.into(), channel.into(), time.into(), length.into()];
        given.extend(prompt.map(|prompt| Tensor::from([prompt]).into()));
        let [heard, steps, channel, time, length] = self.encoder.run(given, &self.options)?;
        let heard: Tensor<f32> = heard.try_into().map_err(Error::new)?;
        let steps: Tensor<i32> = steps.try_into().map_err(Error::new)?;
        let steps = steps.iter().next().map_or(0, |steps| *steps as usize);
        let all = heard.permuted(&[0, 2, 1]).to_vec();
        let heard = all.chunks_exact(heard.size(1)).take(steps).map(<[f32]>::to_vec).collect();
        Ok((heard, Memory(channel, time, length)))
    }

    /// The likeliest piece after `last` in one step of what was heard, and what the decoder remembers once it is
    /// written.
    pub(crate) fn decode(&self, step: &[f32], last: i32, recall: &Recall) -> Result<(usize, Recall), Error> {
        let step = Tensor::from_data(&[1, step.len(), 1], step.to_vec());
        let last = Tensor::from_data(&[1, 1], vec![last]);
        let given = vec![
            step.into(),
            last.into(),
            Tensor::from([1]).into(),
            recall.0.as_view().into(),
            recall.1.as_view().into(),
        ];
        let [scores, state, cell] = self.decoder.run(given, &self.options)?;
        let scores: Tensor<f32> = scores.try_into().map_err(Error::new)?;
        let best = scores.iter().enumerate().max_by(|(_, one), (_, other)| one.total_cmp(other));
        Ok((best.map(|(piece, _)| piece).unwrap_or_default(), Recall(state, cell)))
    }
}
