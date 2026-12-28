//! The words a word may be a form of, by its ending: "copies" may be "copy", "hoped" "hope" before "hop".
//!
//! These are guesses, and [`crate::Lexicon`] keeps the ones it has an entry for. Forms that follow no rule
//! ("ran", "mice") are listed in the data.

/// An ending and what stands in its place in the base word.
const ENDINGS: [(&str, &str); 19] = [
    ("'s", ""),
    ("s'", "s"),
    ("ies", "y"),
    ("ves", "f"),
    ("ves", "fe"),
    ("men", "man"),
    ("es", ""),
    ("es", "e"),
    ("s", ""),
    ("ied", "y"),
    ("ed", "e"),
    ("ed", ""),
    ("ing", "e"),
    ("ing", ""),
    ("ier", "y"),
    ("iest", "y"),
    ("er", ""),
    ("est", ""),
    ("ly", ""),
];

/// Base words `word` may be a form of, the likeliest first. `word` is folded.
pub(crate) fn bases(word: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (ending, instead) in ENDINGS {
        let Some(stem) = word.strip_suffix(ending) else { continue };
        if stem.chars().count() < 2 {
            continue;
        }
        found.push(format!("{stem}{instead}"));
        // A consonant doubled before the ending: "stopped", "bigger".
        let mut last = stem.chars().rev();
        if let (Some(a), Some(b)) = (last.next(), last.next())
            && a == b
            && instead.is_empty()
            && !"aeiou".contains(a)
        {
            found.push(stem[..stem.len() - a.len_utf8()].to_owned());
        }
        if ending == "er" || ending == "est" {
            found.push(format!("{stem}e"));
        }
    }
    found.dedup();
    found
}
