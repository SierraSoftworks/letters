//! What a model can be asked for.

/// What one model can do for the author. Every model answers questions about a passage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Able {
    /// Whether it works with the tools that a chat and a written passage take.
    pub tools: bool,
    /// Whether its changes can be trusted to go onto the page before the author has seen them.
    pub edits: bool,
    pub draws: bool,
    pub charts: bool,
    pub paints: bool,
    /// How much it holds at once, in tokens, where that is less than a document may take.
    pub room: Option<u32>,
}

impl Able {
    pub const ALL: Self = Self { tools: true, edits: true, draws: true, charts: true, paints: true, room: None };

    /// How much of a document a chat has room for, in bytes. `None` is all of any that is read at once.
    pub fn holds(&self) -> Option<usize> {
        self.room.map(|room| share(room, INSTRUCTIONS))
    }
}

/// How many bytes of a request a token stands for, on the safe side.
pub(crate) const BYTES: usize = 3;
/// What the instructions of a chat and its tools take, in tokens.
const INSTRUCTIONS: usize = 2_200;

/// How much fits beside `instructions` in a model that holds `room` tokens, in bytes.
pub(crate) fn share(room: u32, instructions: usize) -> usize {
    let room = usize::try_from(room).unwrap_or(usize::MAX);
    // A quarter is left for the answer.
    (room - room / 4).saturating_sub(instructions).saturating_mul(BYTES)
}
