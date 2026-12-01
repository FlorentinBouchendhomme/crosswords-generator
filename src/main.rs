use crossword::dict::Dictionary;
use crossword::rng::Rng;
use crossword::skeleton::{generate_skeleton, SkeletonParams};
use crossword::slots::SlotMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_DICT: &str = "all_french_words_normalized.json";

/// Temporary CLI, replaced by proper `gen` / `bench` subcommands in step 4:
/// - `crossword skeleton [W] [H] [RATIO] [SEED]`: print a random black-square layout.
/// - `crossword PATTERN...`: query dictionary patterns, e.g. `crossword C_A_ ___TE`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("skeleton") {
        skeleton(&args[1..]);
    } else {
        patterns(&args);
    }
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
    let start = Instant::now();
    let dict = Dictionary::load_json(DEFAULT_DICT).unwrap_or_else(|e| fail(&e.to_string()));
    eprintln!(
        "loaded {} words (max length {}) in {:.0?}",
        dict.total_words(),
        dict.max_len(),
        start.elapsed()
    );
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
