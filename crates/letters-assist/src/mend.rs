//! Words that were misheard in dictation, and what they were meant to be.

use std::ops::Range;

/// A sentence as it was heard, with what tells how its words were meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Heard {
    pub sentence: String,
    /// The paragraph it stands in, with the sentence itself.
    pub paragraph: String,
    /// Names the document writes elsewhere.
    pub names: Vec<String>,
}

/// Words to put in the place of misheard ones.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Fix {
    /// Where in the sentence the misheard words stand, in bytes.
    pub at: Range<usize>,
    pub meant: String,
}

/// Which model puts misheard words right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mender<'a> {
    /// The most recent of the service's quick class, or of its usual one if it has none.
    Quick,
    /// The one that answers the author's questions, as [`crate::Service::ask`] takes it.
    Assistant(Option<&'a str>),
}

/// The most words one correction may take out or put in.
#[cfg(feature = "services")]
const WORDS: usize = 4;

#[cfg(feature = "services")]
impl Heard {
    /// Those of `said`, pairs of what was heard and what was meant, that put a misheard word right and do no
    /// more: the words stand in the sentence once, and what replaces them sounds or reads much the same.
    pub(crate) fn kept(&self, said: impl IntoIterator<Item = (String, String)>) -> Vec<Fix> {
        let mut kept: Vec<Fix> = said.into_iter().filter_map(|(heard, meant)| self.fix(&heard, &meant)).collect();
        kept.sort_by_key(|fix| fix.at.start);
        kept.dedup_by(|next, before| next.at.start < before.at.end);
        kept
    }

    fn fix(&self, heard: &str, meant: &str) -> Option<Fix> {
        let start = self.once(heard.trim())?;
        let (heard, meant) = (words(heard), words(meant));
        // Only the words that change are marked on the page, not those quoted around them.
        let before = heard.iter().zip(&meant).take_while(|(heard, meant)| heard.1 == meant.1).count();
        let room = heard.len().min(meant.len()) - before;
        let after = heard.iter().rev().zip(meant.iter().rev()).take(room);
        let after = after.take_while(|(heard, meant)| heard.1 == meant.1).count();
        let (heard, meant) = (&heard[before..heard.len() - after], &meant[before..meant.len() - after]);
        if heard.is_empty() || meant.is_empty() || heard.len().max(meant.len()) > WORDS {
            return None;
        }
        let at = start + heard[0].0..start + heard[heard.len() - 1].0 + heard[heard.len() - 1].1.len();
        let meant = meant.iter().map(|word| word.1).collect::<Vec<_>>().join(" ");
        alike(&self.sentence[at.clone()], &meant).then_some(Fix { at, meant })
    }

    /// Where `words` stand in the sentence, if they do so exactly once.
    fn once(&self, words: &str) -> Option<usize> {
        if words.is_empty() {
            return None;
        }
        let edge = |side: Option<char>| side.is_none_or(|char| !char.is_alphanumeric());
        let mut found = self.sentence.match_indices(words).map(|(at, _)| at).filter(|&at| {
            let (before, after) = (&self.sentence[..at], &self.sentence[at + words.len()..]);
            edge(before.chars().next_back()) && edge(after.chars().next())
        });
        found.next().filter(|_| found.next().is_none())
    }
}

/// The words of `text`, each with where it starts from the first of them.
#[cfg(feature = "services")]
fn words(text: &str) -> Vec<(usize, &str)> {
    let text = text.trim();
    text.split_whitespace().map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word)).collect()
}

/// Whether one could be misheard for the other. A model that improves the author's words is not wanted here.
#[cfg(feature = "services")]
fn alike(heard: &str, meant: &str) -> bool {
    let letters = |text: &str| -> Vec<char> {
        text.chars().filter(|char| char.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    };
    let (heard, meant) = (letters(heard), letters(meant));
    let near = |one: &[char], other: &[char], most: usize| distance(one, other) * most <= one.len().max(other.len());
    // "to" and "two", or "write" and "right", share few letters and nearly all of their sound.
    near(&heard, &meant, 2) || near(&sound(&heard), &sound(&meant), 3)
}

/// Roughly how English letters sound: the consonants, with those that sound the same written the same.
#[cfg(feature = "services")]
fn sound(letters: &[char]) -> Vec<char> {
    let word: String = letters.iter().collect();
    let word = [("ph", "f"), ("gh", ""), ("kn", "n"), ("ck", "k"), ("qu", "k"), ("x", "ks")]
        .iter()
        .fold(word, |word, (written, said)| word.replace(written, said));
    let mut sound: Vec<char> = word
        .chars()
        .filter(|char| !"aeiouwhy".contains(*char))
        .map(|char| match char {
            'c' | 'q' => 'k',
            'z' => 's',
            'd' => 't',
            'g' => 'j',
            'b' => 'p',
            'v' => 'f',
            char => char,
        })
        .collect();
    sound.dedup();
    sound
}

/// How many letters have to be added, left out or swapped to make one the other.
#[cfg(feature = "services")]
fn distance(one: &[char], other: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (above, a) in one.iter().enumerate() {
        let mut corner = above;
        row[0] = above + 1;
        for (left, b) in other.iter().enumerate() {
            let swapped = corner + usize::from(a != b);
            corner = row[left + 1];
            row[left + 1] = swapped.min(corner + 1).min(row[left] + 1);
        }
    }
    row[other.len()]
}
