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
cargo test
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
- [ ] Step 3: solver (bitset domains, arc consistency, MRV, no duplicate words)
- [ ] Step 4: parallel restarts and `gen` / `bench` CLI
- [ ] Step 5: benchmarks for 7×7 to 15×15
- [ ] Step 6: WASM web page and clues

## License

MIT
