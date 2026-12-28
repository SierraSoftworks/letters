//! The words a person may mean by what they typed: words that start with it, and words close to it in
//! spelling or in sound, since a word is often looked up by someone who has only heard it.
//!
//! A word's sound is a rough key: consonants as they are said, every run of vowels as one mark. It is made
//! from the word's pronunciation where the dictionary has one, and from its letters, which is also all
//! there is of what was typed. "nolej" and "knowledge" share a key, and so do "fenomenon" and "phenomenon".

use crate::data::Lines;
use crate::fold;
use crate::{Lexicon, Match};

/// What typing must reach before close words are looked for: shorter, and half the dictionary is close.
const SHORTEST: usize = 3;
/// Close words listed after the ones that start with what was typed.
const CLOSE: usize = 5;

/// Every word's sound keys and how many meanings it has, in the file's order.
pub(crate) struct Sounds {
    spelt: Lines,
    said: Lines,
    weight: Vec<u8>,
}

impl Sounds {
    pub fn of(lexicon: &Lexicon) -> Self {
        let names = lexicon.names();
        let (mut spelt, mut said, mut weight) = (Lines::default(), Lines::default(), Vec::new());
        for block in 0..lexicon.word_blocks() {
            let lines = lexicon.word_lines(block).unwrap_or_default();
            let mut lines = lines.lines();
            for at in block * 256..((block + 1) * 256).min(names.written.len()) {
                let line = lines.next().unwrap_or("");
                let voice = line.strip_prefix('/').map(|rest| rest.split(['/', '\t']).next().unwrap_or(""));
                spelt.push(&spelt_key(names.folded.get(at)));
                said.push(&voice.map(said_key).unwrap_or_default());
                let count = line.split('\t').filter(|field| field.starts_with(|c: char| c.is_ascii_digit())).count();
                weight.push(count.min(255) as u8);
            }
        }
        Self { spelt, said, weight }
    }
}

/// Collapses a run of one mark into a single mark.
fn squeezed(key: Vec<u8>) -> String {
    let mut out = String::with_capacity(key.len());
    for mark in key {
        if out.as_bytes().last() != Some(&mark) {
            out.push(mark as char);
        }
    }
    out
}

/// A word's sound, from its letters.
pub(crate) fn spelt_key(word: &str) -> String {
    let mut letters: Vec<u8> = word.bytes().filter(u8::is_ascii_lowercase).collect();
    let vowel = |c: u8| b"aeiou".contains(&c);
    if let [.., before, b'e'] = letters[..]
        && !vowel(before)
    {
        letters.pop();
    }
    let mut at = match letters[..] {
        [b'k', b'n', ..] | [b'w', b'r', ..] | [b'p', b's' | b'n', ..] => 1,
        _ => 0,
    };
    let mut key = Vec::with_capacity(letters.len());
    while at < letters.len() {
        let rest = &letters[at..];
        let (mark, took): (&[u8], usize) = match rest {
            [b't' | b's', b'i', b'o', b'n', ..] => (b"S", 1),
            [b't', b'c', b'h', ..] => (b"C", 3),
            [b'c', b'h', ..] => (b"C", 2),
            [b's', b'h', ..] => (b"S", 2),
            [b'p', b'h', ..] => (b"f", 2),
            [b't', b'h', ..] => (b"T", 2),
            [b'c', b'k', ..] => (b"k", 2),
            [b'q', b'u', ..] => (b"kw", 2),
            [b'x', ..] => (b"ks", 1),
            [b'd', b'g', ..] => (b"J", 2),
            [b'j', ..] => (b"J", 1),
            [b'c', b'e' | b'i' | b'y', ..] => (b"s", 1),
            [b'c', ..] => (b"k", 1),
            [b'z', ..] => (b"s", 1),
            [b'n', b'g', ..] => (b"n", 2),
            [b'g', b'h', ..] => (b"", 2),
            [b'r' | b'w', b'h', ..] => (&rest[..1], 2),
            [c, ..] if vowel(*c) || *c == b'y' => (b"a", 1),
            [c, ..] => (std::slice::from_ref(c), 1),
            [] => break,
        };
        key.extend_from_slice(mark);
        at += took;
    }
    squeezed(key)
}

/// A word's sound, from its pronunciation in the International Phonetic Alphabet.
pub(crate) fn said_key(ipa: &str) -> String {
    let mut key = Vec::with_capacity(ipa.len());
    let mut marks = ipa.chars().peekable();
    while let Some(mark) = marks.next() {
        let next = marks.peek().copied();
        let put: &[u8] = match mark {
            // Stress, syllable breaks, length and what is optional say nothing a typed word could match.
            'ˈ' | 'ˌ' | '.' | '(' | ')' | 'ː' | 'j' | '\u{0300}'..='\u{036f}' => b"",
            't' if next == Some('ʃ') => {
                marks.next();
                b"C"
            }
            'd' if next == Some('ʒ') => {
                marks.next();
                b"J"
            }
            'ʃ' | 'ʒ' => b"S",
            'θ' | 'ð' => b"T",
            'ŋ' => b"n",
            'ɡ' => b"g",
            'ɹ' | 'ɾ' => b"r",
            'ɚ' | 'ɝ' => b"ar",
            'z' => b"s",
            'a' | 'e' | 'i' | 'o' | 'u' => b"a",
            c if c.is_ascii_lowercase() => {
                key.push(c as u8);
                b""
            }
            _ => b"a",
        };
        key.extend_from_slice(put);
    }
    squeezed(key)
}

/// How many slips make `a` into `b`, where two letters that changed places are one slip.
fn slips(a: &[u8], b: &[u8]) -> usize {
    let width = b.len() + 1;
    let mut rows = vec![0usize; (a.len() + 1) * width];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i * width + j] = if i == 0 || j == 0 {
                i + j
            } else {
                let mut least = (rows[(i - 1) * width + j] + 1)
                    .min(rows[i * width + j - 1] + 1)
                    .min(rows[(i - 1) * width + j - 1] + usize::from(a[i - 1] != b[j - 1]));
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    least = least.min(rows[(i - 2) * width + j - 2] + 1);
                }
                least
            };
        }
    }
    rows[a.len() * width + b.len()]
}

/// How many letters must change to make `a` into `b`: 9 where their lengths alone are more than 2 apart.
fn far(a: &[u8], b: &[u8], row: &mut Vec<u8>) -> u8 {
    if a.len().abs_diff(b.len()) > 2 {
        return 9;
    }
    row.clear();
    row.extend((0..=b.len()).map(|i| i.min(255) as u8));
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = (i + 1).min(255) as u8;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + u8::from(x != y));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// How close a word is to what was typed, the closest least: see [`Lexicon::close`].
type Rank = (u8, bool, u8, usize, std::cmp::Reverse<u8>);

impl Lexicon {
    /// Up to `limit` words `typed` may be meant to be: the words that start with it, those with the most
    /// meanings first, then the word it is a form of, then words close to it in spelling or in sound.
    pub fn matches(&self, typed: &str, limit: usize) -> Vec<Match> {
        let key = fold(typed);
        if key.is_empty() || limit == 0 {
            return Vec::new();
        }
        let (names, sounds) = (self.names(), self.sounds());
        let rank = |&i: &u32| {
            let word = names.folded.get(i as usize);
            (word != key, std::cmp::Reverse(sounds.weight[i as usize]), word.len(), i)
        };
        let mut starts: Vec<u32> = names.order[names.starting(&key)].to_vec();
        starts.sort_by_key(rank);
        let mut found: Vec<u32> = Vec::new();
        let add = |found: &mut Vec<u32>, i: u32| {
            let word = names.folded.get(i as usize);
            if found.len() < limit && !found.iter().any(|&f| names.folded.get(f as usize) == word) {
                found.push(i);
            }
        };
        // A form goes to its word before the words that only start like it: "ran" to "run" before "range".
        if starts.first().is_none_or(|&i| names.folded.get(i as usize) != key)
            && let Some(entry) = self.entry(typed, crate::Accent::American)
            && let Some(&i) = names.order[names.starting(&fold(&entry.word))].first()
        {
            add(&mut found, i);
        }
        for i in starts {
            add(&mut found, i);
        }
        if found.len() < limit {
            for i in self.close(&key).into_iter().take(CLOSE) {
                add(&mut found, i);
            }
        }
        let listed = found.into_iter().map(|i| names.written.get(i as usize));
        listed
            .map(|word| Match { word: word.to_owned(), meaning: self.first_meaning(word).unwrap_or_default() })
            .collect()
    }

    /// The first thing the dictionary says `word` means.
    fn first_meaning(&self, word: &str) -> Option<String> {
        let entry = self.entry(word, crate::Accent::American)?;
        Some(entry.groups.first()?.meanings.first()?.definition.clone())
    }

    /// The words close to `key` in spelling or in sound, the closest first.
    fn close(&self, key: &str) -> Vec<u32> {
        let typed = key.as_bytes();
        if key.chars().count() < SHORTEST {
            return Vec::new();
        }
        let (names, sounds) = (self.names(), self.sounds());
        let sound = spelt_key(key);
        let sound = sound.as_bytes();
        let mut row = Vec::new();
        let mut found: Vec<(Rank, u32)> = Vec::new();
        for at in 0..names.written.len() {
            let word = names.folded.get(at).as_bytes();
            let (spelt, said) = (sounds.spelt.get(at).as_bytes(), sounds.said.get(at).as_bytes());
            let by_sound =
                far(sound, spelt, &mut row).min(if said.is_empty() { 9 } else { far(sound, said, &mut row) });
            let by_letters = far(typed, word, &mut row);
            // A longer word allows more slips, in its letters and in its sound.
            let close = by_sound == 0
                || (by_sound == 1 && sound.len() >= 5)
                || (by_sound == 2 && sound.len() >= 9)
                || (typed.len() >= 5 && by_letters <= if typed.len() >= 6 { 2 } else { 1 });
            let tier = if close {
                by_sound.min(by_letters)
            } else if sound.len() >= 4
                && word.len() > typed.len()
                && (spelt.starts_with(sound) || (!said.is_empty() && said.starts_with(sound)))
            {
                // The start of a longer word, written as it sounds: "fenom" for "phenomenon".
                3
            } else {
                continue;
            };
            // Among words as close, one that starts with the same sound comes first, then the one that sounds
            // closest, then the fewest slips in its letters, then the word with the most meanings.
            let starts_apart = spelt.first() != sound.first() && said.first() != sound.first();
            let weight = std::cmp::Reverse(sounds.weight[at]);
            found.push(((tier, starts_apart, by_sound, slips(typed, word), weight), at as u32));
        }
        found.sort();
        found.into_iter().map(|(_, at)| at).collect()
    }
}
