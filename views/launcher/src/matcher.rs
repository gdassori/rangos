//! The matcher (D08.10, "Ranking", step 1): how well a typed word matches a row's name.
//! Both strings are lowercase already: names are compared case-insensitively, and the
//! index keeps a lowercase copy of every name so that a keystroke allocates nothing here.

/// Match classes, best first. The order of the variants is the order of the ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// The word is the name.
    Exact,
    /// The name starts with the word.
    Prefix,
    /// The word starts a word inside the name (`fox` in `fire-fox`).
    WordStart,
    /// The letters of the word are in the name, in order.
    Subsequence,
    /// The word (three characters or more) is in the row's description.
    Description,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Exact => "exact",
            Class::Prefix => "prefix",
            Class::WordStart => "word",
            Class::Subsequence => "subsequence",
            Class::Description => "description",
        }
    }
}

/// A description is searched only from this many characters on.
pub const DESCRIPTION_MIN: usize = 3;

/// A word inside a name starts after any character that is neither a letter nor a digit.
fn word_start(name: &str, word: &str) -> Option<usize> {
    let advance = word.chars().next()?.len_utf8();
    let mut from = 0;
    while let Some(relative) = name[from..].find(word) {
        let i = from + relative;
        if i > 0 && name[..i].chars().next_back().is_some_and(|c| !c.is_alphanumeric()) {
            return Some(i);
        }
        // Resume one character after the rejected start, not after the whole match:
        // a qualifying word-start occurrence can overlap it.
        from = i + advance;
    }
    None
}

fn subsequence(name: &str, word: &str) -> bool {
    let mut n = name.chars();
    word.chars().all(|w| n.any(|c| c == w))
}

/// The class of `word` against `name`, or `None`. An empty word matches nothing.
pub fn name(name: &str, word: &str) -> Option<Class> {
    if word.is_empty() || word.len() > name.len() {
        return None;
    }
    if name == word {
        Some(Class::Exact)
    } else if name.starts_with(word) {
        Some(Class::Prefix)
    } else if word_start(name, word).is_some() {
        Some(Class::WordStart)
    } else if subsequence(name, word) {
        Some(Class::Subsequence)
    } else {
        None
    }
}

/// Whether `word` is found in a description: as it stands, and only from three characters on.
pub fn description(description: &str, word: &str) -> bool {
    word.chars().count() >= DESCRIPTION_MIN && description.contains(word)
}

/// The positions (in characters) of the letters of `name` that `word` matched, for a skin
/// that marks them. Empty when there is no match.
pub fn positions(name: &str, word: &str) -> Vec<usize> {
    let chars_before = |byte: usize| name[..byte].chars().count();
    let len = word.chars().count();
    match self::name(name, word) {
        Some(Class::Exact | Class::Prefix) => (0..len).collect(),
        Some(Class::WordStart) => {
            let at = chars_before(word_start(name, word).unwrap_or(0));
            (at..at + len).collect()
        }
        Some(Class::Subsequence) => {
            let mut out = Vec::with_capacity(len);
            let mut n = name.chars().enumerate();
            for w in word.chars() {
                if let Some((i, _)) = n.find(|&(_, c)| c == w) {
                    out.push(i);
                }
            }
            out
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_classes_of_a_name() {
        assert_eq!(name("tmux", "tmux"), Some(Class::Exact));
        assert_eq!(name("tmux", "tm"), Some(Class::Prefix));
        assert_eq!(name("fire-fox", "fox"), Some(Class::WordStart));
        assert_eq!(name("power off", "off"), Some(Class::WordStart));
        assert_eq!(name("a.b_c+d", "d"), Some(Class::WordStart));
        assert_eq!(name("firefox", "fox"), Some(Class::Subsequence));
        assert_eq!(name("firefox", "ffx"), Some(Class::Subsequence));
        assert_eq!(name("firefox", "xf"), None);
        assert_eq!(name("tmux", "tmuxx"), None);
        assert_eq!(name("tmux", ""), None);
        // A word that is in the name twice: the occurrence at a word start counts.
        assert_eq!(name("xfoo-foo", "foo"), Some(Class::WordStart));
        // Not ASCII only.
        assert_eq!(name("caffè-più", "più"), Some(Class::WordStart));
        assert!(Class::Exact < Class::Prefix && Class::Prefix < Class::WordStart);
        assert!(Class::WordStart < Class::Subsequence && Class::Subsequence < Class::Description);
    }

    #[test]
    fn overlapping_matches_still_find_a_word_start() {
        // The first occurrence is inside a word; a later overlapping one starts after a separator.
        assert_eq!(name("xfoo-foo-foo", "foo-foo"), Some(Class::WordStart));
        assert_eq!(positions("xfoo-foo-foo", "foo-foo"), [5, 6, 7, 8, 9, 10, 11]);
        // Select the earliest qualifying occurrence when there is more than one.
        assert_eq!(positions("xfoo-foo-foo-foo", "foo-foo"), [5, 6, 7, 8, 9, 10, 11]);
        // Exact and prefix still outrank a word start, and an interior match is a subsequence.
        assert_eq!(name("foo-foo", "foo-foo"), Some(Class::Exact));
        assert_eq!(name("foo-foo-foo", "foo-foo"), Some(Class::Prefix));
        assert_eq!(name("xabababa", "ababa"), Some(Class::Subsequence));
        assert_eq!(positions("xabababa", "ababa"), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn overlapping_matches_keep_unicode_boundaries_and_character_positions() {
        // The first letter and the separator are both multibyte characters.
        assert_eq!(name("xé·é·é", "é·é"), Some(Class::WordStart));
        assert_eq!(positions("xé·é·é", "é·é"), [3, 4, 5]);
        // A preceding non-ASCII letter or digit is not a separator.
        assert_eq!(name("界é", "é"), Some(Class::Subsequence));
        assert_eq!(name("９é", "é"), Some(Class::Subsequence));
        assert_eq!(positions("界é", "é"), [1]);
    }

    #[test]
    fn a_description_needs_three_characters() {
        assert!(description("process monitor", "mon"));
        assert!(description("process monitor", "ess mon"));
        assert!(!description("process monitor", "mo"));
        assert!(!description("process monitor", "xyz"));
        // Characters, not bytes: two letters of two bytes each are still two.
        assert!(!description("caffè più", "èè"));
    }

    #[test]
    fn the_matched_positions() {
        assert_eq!(positions("tmux", "tm"), [0, 1]);
        assert_eq!(positions("fire-fox", "fox"), [5, 6, 7]);
        assert_eq!(positions("firefox", "ffx"), [0, 4, 6]);
        assert_eq!(positions("caffè-più", "più"), [6, 7, 8]);
        assert!(positions("tmux", "zz").is_empty());
    }
}
