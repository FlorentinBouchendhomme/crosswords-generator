//! Fast French crossword grid generator.
//!
//! Modules:
//! - [`bitset`]: fixed-size bitsets used as word-candidate domains.
//! - [`dict`]: dictionary loading, normalization and the `(length, position, letter)` bitset index.

pub mod bitset;
pub mod dict;
