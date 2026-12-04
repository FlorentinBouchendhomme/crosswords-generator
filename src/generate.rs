//! Full generation: layout + fill, with randomized restarts on several threads.
//!
//! A single search can get stuck for a long time on an unlucky layout or word order, while a
//! fresh attempt often succeeds at once. So each thread runs many short attempts, each with a
//! new random layout and word order, and a budget of words to try that follows the Luby
//! sequence (1, 1, 2, 1, 1, 2, 4, 1, ... times `restart_unit`): mostly short attempts, with
//! longer ones from time to time in case a grid needs them. The first thread to succeed
//! raises a shared stop flag, and the others notice it within 64 nodes.

use crate::dict::Dictionary;
use crate::grid::Grid;
use crate::rng::Rng;
use crate::skeleton::{generate_skeleton, SkeletonError, SkeletonParams};
use crate::solver::{solve, Fill, Limits, Outcome};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Where the black squares come from.
#[derive(Clone, Debug)]
pub enum Layout {
    /// A new random layout for every attempt.
    Random(SkeletonParams),
    /// Always the same layout; only the words change.
    Fixed(Grid),
}

#[derive(Clone, Debug)]
pub struct GenerateParams {
    pub layout: Layout,
    /// Worker threads (at least 1).
    pub threads: usize,
    /// Give up after this long. Checked inside the search, so it is a hard limit.
    pub timeout: Duration,
    /// Words tried by the shortest attempts; attempt `i` gets `restart_unit * luby(i)`.
    pub restart_unit: u64,
}

impl GenerateParams {
    /// Defaults: one thread per CPU core, 10 s timeout, restart unit 200.
    pub fn new(layout: Layout) -> Self {
        GenerateParams {
            layout,
            threads: thread::available_parallelism().map_or(1, |n| n.get()),
            timeout: Duration::from_secs(10),
            restart_unit: 200,
        }
    }
}

/// A finished crossword.
#[derive(Clone, Debug)]
pub struct Generated {
    pub grid: Grid,
    pub fill: Fill,
    /// Attempts and words tried, summed over all threads.
    pub attempts: u64,
    pub nodes: u64,
    pub elapsed: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerateError {
    /// No fill found before the timeout.
    Timeout { attempts: u64, nodes: u64 },
    /// The fixed layout cannot be filled with this dictionary at all.
    Unsatisfiable,
    /// The layout parameters cannot be met.
    Layout(SkeletonError),
}

impl fmt::Display for GenerateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GenerateError::Timeout { attempts, nodes } => write!(
                f,
                "no fill found before the timeout ({attempts} attempts, {nodes} words tried)"
            ),
            GenerateError::Unsatisfiable => {
                write!(f, "this layout cannot be filled with this dictionary")
            }
            GenerateError::Layout(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GenerateError {}

/// Generate and fill a crossword. With `threads == 1` the result depends only on `seed`;
/// with more threads, whichever thread finishes first wins.
pub fn generate(
    dict: &Dictionary,
    params: &GenerateParams,
    seed: u64,
) -> Result<Generated, GenerateError> {
    let start = Instant::now();
    let shared = Shared {
        stop: AtomicBool::new(false),
        deadline: start + params.timeout,
        attempts: AtomicU64::new(0),
        nodes: AtomicU64::new(0),
    };
    let mut seeds = Rng::new(seed);
    let (tx, rx) = mpsc::channel();

    let outcome = thread::scope(|scope| {
        for _ in 0..params.threads.max(1) {
            let tx = tx.clone();
            let rng = Rng::new(seeds.next_u64());
            let shared = &shared;
            scope.spawn(move || {
                // The receiver may be gone if another thread already won.
                let _ = tx.send(worker(dict, params, rng, shared));
            });
        }
        drop(tx);
        // Results arrive in completion order, so a fast winner is not kept waiting on
        // slower threads. The loop ends early on a decisive result, or when every
        // thread has given up.
        let mut decisive = None;
        for result in &rx {
            if !matches!(result, WorkerResult::GaveUp) {
                decisive = Some(result);
                break;
            }
        }
        shared.stop.store(true, Ordering::Relaxed);
        decisive
    });

    let attempts = shared.attempts.load(Ordering::Relaxed);
    let nodes = shared.nodes.load(Ordering::Relaxed);
    match outcome {
        Some(WorkerResult::Solved(grid, fill)) => Ok(Generated {
            grid,
            fill,
            attempts,
            nodes,
            elapsed: start.elapsed(),
        }),
        Some(WorkerResult::Unsatisfiable) => Err(GenerateError::Unsatisfiable),
        Some(WorkerResult::LayoutError(e)) => Err(GenerateError::Layout(e)),
        Some(WorkerResult::GaveUp) | None => Err(GenerateError::Timeout { attempts, nodes }),
    }
}

/// `i`-th term (from 1) of the Luby sequence: 1, 1, 2, 1, 1, 2, 4, 1, 1, 2, 1, 1, 2, 4, 8, ...
pub fn luby(i: u64) -> u64 {
    assert!(i >= 1);
    let mut i = i;
    loop {
        // Smallest k with 2^k - 1 >= i: the bit length of i.
        let k = 64 - u64::from(i.leading_zeros());
        if i == (1u64 << k) - 1 {
            return 1 << (k - 1);
        }
        i -= (1u64 << (k - 1)) - 1;
    }
}

struct Shared {
    stop: AtomicBool,
    deadline: Instant,
    attempts: AtomicU64,
    nodes: AtomicU64,
}

enum WorkerResult {
    Solved(Grid, Fill),
    Unsatisfiable,
    LayoutError(SkeletonError),
    GaveUp,
}

fn worker(
    dict: &Dictionary,
    params: &GenerateParams,
    mut rng: Rng,
    shared: &Shared,
) -> WorkerResult {
    let mut i = 0;
    while !shared.stop.load(Ordering::Relaxed) && Instant::now() < shared.deadline {
        i += 1;
        let grid = match &params.layout {
            Layout::Fixed(grid) => grid.clone(),
            Layout::Random(p) => match generate_skeleton(p, &mut rng) {
                Ok(grid) => grid,
                Err(e) => return WorkerResult::LayoutError(e),
            },
        };
        let limits = Limits {
            max_nodes: Some(params.restart_unit.max(1).saturating_mul(luby(i))),
            deadline: Some(shared.deadline),
            stop: Some(&shared.stop),
        };
        let result = solve(dict, &grid, limits, Rng::new(rng.next_u64()));
        shared.attempts.fetch_add(1, Ordering::Relaxed);
        shared.nodes.fetch_add(result.nodes, Ordering::Relaxed);
        match result.outcome {
            Outcome::Solved(fill) => return WorkerResult::Solved(grid, fill),
            // A complete search proved this fixed layout impossible; retrying cannot help.
            Outcome::Unsatisfiable if matches!(params.layout, Layout::Fixed(_)) => {
                return WorkerResult::Unsatisfiable
            }
            Outcome::Unsatisfiable | Outcome::NodeLimit => {}
            Outcome::Timeout | Outcome::Stopped => break,
        }
    }
    WorkerResult::GaveUp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::verify;

    #[test]
    fn luby_sequence() {
        let first: Vec<u64> = (1..=15).map(luby).collect();
        assert_eq!(first, vec![1, 1, 2, 1, 1, 2, 4, 1, 1, 2, 1, 1, 2, 4, 8]);
        assert_eq!(luby(31), 16);
    }

    /// Every 3-letter word over a 3-letter alphabet: any 3x3 layout can be filled.
    fn small_dict() -> Dictionary {
        let letters = ["A", "B", "C"];
        let mut words = Vec::new();
        for a in letters {
            for b in letters {
                for c in letters {
                    words.push(format!("{a}{b}{c}"));
                }
            }
        }
        Dictionary::from_words(words)
    }

    #[test]
    fn fills_a_fixed_layout_on_several_threads() {
        let dict = small_dict();
        let grid = Grid::from_pattern("...\n...\n...").unwrap();
        let mut params = GenerateParams::new(Layout::Fixed(grid.clone()));
        params.threads = 4;
        let g = generate(&dict, &params, 1).unwrap();
        assert_eq!(g.grid, grid);
        assert_eq!(verify(&dict, &g.grid, &g.fill), Ok(()));
        assert!(g.attempts >= 1);
    }

    #[test]
    fn single_thread_is_reproducible() {
        let dict = small_dict();
        let mut p = SkeletonParams::new(3, 3);
        p.black_ratio = 0.0;
        let mut params = GenerateParams::new(Layout::Random(p));
        params.threads = 1;
        let a = generate(&dict, &params, 7).unwrap();
        let b = generate(&dict, &params, 7).unwrap();
        assert_eq!(a.fill, b.fill);
    }

    #[test]
    fn impossible_fixed_layout_is_reported() {
        let dict = Dictionary::from_words(["ABC"]);
        let grid = Grid::from_pattern("...\n...\n...").unwrap();
        let mut params = GenerateParams::new(Layout::Fixed(grid));
        params.threads = 2;
        assert_eq!(
            generate(&dict, &params, 0).unwrap_err(),
            GenerateError::Unsatisfiable
        );
    }

    #[test]
    fn impossible_layout_parameters_are_reported() {
        let dict = small_dict();
        let mut p = SkeletonParams::new(3, 3);
        p.black_ratio = 0.9;
        p.attempts = 3;
        let params = GenerateParams::new(Layout::Random(p));
        assert!(matches!(
            generate(&dict, &params, 0),
            Err(GenerateError::Layout(_))
        ));
    }

    #[test]
    fn timeout_is_a_hard_limit() {
        // No 4-letter words: every random 4x4 layout with 4-letter slots fails instantly,
        // so the workers keep retrying until the deadline.
        let dict = Dictionary::from_words(["AB", "ABC"]);
        let mut p = SkeletonParams::new(4, 4);
        p.black_ratio = 0.0;
        let mut params = GenerateParams::new(Layout::Random(p));
        params.threads = 2;
        params.timeout = Duration::from_millis(100);
        let start = Instant::now();
        let err = generate(&dict, &params, 0).unwrap_err();
        assert!(matches!(err, GenerateError::Timeout { attempts, .. } if attempts > 0));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
