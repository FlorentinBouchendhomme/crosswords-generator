//! Random black-square layout generator.
//!
//! Randomized greedy: visit cells in random order and blacken each one if the grid still
//! satisfies every rule afterwards, until the target number of black squares is reached. If a
//! pass ends short of the target, start over with a new order. Grids are at most a few hundred
//! cells, so re-checking the rules after each placement costs microseconds.

use crate::grid::Grid;
use crate::rng::Rng;
use std::fmt;

/// Parameters of [`generate_skeleton`].
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonParams {
    pub width: usize,
    pub height: usize,
    /// Fraction of cells to make black, e.g. `0.12`.
    pub black_ratio: f64,
    /// Allowed pairs of side-by-side black squares (0 = none).
    pub max_adjacent_pairs: usize,
    /// Cap on 2-letter slots. French has few 2-letter words, so too many of them makes
    /// filling much harder; they are allowed, just limited.
    pub max_two_letter_slots: usize,
    /// Cap on black squares in one row / one column, so they spread over the grid instead
    /// of clustering (`None` = as even as possible: `ceil(target / rows)` per row and
    /// `ceil(target / columns)` per column).
    pub max_blacks_per_row: Option<usize>,
    pub max_blacks_per_col: Option<usize>,
    /// Greedy passes to try before giving up.
    pub attempts: usize,
}

impl SkeletonParams {
    /// Defaults for a `width` x `height` grid: 12% black, no adjacent blacks, about one
    /// 2-letter slot per 20 cells, black squares spread evenly over rows and columns.
    pub fn new(width: usize, height: usize) -> Self {
        SkeletonParams {
            width,
            height,
            black_ratio: 0.12,
            max_adjacent_pairs: 0,
            max_two_letter_slots: (width * height) / 20,
            max_blacks_per_row: None,
            max_blacks_per_col: None,
            attempts: 200,
        }
    }

    /// Number of black squares the ratio asks for.
    pub fn target_blacks(&self) -> usize {
        (self.black_ratio * (self.width * self.height) as f64).round() as usize
    }

    /// Effective per-row cap.
    pub fn row_cap(&self) -> usize {
        self.max_blacks_per_row
            .unwrap_or_else(|| self.target_blacks().div_ceil(self.height).max(1))
    }

    /// Effective per-column cap.
    pub fn col_cap(&self) -> usize {
        self.max_blacks_per_col
            .unwrap_or_else(|| self.target_blacks().div_ceil(self.width).max(1))
    }
}

/// [`generate_skeleton`] could not reach the target within the allowed attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkeletonError {
    pub target: usize,
    pub best: usize,
}

impl fmt::Display for SkeletonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not place {} black squares under the rules (best attempt: {})",
            self.target, self.best
        )
    }
}

impl std::error::Error for SkeletonError {}

/// Generate a grid with exactly `params.target_blacks()` black squares that passes
/// [`Grid::validate`] and has at most `params.max_two_letter_slots` 2-letter slots.
pub fn generate_skeleton(params: &SkeletonParams, rng: &mut Rng) -> Result<Grid, SkeletonError> {
    let target = params.target_blacks();
    let (row_cap, col_cap) = (params.row_cap(), params.col_cap());
    let mut best = 0;
    let mut order: Vec<usize> = (0..params.width * params.height).collect();
    for _ in 0..params.attempts.max(1) {
        let mut grid = Grid::new(params.width, params.height);
        let mut row_blacks = vec![0; params.height];
        let mut col_blacks = vec![0; params.width];
        let mut pairs = 0;
        let mut placed = 0;
        rng.shuffle(&mut order);
        for &cell in &order {
            if placed == target {
                break;
            }
            let (r, c) = grid.pos(cell);
            if row_blacks[r] >= row_cap || col_blacks[c] >= col_cap {
                continue;
            }
            if let Some(new_pairs) = try_place(&mut grid, cell, pairs, params) {
                pairs = new_pairs;
                placed += 1;
                row_blacks[r] += 1;
                col_blacks[c] += 1;
            }
        }
        if placed == target {
            debug_assert!(grid.validate(params.max_adjacent_pairs).is_ok());
            return Ok(grid);
        }
        best = best.max(placed);
    }
    Err(SkeletonError { target, best })
}

/// Blacken `cell` if every rule still holds; returns the new adjacent-pair count on success
/// and leaves the grid unchanged on failure.
fn try_place(grid: &mut Grid, cell: usize, pairs: usize, p: &SkeletonParams) -> Option<usize> {
    if grid.is_black_idx(cell) {
        return None;
    }
    let new_pairs = pairs + grid.black_neighbors(cell);
    if new_pairs > p.max_adjacent_pairs {
        return None;
    }
    let (r, c) = grid.pos(cell);
    grid.set_black(r, c, true);
    // Only the neighbours' runs changed, so only they can have lost their last word.
    let ok = grid
        .neighbors(cell)
        .all(|n| grid.is_black_idx(n) || grid.is_covered(n))
        && count_runs_of_len(grid, 2) <= p.max_two_letter_slots
        && grid.is_white_connected();
    if ok {
        Some(new_pairs)
    } else {
        grid.set_black(r, c, false);
        None
    }
}

/// Number of across + down white runs of exactly `len` cells.
pub fn count_runs_of_len(grid: &Grid, len: usize) -> usize {
    let mut count = 0;
    for r in 0..grid.height() {
        let mut run = 0;
        for c in 0..=grid.width() {
            if c < grid.width() && !grid.is_black(r, c) {
                run += 1;
            } else {
                count += usize::from(run == len);
                run = 0;
            }
        }
    }
    for c in 0..grid.width() {
        let mut run = 0;
        for r in 0..=grid.height() {
            if r < grid.height() && !grid.is_black(r, c) {
                run += 1;
            } else {
                count += usize::from(run == len);
                run = 0;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::EXAMPLE_9X13;
    use crate::slots::SlotMap;

    #[test]
    fn run_count_matches_slot_map() {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        let m = SlotMap::new(&g);
        for len in 2..=11 {
            assert_eq!(count_runs_of_len(&g, len), m.count_len(len), "len {len}");
        }
    }

    #[test]
    fn generated_grids_follow_the_rules() {
        let sizes = [(5, 5), (7, 7), (9, 9), (9, 13), (13, 13), (15, 15)];
        for (seed, &(w, h)) in sizes.iter().enumerate() {
            let p = SkeletonParams::new(w, h);
            let mut rng = Rng::new(seed as u64);
            for _ in 0..20 {
                let g = generate_skeleton(&p, &mut rng).expect("default params should succeed");
                assert_eq!(g.black_count(), p.target_blacks(), "{w}x{h}");
                assert_eq!(g.validate(0), Ok(()), "{w}x{h}\n{g}");
                assert!(SlotMap::new(&g).count_len(2) <= p.max_two_letter_slots);
            }
        }
    }

    #[test]
    fn adjacency_tolerance_is_respected() {
        let mut p = SkeletonParams::new(9, 13);
        p.black_ratio = 0.2;
        p.max_adjacent_pairs = 3;
        let mut rng = Rng::new(11);
        for _ in 0..20 {
            let g = generate_skeleton(&p, &mut rng).unwrap();
            assert!(g.adjacent_black_pairs() <= 3);
            assert_eq!(g.validate(3), Ok(()));
        }
    }

    #[test]
    fn blacks_are_spread_over_rows_and_columns() {
        let p = SkeletonParams::new(9, 13);
        assert_eq!((p.row_cap(), p.col_cap()), (2, 2)); // 14 blacks over 13 rows / 9 columns
        let mut rng = Rng::new(21);
        for _ in 0..50 {
            let g = generate_skeleton(&p, &mut rng).unwrap();
            for r in 0..g.height() {
                assert!((0..g.width()).filter(|&c| g.is_black(r, c)).count() <= 2);
            }
            for c in 0..g.width() {
                assert!((0..g.height()).filter(|&r| g.is_black(r, c)).count() <= 2);
            }
        }
    }

    #[test]
    fn same_seed_same_grid() {
        let p = SkeletonParams::new(9, 13);
        let a = generate_skeleton(&p, &mut Rng::new(5)).unwrap();
        let b = generate_skeleton(&p, &mut Rng::new(5)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn impossible_target_reports_best_attempt() {
        // 3x3 with 8 blacks cannot keep white cells connected and covered.
        let mut p = SkeletonParams::new(3, 3);
        p.black_ratio = 0.9;
        p.attempts = 5;
        let err = generate_skeleton(&p, &mut Rng::new(0)).unwrap_err();
        assert_eq!(err.target, 8);
        assert!(err.best < 8);
    }
}
