//! Word slots of a grid: maximal across/down runs of 2+ white cells, and their crossings.
//!
//! The solver works purely on this structure: each slot gets a domain of candidate words, and
//! each crossing says "letter `pos` of slot A must equal letter `other_pos` of slot B".

use crate::grid::Grid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Across,
    Down,
}

/// One word position in the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub dir: Direction,
    /// Row and column of the first letter.
    pub row: usize,
    pub col: usize,
    /// Flat cell indices of the letters, in reading order.
    pub cells: Vec<usize>,
}

impl Slot {
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

/// Letter `pos` of this slot is shared with letter `other_pos` of slot `other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    pub pos: usize,
    pub other: usize,
    pub other_pos: usize,
}

/// All slots of a grid plus the lookup tables the solver needs.
#[derive(Clone, Debug)]
pub struct SlotMap {
    /// Across slots first (row-major), then down slots (column-major).
    pub slots: Vec<Slot>,
    /// `crossings[slot]`: every crossing of that slot, ordered by `pos`.
    pub crossings: Vec<Vec<Crossing>>,
    /// `cell_slots[cell]` = `[across, down]`, each `(slot, pos)` if the cell is in such a slot.
    pub cell_slots: Vec<[Option<(usize, usize)>; 2]>,
}

impl SlotMap {
    pub fn new(grid: &Grid) -> Self {
        let mut slots = Vec::new();
        for r in 0..grid.height() {
            collect_runs(
                grid,
                Direction::Across,
                (0..grid.width()).map(|c| (r, c)),
                &mut slots,
            );
        }
        for c in 0..grid.width() {
            collect_runs(
                grid,
                Direction::Down,
                (0..grid.height()).map(|r| (r, c)),
                &mut slots,
            );
        }

        let mut cell_slots = vec![[None, None]; grid.size()];
        for (s, slot) in slots.iter().enumerate() {
            let d = match slot.dir {
                Direction::Across => 0,
                Direction::Down => 1,
            };
            for (pos, &cell) in slot.cells.iter().enumerate() {
                cell_slots[cell][d] = Some((s, pos));
            }
        }

        let crossings = slots
            .iter()
            .enumerate()
            .map(|(s, slot)| {
                let other_dir = match slot.dir {
                    Direction::Across => 1,
                    Direction::Down => 0,
                };
                slot.cells
                    .iter()
                    .enumerate()
                    .filter_map(|(pos, &cell)| {
                        cell_slots[cell][other_dir].map(|(other, other_pos)| {
                            debug_assert_ne!(other, s);
                            Crossing {
                                pos,
                                other,
                                other_pos,
                            }
                        })
                    })
                    .collect()
            })
            .collect();

        SlotMap {
            slots,
            crossings,
            cell_slots,
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Number of slots with exactly `len` letters.
    pub fn count_len(&self, len: usize) -> usize {
        self.slots.iter().filter(|s| s.len() == len).count()
    }

    /// Longest slot length (0 if there are no slots).
    pub fn max_len(&self) -> usize {
        self.slots.iter().map(Slot::len).max().unwrap_or(0)
    }
}

/// Split one row or column into maximal white runs and push the ones of length >= 2.
fn collect_runs(
    grid: &Grid,
    dir: Direction,
    line: impl Iterator<Item = (usize, usize)>,
    out: &mut Vec<Slot>,
) {
    let mut run: Vec<(usize, usize)> = Vec::new();
    let mut flush = |run: &mut Vec<(usize, usize)>| {
        if run.len() >= 2 {
            let (row, col) = run[0];
            let cells = run.iter().map(|&(r, c)| grid.idx(r, c)).collect();
            out.push(Slot {
                dir,
                row,
                col,
                cells,
            });
        }
        run.clear();
    };
    for (r, c) in line {
        if grid.is_black(r, c) {
            flush(&mut run);
        } else {
            run.push((r, c));
        }
    }
    flush(&mut run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::EXAMPLE_9X13;

    fn example() -> (Grid, SlotMap) {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        let m = SlotMap::new(&g);
        (g, m)
    }

    #[test]
    fn example_slot_counts() {
        let (_, m) = example();
        let across = m
            .slots
            .iter()
            .filter(|s| s.dir == Direction::Across)
            .count();
        let down = m.slots.iter().filter(|s| s.dir == Direction::Down).count();
        assert_eq!((across, down), (22, 20));
        assert_eq!(m.count_len(2), 5);
        assert_eq!(m.max_len(), 11); // column 1, rows A..K
    }

    #[test]
    fn slot_positions() {
        let (g, m) = example();
        // First across slot: the whole of row A.
        let a = &m.slots[0];
        assert_eq!((a.dir, a.row, a.col, a.len()), (Direction::Across, 0, 0, 9));
        // Row B is split by B4 into B1-B3 and B5-B9.
        assert_eq!((m.slots[1].col, m.slots[1].len()), (0, 3));
        assert_eq!((m.slots[2].col, m.slots[2].len()), (4, 5));
        // First down slot: column 1, rows A..K.
        let d = m.slots.iter().find(|s| s.dir == Direction::Down).unwrap();
        assert_eq!((d.row, d.col, d.len()), (0, 0, 11));
        assert_eq!(d.cells[3], g.idx(3, 0));
    }

    #[test]
    fn every_white_cell_is_in_a_slot() {
        let (g, m) = example();
        assert_eq!(m.cell_slots.len(), g.size());
        for (i, &[a, d]) in m.cell_slots.iter().enumerate() {
            assert_eq!(g.is_black_idx(i), a.is_none() && d.is_none(), "cell {i}");
        }
    }

    #[test]
    fn crossings_are_symmetric_and_share_a_cell() {
        let (_, m) = example();
        let mut total = 0;
        for (s, list) in m.crossings.iter().enumerate() {
            for x in list {
                total += 1;
                assert_eq!(m.slots[s].cells[x.pos], m.slots[x.other].cells[x.other_pos]);
                assert!(m.crossings[x.other]
                    .iter()
                    .any(|y| y.other == s && y.pos == x.other_pos && y.other_pos == x.pos));
            }
        }
        // Each crossing is listed from both sides.
        assert_eq!(total % 2, 0);
    }

    #[test]
    fn single_white_cells_are_not_slots() {
        // Row 1 is ".#." : the outer cells are only in down slots.
        let g = Grid::from_pattern("...\n.#.\n...").unwrap();
        let m = SlotMap::new(&g);
        assert_eq!(m.len(), 4);
        assert!(m.slots.iter().all(|s| s.len() == 3));
        assert!(m.cell_slots[g.idx(1, 0)][0].is_none());
        assert!(m.cell_slots[g.idx(1, 0)][1].is_some());
    }
}
