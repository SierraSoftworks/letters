//! The file of words (`data/en.lookup`, written by `scripts/lookup-data.py`) and how an entry is read from it.
//!
//! A header counts the words, the meanings and the chunks, and gives where each chunk ends. Every chunk is
//! text, deflated by itself:
//!
//! - the kinds of meaning, a line each: a kind of word, a tab, a subject;
//! - the words, a line each;
//! - the forms that follow no rule: a form, a tab, the words it is a form of with `|` between;
//! - the words' lines, [`BLOCK`] to a chunk. Tabs part a line's fields. `/us/gb` is how the word is said in
//!   the meanings after it, and a number is a meaning, with `!` and the word's opposites in that meaning;
//! - the meanings, [`BLOCK`] to a chunk: kind, definition, example, the words that share it, near words.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use crate::entry::{Accent, Entry, Group, Meaning};
use crate::near::Sounds;
use crate::{fold, forms};

/// Words or meanings to a chunk.
const BLOCK: usize = 256;
const MAGIC: &[u8] = b"LTLK\x01";
/// More than any chunk unpacks to. A file that claims more is not one of ours.
const LARGEST: usize = 8 << 20;
/// Words that mean the same, and the opposite, shown with a meaning.
const SYNONYMS: usize = 6;
const ANTONYMS: usize = 3;

/// Why bytes are not a file of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexiconError {
    /// Not a file of words, or one from a newer Letters.
    Format,
    /// Cut short or damaged.
    Damaged,
}

impl fmt::Display for LexiconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Format => "not a file of words this version reads",
            Self::Damaged => "the file of words is damaged",
        })
    }
}

impl std::error::Error for LexiconError {}

/// Lines of text kept as one string.
#[derive(Default)]
pub(crate) struct Lines {
    text: String,
    ends: Vec<u32>,
}

impl Lines {
    pub fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.ends.push(self.text.len() as u32);
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn get(&self, at: usize) -> &str {
        let start = if at == 0 { 0 } else { self.ends[at - 1] as usize };
        &self.text[start..self.ends[at] as usize]
    }
}

/// The words, as written and as compared, and their order as compared.
pub(crate) struct Names {
    pub written: Lines,
    pub folded: Lines,
    pub order: Vec<u32>,
}

impl Names {
    /// The places in `order` of the words that start with `key`.
    pub fn starting(&self, key: &str) -> std::ops::Range<usize> {
        let from = self.order.partition_point(|&i| self.folded.get(i as usize) < key);
        let len = self.order[from..].partition_point(|&i| self.folded.get(i as usize).starts_with(key));
        from..from + len
    }

    /// The words that are `key` when compared, in the file's order.
    fn exactly(&self, key: &str) -> Vec<u32> {
        let from = self.order.partition_point(|&i| self.folded.get(i as usize) < key);
        self.order[from..].iter().copied().take_while(|&i| self.folded.get(i as usize) == key).collect()
    }
}

/// The words of one language.
pub struct Lexicon {
    bytes: Cow<'static, [u8]>,
    /// Where the chunks start in `bytes`, and where each ends after that.
    body: usize,
    ends: Vec<u32>,
    words: usize,
    meanings: usize,
    kinds: Vec<(String, String)>,
    names: OnceLock<Names>,
    irregular: OnceLock<HashMap<String, Vec<String>>>,
    sounds: OnceLock<Sounds>,
}

/// The English words compiled into the build. `None` in a build with the `provided` feature.
pub fn english() -> Option<&'static Lexicon> {
    #[cfg(not(feature = "provided"))]
    {
        static ENGLISH: OnceLock<Lexicon> = OnceLock::new();
        let bundled: &'static [u8] = include_bytes!("../data/en.lookup");
        Some(ENGLISH.get_or_init(|| Lexicon::read(bundled).expect("the bundled words are valid")))
    }
    #[cfg(feature = "provided")]
    None
}

impl Lexicon {
    /// Reads the header of a file of words. Its chunks are unpacked as lookups need them.
    pub fn read(bytes: impl Into<Cow<'static, [u8]>>) -> Result<Self, LexiconError> {
        let bytes = bytes.into();
        let head = bytes.strip_prefix(MAGIC).ok_or(LexiconError::Format)?;
        let number = |at: usize| -> Result<usize, LexiconError> {
            let four = head.get(at * 4..at * 4 + 4).ok_or(LexiconError::Damaged)?;
            Ok(u32::from_le_bytes(four.try_into().expect("four bytes")) as usize)
        };
        let (words, meanings, chunks) = (number(0)?, number(1)?, number(2)?);
        let expected = 3 + words.div_ceil(BLOCK) + meanings.div_ceil(BLOCK);
        if chunks != expected || head.len() / 4 < 3 + chunks {
            return Err(LexiconError::Damaged);
        }
        let ends: Vec<u32> = (0..chunks).map(|i| number(3 + i).map(|end| end as u32)).collect::<Result<_, _>>()?;
        let body = MAGIC.len() + (3 + chunks) * 4;
        let last = ends.last().copied().unwrap_or(0) as usize;
        if ends.windows(2).any(|pair| pair[0] > pair[1]) || body + last > bytes.len() {
            return Err(LexiconError::Damaged);
        }
        let mut lexicon = Self {
            bytes,
            body,
            ends,
            words,
            meanings,
            kinds: Vec::new(),
            names: OnceLock::new(),
            irregular: OnceLock::new(),
            sounds: OnceLock::new(),
        };
        let kinds = lexicon.chunk(0).ok_or(LexiconError::Damaged)?;
        lexicon.kinds = kinds
            .lines()
            .map(|line| line.split_once('\t').unwrap_or((line, "")))
            .map(|(k, h)| (k.to_owned(), h.to_owned()))
            .collect();
        Ok(lexicon)
    }

    /// How many words there are.
    pub fn len(&self) -> usize {
        self.words
    }

    pub fn is_empty(&self) -> bool {
        self.words == 0
    }

    /// A chunk's text. `None` where the file is damaged.
    fn chunk(&self, at: usize) -> Option<String> {
        let start = if at == 0 { 0 } else { *self.ends.get(at - 1)? as usize };
        let packed = self.bytes.get(self.body + start..self.body + *self.ends.get(at)? as usize)?;
        let text = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, LARGEST).ok()?;
        String::from_utf8(text).ok()
    }

    pub(crate) fn names(&self) -> &Names {
        self.names.get_or_init(|| {
            let (mut written, mut folded) = (Lines::default(), Lines::default());
            for word in self.chunk(1).unwrap_or_default().lines().take(self.words) {
                written.push(word);
                folded.push(&fold(word));
            }
            let mut order: Vec<u32> = (0..written.len() as u32).collect();
            order.sort_by(|&a, &b| folded.get(a as usize).cmp(folded.get(b as usize)).then(a.cmp(&b)));
            Names { written, folded, order }
        })
    }

    fn irregular(&self) -> &HashMap<String, Vec<String>> {
        self.irregular.get_or_init(|| {
            let text = self.chunk(2).unwrap_or_default();
            let pairs = text.lines().filter_map(|line| line.split_once('\t'));
            pairs.map(|(form, of)| (fold(form), of.split('|').map(str::to_owned).collect())).collect()
        })
    }

    pub(crate) fn sounds(&self) -> &Sounds {
        self.sounds.get_or_init(|| Sounds::of(self))
    }

    /// The lines of the block of words that holds word `at / BLOCK * BLOCK`.
    pub(crate) fn word_lines(&self, block: usize) -> Option<String> {
        (block < self.words.div_ceil(BLOCK)).then(|| self.chunk(3 + block)).flatten()
    }

    pub(crate) fn word_blocks(&self) -> usize {
        self.words.div_ceil(BLOCK)
    }

    /// The words `asked` may be a form of that have an entry, as compared: listed forms first, then those
    /// its ending suggests. A form listed with an empty word is not read by its ending ("his" is not "hi"
    /// with an s), and an ending never leads to an abbreviation ("was" is not "WA" with an s).
    fn bases(&self, asked: &str) -> Vec<String> {
        let key = fold(asked);
        let names = self.names();
        let listed = self.irregular().get(&key);
        let guessed = match listed.is_some_and(|words| words.iter().any(String::is_empty)) {
            true => Vec::new(),
            false => forms::bases(&key),
        };
        let shouted = |word: &str| word.chars().count() > 1 && !word.chars().any(char::is_lowercase);
        let fits = |base: &str| {
            let mut written = names.exactly(base).into_iter().map(|i| names.written.get(i as usize));
            written.any(|word| {
                let start: String = asked.chars().take(word.chars().count()).collect();
                !shouted(word) || shouted(&start)
            })
        };
        let mut found: Vec<String> = Vec::new();
        for base in listed.into_iter().flatten().filter(|word| !word.is_empty()).map(|word| fold(word)) {
            if base != key && !found.contains(&base) && !names.exactly(&base).is_empty() {
                found.push(base);
            }
        }
        for base in guessed {
            if base != key && !found.contains(&base) && fits(&base) {
                found.push(base);
            }
        }
        found
    }

    /// Whether `word` has an entry, as itself or as a form of another word.
    pub fn knows(&self, word: &str) -> bool {
        let key = fold(word);
        !key.is_empty() && (!self.names().exactly(&key).is_empty() || !self.bases(word.trim()).is_empty())
    }

    /// Whether `word` is spelt as a word with an entry is written, for a spelling checker. Stricter than
    /// [`Lexicon::knows`], which would pass a typing slip: the capitals must be the entry's (but for a first
    /// capital or a word all in capitals), accents count, the only forms are a plain plural and a possessive,
    /// and a word under four letters is left to the checker's own list, where a slip is likeliest.
    pub fn spells(&self, word: &str) -> bool {
        let word = word.trim().replace('\u{2019}', "'");
        let bare = word.strip_suffix("'s").unwrap_or(&word);
        let names = self.names();
        let has = |spelt: &str| {
            let small = spelt.to_lowercase();
            let mut rest = spelt.chars().skip(1);
            let loud = spelt.starts_with(char::is_uppercase)
                && (rest.clone().all(char::is_lowercase) || !rest.any(char::is_lowercase));
            let mut written = names.exactly(&fold(spelt)).into_iter().map(|i| names.written.get(i as usize));
            spelt.chars().count() >= 4 && written.any(|written| written == spelt || (loud && written == small))
        };
        has(bare) || bare.strip_suffix('s').is_some_and(|one| !one.ends_with('s') && has(one))
    }

    /// The entry for a word or a short phrase, however it is capitalised. A form of a word ("ran", "mice")
    /// gets the entry of the word it is a form of, unless it is a word of its own ("saw"), which names the
    /// other in [`Entry::also`]. `None` for a word the dictionary does not have.
    pub fn entry(&self, word: &str, accent: Accent) -> Option<Entry> {
        let asked = word.trim();
        let key = fold(asked);
        if key.is_empty() {
            return None;
        }
        let names = self.names();
        // A word in small letters before a name: "are" is a form of "be", not of "Be".
        let written = |key: &str| {
            let all = names.exactly(key).into_iter().map(|i| names.written.get(i as usize));
            all.min_by_key(|word| *word != key).map(str::to_owned)
        };
        let mut bases = self.bases(asked);
        let mut own = names.exactly(&key);
        let from_form = own.is_empty();
        if from_form {
            own = names.exactly(bases.first()?);
            bases.remove(0);
        }
        // The word as it was written comes first, "Polish" before "polish" when that is what was asked, and
        // then the word in small letters before a name.
        own.sort_by_key(|&i| {
            let written = names.written.get(i as usize);
            (written != asked, written != names.folded.get(i as usize))
        });
        let mut blocks = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();
        for &at in &own {
            self.gather(at as usize, accent, &mut blocks, &mut groups);
        }
        if groups.is_empty() {
            return None;
        }
        let word = names.written.get(own[0] as usize).to_owned();
        Some(Entry {
            asked: (from_form && fold(&word) != key).then(|| asked.to_owned()),
            word,
            groups,
            also: bases.iter().filter_map(|base| written(base)).take(3).collect(),
        })
    }

    /// Adds the meanings of word `at` to `groups`.
    fn gather(&self, at: usize, accent: Accent, blocks: &mut HashMap<usize, Option<String>>, groups: &mut Vec<Group>) {
        let Some(lines) = self.word_lines(at / BLOCK) else { return };
        let Some(line) = lines.lines().nth(at % BLOCK) else { return };
        let own = fold(self.names().written.get(at));
        let mut said: Option<String> = None;
        for field in line.split('\t').filter(|field| !field.is_empty()) {
            if let Some(voices) = field.strip_prefix('/') {
                said = pronounced(voices, accent);
                continue;
            }
            let (number, against) = field.split_once('!').unwrap_or((field, ""));
            let Ok(meaning) = number.parse::<usize>() else { continue };
            if meaning >= self.meanings {
                continue;
            }
            let block = meaning / BLOCK;
            let text = blocks.entry(block).or_insert_with(|| self.chunk(3 + self.word_blocks() + block));
            let Some(row) = text.as_deref().and_then(|text| text.lines().nth(meaning % BLOCK)) else { continue };
            let mut fields = row.split('\t');
            let mut next = || fields.next().unwrap_or("");
            let Some((kind, hint)) = next().parse::<usize>().ok().and_then(|kind| self.kinds.get(kind)) else {
                continue;
            };
            let (definition, example, members, near) = (next(), next(), next(), next());
            let others = |list: &str| -> Vec<String> {
                let mut kept: Vec<String> = Vec::new();
                for other in list.split('|').filter(|other| !other.is_empty() && fold(other) != own) {
                    if !kept.iter().any(|k| k == other) {
                        kept.push(other.to_owned());
                    }
                }
                kept
            };
            let mut synonyms = others(members);
            if synonyms.is_empty() {
                synonyms = others(near);
            }
            synonyms.truncate(SYNONYMS);
            let mut antonyms = others(against);
            antonyms.truncate(ANTONYMS);
            let made = Meaning {
                definition: definition.to_owned(),
                example: (!example.is_empty()).then(|| example.to_owned()),
                synonyms,
                antonyms,
            };
            match groups.iter_mut().find(|g| g.kind == *kind && g.hint == *hint && g.said == said) {
                Some(group) => group.meanings.push(made),
                None => groups.push(Group {
                    kind: kind.clone(),
                    hint: hint.clone(),
                    said: said.clone(),
                    meanings: vec![made],
                }),
            }
        }
    }
}

/// The pronunciation to give from `us/gb`, the second of which is left out where it is the same.
pub(crate) fn pronounced(voices: &str, accent: Accent) -> Option<String> {
    let (us, gb) = voices.split_once('/').unwrap_or((voices, ""));
    let said = if accent == Accent::British && !gb.is_empty() { gb } else { us };
    (!said.is_empty()).then(|| said.to_owned())
}
