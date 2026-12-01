use crossword::dict::Dictionary;
use std::time::Instant;

const DEFAULT_DICT: &str = "all_french_words_normalized.json";

/// Temporary CLI for step 1: loads the dictionary and answers patterns given as arguments,
/// e.g. `crossword C_A_ ___TE`. Replaced by `gen` / `bench` subcommands in step 4.
fn main() {
    let patterns: Vec<String> = std::env::args().skip(1).collect();
    let start = Instant::now();
    let dict = match Dictionary::load_json(DEFAULT_DICT) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "loaded {} words (max length {}) in {:.0?}",
        dict.total_words(),
        dict.max_len(),
        start.elapsed()
    );
    for pattern in &patterns {
        let t = Instant::now();
        let hits = dict.matches(pattern);
        let preview: Vec<&str> = hits.iter().take(10).map(String::as_str).collect();
        println!("{pattern}: {} matches in {:.1?} {:?}", hits.len(), t.elapsed(), preview);
    }
}
