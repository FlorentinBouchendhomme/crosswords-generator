use clap::{Args, Parser, Subcommand};
use crossword::dict::Dictionary;
use crossword::generate::{generate, GenerateParams, Generated, Layout};
use crossword::grid::{Grid, EXAMPLE_9X13};
use crossword::rng::Rng;
use crossword::skeleton::{generate_skeleton, SkeletonParams};
use crossword::slots::{Direction, SlotMap};
use crossword::solver::verify;
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fast French crossword generator.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,

    /// Dictionary file: {"words": [...]} or a plain JSON array of words.
    #[arg(
        long,
        global = true,
        default_value = "all_french_words_normalized.json"
    )]
    dict: PathBuf,
}

#[derive(Subcommand)]
enum Command {
    /// Generate and fill a crossword.
    Gen {
        #[command(flatten)]
        layout: LayoutArgs,
        #[command(flatten)]
        run: RunArgs,
        /// Random seed (default: from the clock). Reproducible with --threads 1.
        #[arg(long)]
        seed: Option<u64>,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Generate many crosswords and report success rate and timings.
    Bench {
        #[command(flatten)]
        layout: LayoutArgs,
        #[command(flatten)]
        run: RunArgs,
        /// Number of crosswords to generate (seeds 0, 1, 2, ...).
        #[arg(long, default_value_t = 100)]
        count: u64,
    },
    /// Print a random black-square layout, without words.
    Skeleton {
        #[command(flatten)]
        layout: LayoutArgs,
        #[arg(long)]
        seed: Option<u64>,
    },
    /// List dictionary words matching patterns such as C_A_ (`_` or `.` = any letter).
    Words { patterns: Vec<String> },
}

#[derive(Args)]
struct LayoutArgs {
    /// Grid width (columns).
    #[arg(long, default_value_t = 9)]
    width: usize,
    /// Grid height (rows).
    #[arg(long, default_value_t = 13)]
    height: usize,
    /// Fraction of black squares.
    #[arg(long, default_value_t = 0.12)]
    black: f64,
    /// Allowed pairs of side-by-side black squares.
    #[arg(long, default_value_t = 0)]
    adjacent: usize,
    /// Maximum number of 2-letter words (default: one per 20 cells).
    #[arg(long)]
    max_two_letter: Option<usize>,
    /// Longest word allowed (default: 11 on grids larger than 13, no limit otherwise).
    #[arg(long)]
    max_len: Option<usize>,
    /// Use the built-in 9x13 example layout instead of a random one.
    #[arg(long, conflicts_with_all = ["width", "height", "black", "adjacent", "max_two_letter", "max_len"])]
    example: bool,
}

impl LayoutArgs {
    fn skeleton_params(&self) -> SkeletonParams {
        let mut p = SkeletonParams::new(self.width, self.height);
        p.black_ratio = self.black;
        p.max_adjacent_pairs = self.adjacent;
        if let Some(max) = self.max_two_letter {
            p.max_two_letter_slots = max;
        }
        if let Some(max) = self.max_len {
            p.max_word_len = Some(max);
        }
        p
    }

    fn layout(&self) -> Layout {
        if self.example {
            Layout::Fixed(Grid::from_pattern(EXAMPLE_9X13).unwrap())
        } else {
            Layout::Random(self.skeleton_params())
        }
    }

    fn describe(&self) -> String {
        if self.example {
            "example 9x13".into()
        } else {
            let max_len = self.skeleton_params().max_word_len;
            format!(
                "{}x{} black={:.0}% max-len={}",
                self.width,
                self.height,
                self.black * 100.0,
                max_len.map_or("none".into(), |m| m.to_string())
            )
        }
    }
}

#[derive(Args)]
struct RunArgs {
    /// Worker threads (default: one per CPU core).
    #[arg(long)]
    threads: Option<usize>,
    /// Give up after this many seconds.
    #[arg(long, default_value_t = 10.0)]
    timeout: f64,
    /// Words tried by the shortest restart attempts.
    #[arg(long, default_value_t = 200)]
    restart_unit: u64,
}

impl RunArgs {
    fn params(&self, layout: Layout) -> GenerateParams {
        let mut p = GenerateParams::new(layout);
        if let Some(t) = self.threads {
            p.threads = t.max(1);
        }
        p.timeout = Duration::from_secs_f64(self.timeout);
        p.restart_unit = self.restart_unit;
        p
    }
}

fn main() {
    let cli = Cli::parse();
    match &cli.command {
        Command::Gen {
            layout,
            run,
            seed,
            json,
        } => {
            let dict = load_dict(&cli.dict);
            let seed = seed.unwrap_or_else(time_seed);
            let params = run.params(layout.layout());
            let g = generate(&dict, &params, seed).unwrap_or_else(|e| fail(&e.to_string()));
            verify(&dict, &g.grid, &g.fill).unwrap_or_else(|e| fail(&format!("invalid fill: {e}")));
            if *json {
                println!("{}", to_json(&g, seed));
            } else {
                print_crossword(&g);
                println!(
                    "\nseed {seed}, {:.1?}, {} attempts, {} words tried, {} threads",
                    g.elapsed, g.attempts, g.nodes, params.threads
                );
            }
        }
        Command::Bench { layout, run, count } => {
            let dict = load_dict(&cli.dict);
            bench(&dict, layout, &run.params(layout.layout()), *count);
        }
        Command::Skeleton { layout, seed } => {
            let seed = seed.unwrap_or_else(time_seed);
            let grid = generate_skeleton(&layout.skeleton_params(), &mut Rng::new(seed))
                .unwrap_or_else(|e| fail(&e.to_string()));
            let slots = SlotMap::new(&grid);
            print!("{grid}");
            println!(
                "seed {seed}: {} black ({:.1}%), {} words, {} of 2 letters, longest {}",
                grid.black_count(),
                grid.black_ratio() * 100.0,
                slots.len(),
                slots.count_len(2),
                slots.max_len()
            );
        }
        Command::Words { patterns } => {
            let dict = load_dict(&cli.dict);
            for pattern in patterns {
                let hits = dict.matches(pattern);
                let preview: Vec<&str> = hits.iter().take(20).map(String::as_str).collect();
                println!("{pattern}: {} matches {:?}", hits.len(), preview);
            }
        }
    }
}

fn bench(dict: &Dictionary, layout: &LayoutArgs, params: &GenerateParams, count: u64) {
    let mut times = Vec::new();
    let (mut attempts, mut failures) = (0, 0);
    let start = Instant::now();
    for seed in 0..count {
        match generate(dict, params, seed) {
            Ok(g) => {
                verify(dict, &g.grid, &g.fill)
                    .unwrap_or_else(|e| fail(&format!("seed {seed}: invalid fill: {e}")));
                times.push(g.elapsed);
                attempts += g.attempts;
            }
            Err(e) => {
                failures += 1;
                eprintln!("seed {seed}: {e}");
            }
        }
    }
    times.sort();
    let solved = times.len();
    let pct = |q: f64| times[((solved as f64 * q).ceil() as usize).clamp(1, solved) - 1];
    print!(
        "{}, {} threads: solved {solved}/{count}",
        layout.describe(),
        params.threads
    );
    if solved > 0 {
        let mean = times.iter().sum::<Duration>() / solved as u32;
        print!(
            ", mean {mean:.1?}, p50 {:.1?}, p95 {:.1?}, max {:.1?}, {:.1} attempts avg",
            pct(0.5),
            pct(0.95),
            times[solved - 1],
            attempts as f64 / solved as f64
        );
    }
    println!(" ({failures} timeouts, total {:.1?})", start.elapsed());
}

/// Row label in the French style: A, B, C... (numbers past 26 rows).
fn row_label(row: usize) -> String {
    if row < 26 {
        char::from(b'A' + row as u8).to_string()
    } else {
        (row + 1).to_string()
    }
}

/// Words of one row (across) or one column (down), separated by " / ".
fn words_in_line(g: &Generated, slots: &SlotMap, dir: Direction, line: usize) -> String {
    slots
        .slots
        .iter()
        .zip(&g.fill.words)
        .filter(|(s, _)| {
            s.dir == dir
                && line
                    == match dir {
                        Direction::Across => s.row,
                        Direction::Down => s.col,
                    }
        })
        .map(|(_, word)| word.as_str())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn print_crossword(g: &Generated) {
    let (w, h) = (g.grid.width(), g.grid.height());
    let header: String = (1..=w).map(|c| format!("{c:>2}")).collect();
    println!("   {header}");
    for r in 0..h {
        let cells: String = (0..w)
            .map(|c| format!(" {}", g.fill.letter(r, c).unwrap_or('#')))
            .collect();
        println!("{:>2} {cells}", row_label(r));
    }

    let slots = SlotMap::new(&g.grid);
    println!("\nHorizontalement");
    for r in 0..h {
        println!(
            "{:>3}  {}",
            row_label(r),
            words_in_line(g, &slots, Direction::Across, r)
        );
    }
    println!("\nVerticalement");
    for c in 0..w {
        println!(
            "{:>3}  {}",
            c + 1,
            words_in_line(g, &slots, Direction::Down, c)
        );
    }
}

fn to_json(g: &Generated, seed: u64) -> serde_json::Value {
    let rows: Vec<String> = (0..g.grid.height())
        .map(|r| {
            (0..g.grid.width())
                .map(|c| g.fill.letter(r, c).unwrap_or('#'))
                .collect()
        })
        .collect();
    let slots = SlotMap::new(&g.grid);
    let words: Vec<_> = slots
        .slots
        .iter()
        .zip(&g.fill.words)
        .map(|(s, word)| {
            json!({
                "direction": match s.dir {
                    Direction::Across => "across",
                    Direction::Down => "down",
                },
                "row": s.row,
                "col": s.col,
                "word": word,
            })
        })
        .collect();
    json!({
        "width": g.grid.width(),
        "height": g.grid.height(),
        "seed": seed,
        "rows": rows,
        "words": words,
        "stats": {
            "elapsed_ms": g.elapsed.as_secs_f64() * 1000.0,
            "attempts": g.attempts,
            "words_tried": g.nodes,
        },
    })
}

fn load_dict(path: &PathBuf) -> Dictionary {
    let start = Instant::now();
    let dict =
        Dictionary::load_json(path).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
    eprintln!(
        "loaded {} words in {:.0?}",
        dict.total_words(),
        start.elapsed()
    );
    dict
}

fn time_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}
