//! Crossword grid layout (black / white cells) and the black-square rules.
//!
//! Rules checked by [`Grid::validate`]:
//! - at most `max_adjacent_pairs` pairs of orthogonally adjacent black squares
//!   (diagonal neighbours are always fine);
//! - every white cell belongs to at least one word of 2+ letters (across or down);
//! - all white cells form one 4-connected region.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    width: usize,
    height: usize,
    black: Vec<bool>,
}

/// Why a grid breaks the rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleViolation {
    /// More adjacent black pairs than allowed (`found`, `allowed`).
    AdjacentBlacks { found: usize, allowed: usize },
    /// A white cell at `(row, col)` is in no word of 2+ letters.
    UncoveredCell { row: usize, col: usize },
    /// White cells are split into several regions (or there are none).
    Disconnected,
}

impl fmt::Display for RuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuleViolation::AdjacentBlacks { found, allowed } => {
                write!(f, "{found} adjacent black pairs (allowed: {allowed})")
            }
            RuleViolation::UncoveredCell { row, col } => {
                write!(f, "white cell ({row}, {col}) is not part of any word")
            }
            RuleViolation::Disconnected => write!(f, "white cells are not all connected"),
        }
    }
}

impl Grid {
    /// All-white grid.
    pub fn new(width: usize, height: usize) -> Self {
        assert!(width > 0 && height > 0, "grid must be at least 1x1");
        Grid {
            width,
            height,
            black: vec![false; width * height],
        }
    }

    /// Parse a layout: one line per row, `#` = black, `.` = white. Blank lines and
    /// surrounding whitespace are ignored.
    pub fn from_pattern(pattern: &str) -> Result<Self, String> {
        let rows: Vec<&str> = pattern
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let height = rows.len();
        let width = rows.first().map_or(0, |r| r.len());
        if height == 0 || width == 0 {
            return Err("empty pattern".into());
        }
        let mut grid = Grid::new(width, height);
        for (r, line) in rows.iter().enumerate() {
            if line.len() != width {
                return Err(format!(
                    "row {r} has length {}, expected {width}",
                    line.len()
                ));
            }
            for (c, ch) in line.chars().enumerate() {
                match ch {
                    '#' => grid.set_black(r, c, true),
                    '.' => {}
                    other => {
                        return Err(format!("unexpected character {other:?} at ({r}, {c})"));
                    }
                }
            }
        }
        Ok(grid)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Number of cells.
    pub fn size(&self) -> usize {
        self.black.len()
    }

    /// Flat index of `(row, col)`.
    #[inline]
    pub fn idx(&self, row: usize, col: usize) -> usize {
        row * self.width + col
    }

    /// `(row, col)` of a flat index.
    #[inline]
    pub fn pos(&self, idx: usize) -> (usize, usize) {
        (idx / self.width, idx % self.width)
    }

    #[inline]
    pub fn is_black(&self, row: usize, col: usize) -> bool {
        self.black[self.idx(row, col)]
    }

    #[inline]
    pub fn is_black_idx(&self, idx: usize) -> bool {
        self.black[idx]
    }

    pub fn set_black(&mut self, row: usize, col: usize, black: bool) {
        let i = self.idx(row, col);
        self.black[i] = black;
    }

    pub fn black_count(&self) -> usize {
        self.black.iter().filter(|&&b| b).count()
    }

    pub fn black_ratio(&self) -> f64 {
        (self.black_count() as f64) / (self.size() as f64)
    }

    /// Flat indices of the orthogonal neighbours of `idx`.
    pub fn neighbors(&self, idx: usize) -> impl Iterator<Item = usize> {
        let (r, c) = self.pos(idx);
        let (w, h) = (self.width, self.height);
        [
            (r > 0).then(|| idx - w),
            (r + 1 < h).then(|| idx + w),
            (c > 0).then(|| idx - 1),
            (c + 1 < w).then(|| idx + 1),
        ]
        .into_iter()
        .flatten()
    }

    /// Number of black cells orthogonally adjacent to `idx`.
    pub fn black_neighbors(&self, idx: usize) -> usize {
        self.neighbors(idx).filter(|&n| self.black[n]).count()
    }

    /// Number of pairs of orthogonally adjacent black cells.
    pub fn adjacent_black_pairs(&self) -> usize {
        let mut pairs = 0;
        for r in 0..self.height {
            for c in 0..self.width {
                if self.is_black(r, c) {
                    pairs += usize::from(c + 1 < self.width && self.is_black(r, c + 1));
                    pairs += usize::from(r + 1 < self.height && self.is_black(r + 1, c));
                }
            }
        }
        pairs
    }

    /// Length of the horizontal white run through `(row, col)` (0 if black).
    pub fn across_run(&self, row: usize, col: usize) -> usize {
        if self.is_black(row, col) {
            return 0;
        }
        let left = (0..col)
            .rev()
            .take_while(|&c| !self.is_black(row, c))
            .count();
        let right = (col + 1..self.width)
            .take_while(|&c| !self.is_black(row, c))
            .count();
        left + 1 + right
    }

    /// Length of the vertical white run through `(row, col)` (0 if black).
    pub fn down_run(&self, row: usize, col: usize) -> usize {
        if self.is_black(row, col) {
            return 0;
        }
        let up = (0..row)
            .rev()
            .take_while(|&r| !self.is_black(r, col))
            .count();
        let down = (row + 1..self.height)
            .take_while(|&r| !self.is_black(r, col))
            .count();
        up + 1 + down
    }

    /// True if the white cell at `idx` is part of a word of 2+ letters.
    pub fn is_covered(&self, idx: usize) -> bool {
        let (r, c) = self.pos(idx);
        !self.black[idx] && (self.across_run(r, c) >= 2 || self.down_run(r, c) >= 2)
    }

    /// First white cell (row-major) that belongs to no word, if any.
    pub fn first_uncovered(&self) -> Option<(usize, usize)> {
        (0..self.size())
            .find(|&i| !self.black[i] && !self.is_covered(i))
            .map(|i| self.pos(i))
    }

    /// True if all white cells form a single 4-connected region (false if there are none).
    pub fn is_white_connected(&self) -> bool {
        let Some(start) = self.black.iter().position(|&b| !b) else {
            return false;
        };
        let mut seen = vec![false; self.size()];
        let mut stack = vec![start];
        seen[start] = true;
        let mut reached = 1;
        while let Some(i) = stack.pop() {
            for n in self.neighbors(i) {
                if !self.black[n] && !seen[n] {
                    seen[n] = true;
                    reached += 1;
                    stack.push(n);
                }
            }
        }
        reached == self.size() - self.black_count()
    }

    /// Check every rule; returns the first violation found.
    pub fn validate(&self, max_adjacent_pairs: usize) -> Result<(), RuleViolation> {
        let pairs = self.adjacent_black_pairs();
        if pairs > max_adjacent_pairs {
            return Err(RuleViolation::AdjacentBlacks {
                found: pairs,
                allowed: max_adjacent_pairs,
            });
        }
        if let Some((row, col)) = self.first_uncovered() {
            return Err(RuleViolation::UncoveredCell { row, col });
        }
        if !self.is_white_connected() {
            return Err(RuleViolation::Disconnected);
        }
        Ok(())
    }
}

/// Renders the layout in the same format [`Grid::from_pattern`] reads.
impl fmt::Display for Grid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for r in 0..self.height {
            let line: String = (0..self.width)
                .map(|c| if self.is_black(r, c) { '#' } else { '.' })
                .collect();
            writeln!(f, "{line}")?;
        }
        Ok(())
    }
}

/// 9x13 example grid
pub const EXAMPLE_9X13: &str = "
.........
...#.....
......#..
.#.......
.....#...
........#
....#....
..#....#.
...#.....
.#....#..
.....#...
#........
....#....
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_grid_follows_the_rules() {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        assert_eq!((g.width(), g.height()), (9, 13));
        assert_eq!(g.black_count(), 14);
        assert!((g.black_ratio() - 14.0 / 117.0).abs() < 1e-12);
        assert_eq!(g.adjacent_black_pairs(), 0);
        assert_eq!(g.validate(0), Ok(()));
    }

    #[test]
    fn display_round_trips() {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        assert_eq!(Grid::from_pattern(&g.to_string()).unwrap(), g);
    }

    #[test]
    fn parse_errors() {
        assert!(Grid::from_pattern("").is_err());
        assert!(Grid::from_pattern("...\n..").is_err());
        assert!(Grid::from_pattern("..x").is_err());
    }

    #[test]
    fn runs() {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        assert_eq!(g.across_run(0, 4), 9); // row A
        assert_eq!(g.across_run(1, 0), 3); // B1-B3
        assert_eq!(g.across_run(1, 3), 0); // B4 is black
        assert_eq!(g.down_run(0, 3), 1); // A4, above B4
        assert_eq!(g.down_run(0, 0), 11); // A1-K1
    }

    #[test]
    fn adjacent_pairs_are_counted_and_tolerated() {
        let g = Grid::from_pattern(
            "
            ##...
            #....
            .....
            ...##
            ",
        )
        .unwrap();
        assert_eq!(g.adjacent_black_pairs(), 3);
        assert_eq!(
            g.validate(2),
            Err(RuleViolation::AdjacentBlacks {
                found: 3,
                allowed: 2,
            })
        );
        assert_eq!(g.validate(3), Ok(()));
    }

    #[test]
    fn uncovered_cell_is_rejected() {
        // (0,0) is boxed in: across run and down run both have length 1.
        let g = Grid::from_pattern(
            "
            .#...
            #.#..
            .....
            ",
        )
        .unwrap();
        assert_eq!(
            g.validate(5),
            Err(RuleViolation::UncoveredCell { row: 0, col: 0 })
        );
    }

    #[test]
    fn disconnected_grid_is_rejected() {
        let g = Grid::from_pattern(
            "
            ..#..
            ..#..
            ..#..
            ",
        )
        .unwrap();
        assert_eq!(g.validate(5), Err(RuleViolation::Disconnected));
        assert!(!Grid::from_pattern("##\n##").unwrap().is_white_connected());
    }
}
