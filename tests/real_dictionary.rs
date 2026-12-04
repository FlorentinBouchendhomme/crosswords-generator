//! End-to-end checks against the real French dictionary.
//!
//! The dictionary is not committed, so these tests skip themselves (with a message) when
//! `all_french_words_normalized.json` is missing, e.g. in CI.

use crossword::dict::Dictionary;
use crossword::generate::{generate, GenerateParams, Layout};
use crossword::grid::{Grid, EXAMPLE_9X13};
use crossword::skeleton::SkeletonParams;
use crossword::solver::verify;

const DICT_PATH: &str = "all_french_words_normalized.json";

fn load() -> Option<Dictionary> {
    if !std::path::Path::new(DICT_PATH).exists() {
        eprintln!("skipped: {DICT_PATH} not found");
        return None;
    }
    Some(Dictionary::load_json(DICT_PATH).expect("dictionary should load"))
}

fn generate_and_check(dict: &Dictionary, layout: Layout, seed: u64) {
    let params = GenerateParams::new(layout);
    let g = generate(dict, &params, seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    assert_eq!(verify(dict, &g.grid, &g.fill), Ok(()));
}

#[test]
fn fills_the_example_layout_and_random_layouts() {
    let Some(dict) = load() else { return };
    assert!(dict.total_words() > 300_000);

    let example = Grid::from_pattern(EXAMPLE_9X13).unwrap();
    for seed in 0..5 {
        generate_and_check(&dict, Layout::Fixed(example.clone()), seed);
    }
    for (w, h) in [(7, 7), (9, 9), (9, 13), (11, 11)] {
        for seed in 0..3 {
            generate_and_check(&dict, Layout::Random(SkeletonParams::new(w, h)), seed);
        }
    }
}
