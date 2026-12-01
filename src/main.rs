use crossword::dict::Dictionary;
use crossword::grid::{Grid, EXAMPLE_9X13};
use crossword::rng::Rng;
use crossword::skeleton::{generate_skeleton, SkeletonParams};
use crossword::slots::SlotMap;
use crossword::solver::{solve, verify, Limits, Outcome};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_DICT: &str = "all_french_words_normalized.json";

/// Temporary CLI, replaced by proper `gen` / `bench` subcommands in step 4:
/// - `crossword skeleton [W] [H] [RATIO] [SEED]`: print a random black-square layout.
/// - `crossword fill [W] [H] [RATIO] [SEED] [NODES]`: generate a layout and fill it, retrying
///   with a fresh layout every `NODES` words tried.
/// - `crossword fill example [SEED] [NODES]`: fill the 9x13 example layout.
/// - `crossword PATTERN...`: query dictionary patterns, e.g. `crossword C_A_ ___TE`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("skeleton") => skeleton(&args[1..]),
        Some("fill") => fill(&args[1..]),
        _ => patterns(&args),
    }
}

fn parse_arg<T: std::str::FromStr>(args: &[String], i: usize, default: T) -> T {
    args.get(i).map_or(default, |s| {
        s.parse()
            .unwrap_or_else(|_| fail(&format!("invalid argument: {s}")))
    })
}

fn fill(args: &[String]) {
    let example = args.first().map(String::as_str) == Some("example");
    let (params, seed, budget) = if example {
        let seed = args
            .get(1)
            .map_or_else(time_seed, |_| parse_arg(args, 1, 0));
        (None, seed, parse_arg(args, 2, 2000u64))
    } else {
        let mut p = SkeletonParams::new(parse_arg(args, 0, 9), parse_arg(args, 1, 13));
        p.black_ratio = parse_arg(args, 2, p.black_ratio);
        let seed = args
            .get(3)
            .map_or_else(time_seed, |_| parse_arg(args, 3, 0));
        (Some(p), seed, parse_arg(args, 4, 2000u64))
    };
    let dict = load_dict();

    let mut rng = Rng::new(seed);
    let start = Instant::now();
    let limits = Limits {
        max_nodes: Some(budget),
        deadline: Some(start + Duration::from_secs(60)),
        stop: None,
    };
    let (mut attempts, mut nodes) = (0, 0);
    loop {
        let grid = match &params {
            None => Grid::from_pattern(EXAMPLE_9X13).unwrap(),
            Some(p) => generate_skeleton(p, &mut rng).unwrap_or_else(|e| fail(&e.to_string())),
        };
        let result = solve(&dict, &grid, limits, Rng::new(rng.next_u64()));
        attempts += 1;
        nodes += result.nodes;
        match result.outcome {
            Outcome::Solved(f) => {
                verify(&dict, &grid, &f).unwrap_or_else(|e| fail(&format!("invalid fill: {e}")));
                print!("{f}");
                println!(
                    "{}x{} seed={seed} solved in {:.1?}: {attempts} attempt(s), {nodes} words tried",
                    grid.width(),
                    grid.height(),
                    start.elapsed()
                );
                println!("{}", f.words.join(" "));
                return;
            }
            Outcome::Timeout => fail(&format!(
                "no fill after {attempts} attempts ({nodes} words tried) in {:.1?}",
                start.elapsed()
            )),
            Outcome::Unsatisfiable | Outcome::NodeLimit | Outcome::Stopped => {}
        }
    }
}

fn load_dict() -> Dictionary {
    let start = Instant::now();
    let dict = Dictionary::load_json(DEFAULT_DICT).unwrap_or_else(|e| fail(&e.to_string()));
    eprintln!(
        "loaded {} words (max length {}) in {:.0?}",
        dict.total_words(),
        dict.max_len(),
        start.elapsed()
    );
    dict
}

fn skeleton(args: &[String]) {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let parse = |i: usize, default: f64| -> f64 {
        arg(i).map_or(default, |s| {
            s.parse()
                .unwrap_or_else(|_| fail(&format!("invalid number: {s}")))
        })
    };
    let mut params = SkeletonParams::new(parse(0, 9.0) as usize, parse(1, 13.0) as usize);
    params.black_ratio = parse(2, params.black_ratio);
    let seed = arg(3).map_or_else(time_seed, |s| {
        s.parse()
            .unwrap_or_else(|_| fail(&format!("invalid seed: {s}")))
    });

    let start = Instant::now();
    let grid =
        generate_skeleton(&params, &mut Rng::new(seed)).unwrap_or_else(|e| fail(&e.to_string()));
    let elapsed = start.elapsed();
    let slots = SlotMap::new(&grid);
    print!("{grid}");
    println!(
        "{}x{} seed={seed} blacks={} ({:.1}%) slots={} two-letter={} longest={} in {elapsed:.1?}",
        grid.width(),
        grid.height(),
        grid.black_count(),
        grid.black_ratio() * 100.0,
        slots.len(),
        slots.count_len(2),
        slots.max_len(),
    );
}

fn patterns(patterns: &[String]) {
    let dict = load_dict();
    for pattern in patterns {
        let t = Instant::now();
        let hits = dict.matches(pattern);
        let preview: Vec<&str> = hits.iter().take(10).map(String::as_str).collect();
        println!(
            "{pattern}: {} matches in {:.1?} {:?}",
            hits.len(),
            t.elapsed(),
            preview
        );
    }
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
