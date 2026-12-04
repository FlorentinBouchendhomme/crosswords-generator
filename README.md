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
  number of candidates is a popcount. During search, each slot's candidates are a sparse
  bitset that skips its empty blocks, so a slot with 40 words left costs as little as its
  size, not the 40,000 words of its length.
- **Arc consistency.** Each cell keeps a 26-bit mask of the letters it can still take.
  Every placed word narrows the crossing slots, and those narrow their own crossings, until
  nothing changes. Dead ends are detected before the search walks into them.
- **Good choices first.** The next slot is the one with the fewest candidates, weighted by
  how often it has caused dead ends so far. Its words are tried in order of how many options
  they leave to the crossing slots.
- **Restarts across threads.** Many short randomized searches run in parallel. The
  first one to succeed wins and the others stop.

## Usage

```sh
cargo run --release -- gen                          # random 9×13 crossword
cargo run --release -- gen --example                # fill the 9×13 example layout
cargo run --release -- gen --width 15 --height 15 --black 0.15 --seed 42 --threads 1
cargo run --release -- gen --width 15 --height 15 --max-len 15   # allow 15-letter words
cargo run --release -- gen --json                   # machine-readable output
cargo run --release -- bench --width 11 --height 11 --count 100
cargo run --release -- skeleton --width 9 --height 13   # black squares only
cargo run --release -- words CHA_ ___TE             # query dictionary patterns
cargo run --release -- --help                       # every option
cargo test                                          # the real-dictionary test needs the JSON file
```

`--seed` makes a run reproducible when combined with `--threads 1`. With several threads,
whichever thread finishes first wins.

Example (`gen --seed 1`, 25 ms):

```
    1 2 3 4 5 6 7 8 9
 A  E S P E R A M E S
 B  H A R C E L E R A
 C  # F O R C E R # C
 D  S A M U R A I S #
 E  U R E # I S S U E
 F  M I N E E # E # L
 G  A P E U R A # E O
 H  C H E R # I S T #
 I  # O # O C T U O R
 J  S T I P E # R U E
 K  C O V E R G I R L
 L  I # R E N A R D A
 M  A M E N E Z # I X

Horizontalement
  A  ESPERAMES
  B  HARCELERA
  ...
Verticalement
  1  EH / SUMAC / SCIA
  2  SAFARIPHOTO
  ...
```

Word quality is not handled yet: the dictionary includes abbreviations and rare words
(`IX`, `EO`, `IST`). Per-word difficulty and rarity come with the dictionary update in the
last step.

### Black-square rules

A layout is valid when:

- no two black squares are side by side (diagonal is fine). The number of allowed
  side-by-side pairs can be raised, e.g. to 2 or 3;
- every white cell is part of at least one word of 2+ letters;
- all white cells are connected;
- 2-letter words are capped (default: one per 20 cells), because French has only ~200 of them;
- black squares are spread out: by default at most `ceil(blacks / rows)` per row and
  `ceil(blacks / columns)` per column (2 and 2 on a 9×13 grid);
- words are at most 11 letters on grids larger than 13 (`--max-len` changes it). Long French
  words rarely interlock: a 15×15 grid at 12% with no limit has about ten 10+ letter slots,
  and fills about 10× slower.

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

- [x] **Step 4: parallel generation and CLI** (`src/generate.rs`, `src/main.rs`): every thread
      runs short attempts with a fresh layout and word order, with budgets following the Luby
      sequence; the first success stops the others. `bench`, 16 threads:

      | Size  | Black | Solved  | Median  | p95    | Max    |
      | ----- | ----- | ------- | ------- | ------ | ------ |
      | 7×7   | 12%   | 100/100 | 1.2 ms  | 1.8 ms | 2.5 ms |
      | 9×9   | 12%   | 100/100 | 6.1 ms  | 8.2 ms | 9.6 ms |
      | 9×13  | 12%   | 100/100 | 15.7 ms | 23 ms  | 38 ms  |
      | 11×11 | 12%   | 100/100 | 14.2 ms | 19.9 ms| 38 ms  |
      | 13×13 | 12%   | 50/50   | 156 ms  | 1.1 s  | 1.3 s  |
      | 15×15 | 15%   | 50/50   | 28 ms   | 53 ms  | 71 ms  |
      | 15×15 | 12%   | 49/50   | 2.6 s   | 8.6 s  | 9.3 s  |

- [x] **Step 5: faster search** (`src/domain.rs`, `src/solver.rs`, `src/skeleton.rs`):
      sparse reversible domains with residues, word ordering by crossing options, dom/wdeg
      slot choice, and the word-length cap. `bench`, 16 threads:

      | Size  | Black | Max word | Solved  | Median  | p95     | Max     |
      | ----- | ----- | -------- | ------- | ------- | ------- | ------- |
      | 7×7   | 12%   | –        | 100/100 | 2.1 ms  | 2.5 ms  | 2.9 ms  |
      | 9×9   | 12%   | –        | 100/100 | 6.5 ms  | 8.5 ms  | 10 ms   |
      | 9×13  | 12%   | –        | 100/100 | 11.9 ms | 15.8 ms | 20 ms   |
      | 11×11 | 12%   | –        | 100/100 | 13.9 ms | 23 ms   | 46 ms   |
      | 13×13 | 12%   | –        | 100/100 | 69 ms   | 239 ms  | 499 ms  |
      | 15×15 | 15%   | 11       | 50/50   | 20 ms   | 26 ms   | 31 ms   |
      | 15×15 | 12%   | 11       | 100/100 | 80 ms   | 278 ms  | 387 ms  |
      | 15×15 | 12%   | 15       | 30/30   | 814 ms  | 2.6 s   | 6.5 s   |

- [ ] Step 6: WASM web page and clues

## License

MIT
