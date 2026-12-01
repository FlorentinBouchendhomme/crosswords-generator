//! End-to-end checks against the real French dictionary.
//!
//! The dictionary is not committed, so these tests skip themselves (with a message) when
//! `all_french_words_normalized.json` is missing, e.g. in CI.

use crossword::dict::Dictionary;
use crossword::grid::{Grid, EXAMPLE_9X13};
use crossword::rng::Rng;
use crossword::skeleton::{generate_skeleton, SkeletonParams};
use crossword::solver::{solve, verify, Limits, Outcome};

const DICT_PATH: &str = "all_french_words_normalized.json";

fn load() -> Option<Dictionary> {
    if !std::path::Path::new(DICT_PATH).exists() {
        eprintln!("skipped: {DICT_PATH} not found");
        return None;
    }
    Some(Dictionary::load_json(DICT_PATH).expect("dictionary should load"))
}

/// Fill `make_grid()` with restarts of `budget` nodes each; panics after `attempts` failures.
fn fill_with_restarts(
    dict: &Dictionary,
    seed: u64,
    budget: u64,
    attempts: usize,
    mut make_grid: impl FnMut(&mut Rng) -> Grid,
) {
    let mut rng = Rng::new(seed);
    for _ in 0..attempts {
        let grid = make_grid(&mut rng);
        let limits = Limits {
            max_nodes: Some(budget),
            ..Limits::default()
        };
        if let Outcome::Solved(fill) = solve(dict, &grid, limits, Rng::new(rng.next_u64())).outcome
        {
            assert_eq!(verify(dict, &grid, &fill), Ok(()));
            return;
        }
    }
    panic!("seed {seed}: no fill in {attempts} attempts");
}

#[test]
fn fills_the_example_layout_and_random_layouts() {
    let Some(dict) = load() else { return };
    assert!(dict.total_words() > 300_000);

    let example = Grid::from_pattern(EXAMPLE_9X13).unwrap();
    for seed in 0..5 {
        fill_with_restarts(&dict, seed, 2000, 50, |_| example.clone());
    }

    for (w, h) in [(7, 7), (9, 9), (9, 13)] {
        let params = SkeletonParams::new(w, h);
        for seed in 0..3 {
            fill_with_restarts(&dict, seed, 2000, 50, |rng| {
                generate_skeleton(&params, rng).unwrap()
            });
        }
    }
}
