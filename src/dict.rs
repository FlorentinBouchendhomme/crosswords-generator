//! Dictionary loading, normalization and bitset index.
//!
// ! Words are grouped by length into a [`LengthBucket`]. Inside a bucket each word has a dense
// ! integer id, and for every `(position, letter)` pair the bucket stores a [`Bitset`] of the ids
// ! whose letter at that position is `letter`. A pattern such as `C_A_` is then answered by
// ! ANDing two bitsets, and the solver's slot domains are just bitsets over these ids.

use crate::bitset::Bitset;
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

/// Words shorter than this are ignored (one-letter runs are not words in a crossword).
pub const MIN_WORD_LEN: usize = 2;

/// Number of letters in the alphabet used by the grid (A..=Z).
pub const ALPHABET: usize = 26;

/// Normalize a raw dictionary entry to the grid alphabet.
///
/// Uppercases, strips common French accents, removes hyphens, spaces and apostrophes
/// (`"porte-monnaie"` -> `"PORTEMONNAIE"`), and returns `None` if anything outside `A..=Z`
/// remains or the result is shorter than [`MIN_WORD_LEN`].
pub fn normalize_word(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let mapped = match ch {
            '-' | ' ' | '\'' | '\u{2019}' => {
                continue;
            }
            'à' | 'â' | 'ä' | 'À' | 'Â' | 'Ä' => 'A',
            'ç' | 'Ç' => 'C',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'î' | 'ï' | 'Î' | 'Ï' => 'I',
            'ô' | 'ö' | 'Ô' | 'Ö' => 'O',
            'ù' | 'û' | 'ü' | 'Ù' | 'Û' | 'Ü' => 'U',
            'ÿ' | 'Ÿ' => 'Y',
            'œ' | 'Œ' => {
                out.push_str("OE");
                continue;
            }
            'æ' | 'Æ' => {
                out.push_str("AE");
                continue;
            }
            c => c.to_ascii_uppercase(),
        };
        if !mapped.is_ascii_uppercase() {
            return None;
        }
        out.push(mapped);
    }
    (out.len() >= MIN_WORD_LEN).then_some(out)
}

/// All dictionary words of one length, with the `(position, letter)` bitset index.
#[derive(Debug, Clone)]
pub struct LengthBucket {
    len: usize,
    /// Flat buffer: word `id` occupies `letters[id*len .. (id+1)*len]`, letters are `0..26`.
    letters: Vec<u8>,
    /// `index[pos * 26 + letter]` = ids with `letter` at `pos`.
    index: Vec<Bitset>,
}

impl LengthBucket {
    fn new(len: usize, words: &[&str]) -> Self {
        let n = words.len();
        let mut letters = Vec::with_capacity(n * len);
        let mut index = vec![Bitset::empty(n); len * ALPHABET];
        for (id, w) in words.iter().enumerate() {
            for (pos, b) in w.bytes().enumerate() {
                let l = b - b'A';
                letters.push(l);
                index[pos * ALPHABET + (l as usize)].set(id);
            }
        }
        LengthBucket {
            len,
            letters,
            index,
        }
    }

    /// Word length of this bucket.
    pub fn word_len(&self) -> usize {
        self.len
    }

    /// Number of words in this bucket.
    pub fn count(&self) -> usize {
        self.letters.len() / self.len
    }

    /// Letters (`0..26`) of word `id`.
    #[inline]
    pub fn word(&self, id: usize) -> &[u8] {
        &self.letters[id * self.len..(id + 1) * self.len]
    }

    /// Word `id` as an uppercase string.
    pub fn word_string(&self, id: usize) -> String {
        self.word(id)
            .iter()
            .map(|&l| (b'A' + l) as char)
            .collect()
    }

    /// Ids of words having `letter` (`0..26`) at `pos`.
    #[inline]
    pub fn with_letter(&self, pos: usize, letter: u8) -> &Bitset {
        &self.index[pos * ALPHABET + (letter as usize)]
    }

    /// Bitset of every word in this bucket.
    pub fn all(&self) -> Bitset {
        Bitset::full(self.count())
    }

    /// Ids matching a pattern such as `"C_A_"` (`_` or `.` = any letter).
    /// Returns `None` if the pattern has the wrong length or invalid characters.
    pub fn filter(&self, pattern: &str) -> Option<Bitset> {
        if pattern.len() != self.len {
            return None;
        }
        let mut set = self.all();
        for (pos, b) in pattern.bytes().enumerate() {
            match b {
                b'_' | b'.' => {}
                b'A'..=b'Z' => set.and_with(self.with_letter(pos, b - b'A')),
                b'a'..=b'z' => set.and_with(self.with_letter(pos, b - b'a')),
                _ => {
                    return None;
                }
            }
        }
        Some(set)
    }
}

/// Error returned by [`Dictionary::load_json`].
#[derive(Debug)]
pub enum DictError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Format(&'static str),
}

impl fmt::Display for DictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DictError::Io(e) => write!(f, "cannot read dictionary: {e}"),
            DictError::Json(e) => write!(f, "invalid dictionary JSON: {e}"),
            DictError::Format(m) => write!(f, "unexpected dictionary format: {m}"),
        }
    }
}

impl std::error::Error for DictError {}

/// The whole dictionary, bucketed by word length.
#[derive(Debug, Clone)]
pub struct Dictionary {
    /// `buckets[len]`, `None` when no word has that length.
    buckets: Vec<Option<LengthBucket>>,
}

impl Dictionary {
    /// Build from raw entries. Entries are normalized with [`normalize_word`]; invalid ones are
    /// skipped and duplicates (after normalization) are kept once. Ids are alphabetical.
    pub fn from_words<I, S>(raw: I) -> Self where I: IntoIterator<Item = S>, S: AsRef<str> {
        let unique: BTreeSet<String> = raw
            .into_iter()
            .filter_map(|w| normalize_word(w.as_ref()))
            .collect();
        let max_len = unique.iter().map(String::len).max().unwrap_or(0);
        let mut grouped: Vec<Vec<&str>> = vec![Vec::new(); max_len + 1];
        for w in &unique {
            grouped[w.len()].push(w);
        }
        let buckets = grouped
            .iter()
            .enumerate()
            .map(|(len, ws)| (!ws.is_empty()).then(|| LengthBucket::new(len, ws)))
            .collect();
        Dictionary { buckets }
    }

    /// Load a JSON file that is either `{"words": [...]}` or a plain `[...]` array of strings.
    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, DictError> {
        let text = std::fs::read_to_string(path).map_err(DictError::Io)?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(DictError::Json)?;
        let list = match &value {
            serde_json::Value::Array(a) => a,
            serde_json::Value::Object(o) =>
                o
                    .get("words")
                    .and_then(|w| w.as_array())
                    .ok_or(DictError::Format("object without a \"words\" array"))?,
            _ => {
                return Err(DictError::Format("expected an array or {\"words\": [...]}"));
            }
        };
        Ok(Self::from_words(list.iter().filter_map(|v| v.as_str())))
    }

    /// Bucket of words with exactly `len` letters.
    pub fn bucket(&self, len: usize) -> Option<&LengthBucket> {
        self.buckets.get(len).and_then(Option::as_ref)
    }

    /// Longest word length present.
    pub fn max_len(&self) -> usize {
        self.buckets.len().saturating_sub(1)
    }

    /// Total number of (normalized, unique) words.
    pub fn total_words(&self) -> usize {
        self.buckets.iter().flatten().map(LengthBucket::count).sum()
    }

    /// Number of words matching `pattern` (`_` or `.` = any letter).
    pub fn pattern_count(&self, pattern: &str) -> usize {
        self.bucket(pattern.len())
            .and_then(|b| b.filter(pattern))
            .map_or(0, |s| s.count())
    }

    /// Words matching `pattern`, alphabetically.
    pub fn matches(&self, pattern: &str) -> Vec<String> {
        let Some(b) = self.bucket(pattern.len()) else {
            return Vec::new();
        };
        let Some(set) = b.filter(pattern) else {
            return Vec::new();
        };
        set.iter_ones()
            .map(|id| b.word_string(id))
            .collect()
    }

    /// True if `word` (uppercase, no wildcards) is in the dictionary.
    pub fn contains(&self, word: &str) -> bool {
        word.bytes().all(|b| b.is_ascii_uppercase()) && self.pattern_count(word) == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Dictionary {
        Dictionary::from_words([
            "chat",
            "CHAT",
            "char",
            "chou",
            "rat",
            "ras",
            "rot",
            "été",
            "porte-monnaie",
            "l'an",
            "a",
            "x2y",
            "Œuf",
            "bi",
        ])
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize_word("été").as_deref(), Some("ETE"));
        assert_eq!(normalize_word("porte-monnaie").as_deref(), Some("PORTEMONNAIE"));
        assert_eq!(normalize_word("l'an").as_deref(), Some("LAN"));
        assert_eq!(normalize_word("Œuf").as_deref(), Some("OEUF"));
        assert_eq!(normalize_word("bi").as_deref(), Some("BI"));
        assert_eq!(normalize_word("a"), None);
        assert_eq!(normalize_word("x2y"), None);
    }

    #[test]
    fn dedup_and_buckets() {
        let d = sample();
        // "CHAT" deduplicated; "a" and "x2y" dropped.
        assert_eq!(d.total_words(), 11);
        assert_eq!(d.bucket(2).unwrap().count(), 1); // BI
        assert_eq!(d.bucket(3).unwrap().count(), 5); // ETE LAN RAS RAT ROT
        assert_eq!(d.bucket(4).unwrap().count(), 4); // CHAR CHAT CHOU OEUF
        assert!(d.bucket(5).is_none());
        assert_eq!(d.max_len(), 12);
    }

    #[test]
    fn patterns() {
        let d = sample();
        assert_eq!(d.matches("CHA_"), vec!["CHAR", "CHAT"]);
        assert_eq!(d.pattern_count("CH__"), 3);
        assert_eq!(d.pattern_count("R_T"), 2);
        assert_eq!(d.pattern_count("r.s"), 1);
        assert_eq!(d.pattern_count("____"), 4);
        assert_eq!(d.pattern_count("ZZZ"), 0);
        assert_eq!(d.pattern_count("_____"), 0);
        assert_eq!(d.pattern_count("C?AT"), 0);
        assert!(d.contains("CHOU"));
        assert!(!d.contains("CH_U"));
    }

    #[test]
    fn word_ids_are_alphabetical_and_indexed() {
        let d = sample();
        let b = d.bucket(3).unwrap();
        let words: Vec<String> = (0..b.count()).map(|i| b.word_string(i)).collect();
        assert_eq!(words, vec!["ETE", "LAN", "RAS", "RAT", "ROT"]);
        let r_first: Vec<usize> = b
            .with_letter(0, b'R' - b'A')
            .iter_ones()
            .collect();
        assert_eq!(r_first, vec![2, 3, 4]);
    }

    #[test]
    fn load_json_formats() {
        let dir = std::env::temp_dir();
        let p1 = dir.join("crossword_test_obj.json");
        std::fs::write(&p1, r#"{"words": ["chat", "rat"]}"#).unwrap();
        assert_eq!(Dictionary::load_json(&p1).unwrap().total_words(), 2);
        let p2 = dir.join("crossword_test_arr.json");
        std::fs::write(&p2, r#"["chat"]"#).unwrap();
        assert_eq!(Dictionary::load_json(&p2).unwrap().total_words(), 1);
        std::fs::write(&p2, r#"{"nope": 1}"#).unwrap();
        assert!(Dictionary::load_json(&p2).is_err());
    }
}
