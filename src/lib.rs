//! Fast French crossword grid generator.
//!
//! Modules:
//! - [`bitset`]: fixed-size bitsets (the dictionary index).
//! - [`domain`]: reversible sparse bitsets, the word-candidate domains during search.
//! - [`dict`]: dictionary loading, normalization and the `(length, position, letter)` bitset index.
//! - [`rng`]: small seeded random number generator (reproducible, WASM-friendly).
//! - [`grid`]: black/white layout and the black-square rules.
//! - [`slots`]: across/down word slots and their crossings.
//! - [`skeleton`]: random black-square layout generator.
//! - [`solver`]: fills a layout with words (bitset domains, arc consistency, backtracking).
//! - [`generate`]: layout + fill with randomized restarts on several threads.

pub mod bitset;
pub mod dict;
pub mod domain;
pub mod generate;
pub mod grid;
pub mod rng;
pub mod skeleton;
pub mod slots;
pub mod solver;
