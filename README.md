# crosswords-generator

A fast generator for French crosswords, written in Rust.

It places black squares under configurable rules, then fills the grid with words from a
323k-word French dictionary. The target is a 9×13 grid with about 12% black squares and no
two black squares side by side, in **under a second**.

## Why it should be fast

Filling a crossword is a constraint problem with a lot of backtracking. Almost all of the time
goes into one question: _which words still fit this slot?_ This project answers it with bitsets.

- **Bitset word index.** Words are grouped by length. For each `(position, letter)` pair there
  is a bitset of the matching words. The pattern `C_A_` is the AND of two bitsets, and the
  number of candidates is a popcount.
- **Arc consistency.** Each cell keeps a 26-bit mask of the letters it can still take.
  Every placed word narrows the crossing slots, and those narrow their own crossings, until
  nothing changes. Dead ends are detected before the search walks into them.
- **Restarts across threads.** Many short randomized searches run in parallel. The
  first one to succeed wins and the others stop.

## Usage

```sh
cargo run --release -- CHA_ ___TE            # query dictionary patterns
cargo run --release -- skeleton 9 13 0.12 42 # black-square layout: width height ratio seed
cargo run --release -- fill 9 13 0.12 42     # layout + words (retries a new layout as needed)
cargo run --release -- fill example          # fill the 9×13 example layout
cargo test                                   # the real-dictionary test needs the JSON file
```

Example (`fill example 1`, 5 ms):

```
E T A G E A S S E
M I R # P E S O N
B R A M E R # P T
L # B A L A F R E
A V I S A # L A S
V E S S I G O N #
E T A I # E T O C
R I # F I A T # H
O S E # L I A G E
N # S K I S # L V
S E C H E # D U E
# C H A N G E A T
G U E T # O P U S
```

### Black-square rules

A layout is valid when:

- no two black squares are side by side (diagonal is fine). The number of allowed
  side-by-side pairs can be raised, e.g. to 2 or 3;
- every white cell is part of at least one word of 2+ letters;
- all white cells are connected;
- 2-letter words are capped (default: one per 20 cells), because French has only ~200 of them;
- black squares are spread out: by default at most `ceil(blacks / rows)` per row and
  `ceil(blacks / columns)` per column (2 and 2 on a 9×13 grid).

The dictionary is read from `all_french_words_normalized.json`. It can be `{"words": [...]}` or
a plain JSON array. Entries are uppercased, accents are removed, hyphens, spaces and
apostrophes are joined (`porte-monnaie` → `PORTEMONNAIE`), and anything else that is not A–Z is
dropped.

## Status

- [x] **Step 1: dictionary and bitset index** (`src/dict.rs`, `src/bitset.rs`): 323,678 unique
      words load in about 125 ms in release mode; a pattern query takes microseconds.
- [x] **Step 2: grid skeleton and slot extraction** (`src/grid.rs`, `src/skeleton.rs`,
      `src/slots.rs`, `src/rng.rs`): a 9×13 layout takes about 45 µs; seeded, so any layout
      can be reproduced.
- [x] **Step 3: solver** (`src/solver.rs`): bitset domains, arc consistency on cell letter
      masks, fewest-candidates-first search, no duplicate words. Single thread, restarting
      with a new layout every 2,000 words tried:

      | Size  | Black | Time (3 seeds)  |
      | ----- | ----- | --------------- |
      | 7×7   | 12%   | ~1 ms           |
      | 9×9   | 12%   | 2–21 ms         |
      | 9×13  | 12%   | 6–250 ms        |
      | 11×11 | 12%   | 13–613 ms       |
      | 13×13 | 12%   | 1.0–6.5 s       |
      | 15×15 | 15%   | 21–523 ms       |
      | 15×15 | 12%   | 2.8–24 s        |
- [ ] Step 4: parallel restarts and `gen` / `bench` CLI
- [ ] Step 5: benchmarks for 7×7 to 15×15
- [ ] Step 6: WASM web page and clues

## License

MIT
