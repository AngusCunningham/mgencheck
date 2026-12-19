# mgencheck

Test a UCI chess engine's move generation against `cozy-chess`. mgencheck runs perft, compares the count for each move, and follows mismatches to a board you can load in a debugger. The reference is built in. You only need your own engine.

## Quick start

Install with `cargo install --path . --locked`, or build with `cargo build --release --locked` and use the executable in `target/release`. Quote paths containing spaces.

```sh
mgencheck myengine.exe
```

This runs the **18-position suite** at depth 1, then deepens the passing positions through depth 4. When a position fails, mgencheck investigates it, records an example and moves on to the other positions. It stops after **five diagnostic positions** or when the sweep finishes. A clean default run checks 72 divides.

To test a single board, pass a quoted six-field FEN or `startpos`.

```sh
mgencheck myengine.exe --fen "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1"
mgencheck myengine.exe --fen "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1" --depth 4
mgencheck myengine.exe --fen startpos --depth 5
```

A single position starts at depth 1. The first differing depth ends the climb and starts the investigation. `--depth N` sets an upper bound, including when used with the suite. Without a depth cap, a single position continues until a mismatch, a timeout, no remaining paths, or the maximum supported depth of 255.

Each divide has a **30-second timeout** shared by your engine and the internal reference. The time limit applies separately to each divide, including follow-up checks. A timeout stops the run as incomplete and keeps any completed diagnoses in the summary. Use `--timeout 60` to allow longer searches.

Use `-h` for the common options and `--help` for advanced settings.

## Reading a diagnosis

mgencheck checks every move key and its node count, even when both totals agree. It reloads a differing branch as a FEN and reduces the remaining depth by one until it finds a move-list discrepancy, a bad count at depth 1 or a change in the engine's result after reloading.

For example, one engine disagreed at depth 3 after `a2a3 e7e5`. You can start there directly.

```sh
mgencheck myengine.exe --fen "rnbqkbnr/pppp1ppp/8/4p3/8/P7/1PPPPPPP/RNBQKBNR w KQkq e6 0 2" --depth 3
```

The first branch led to this report.

```text
Move lists differ at depth 1.
Moves played: d2d3 f8b4
FEN: rnbqk1nr/pppp1ppp/8/4p3/1b6/P2P4/1PP1PPPP/RNBQKBNR w KQkq - 1 3
White to move. The Black bishop on b4 is giving check to the king on e1.
Legal replies listed by your engine: blocks 5/5, captures of the checker 0/1.
Missing move a3b4 (White pawn) — expected 1 node, no row reported.
  Legal: axb4 (capture of the checker). Captures the Black bishop on b4.
  After a3b4, the White king on e1 is safe.
  Black has 26 legal replies.
  Resulting FEN: rnbqk1nr/pppp1ppp/8/4p3/1P6/3P4/1PP1PPPP/RNBQKBNR b KQkq - 0 3
  Suggested check: Inspect captures of the checking piece in the check-evasion mask and the capture generator.
Repeat after reload: identical counts for every move key on both runs.
```

The first FEN is the board **before** the discrepancy. Re-run that FEN with `--depth 1 --verbose` to see all immediate replies. The resulting FEN shows the reference board after a missing legal move. For unexpected moves, the report can identify blockers, attackers, pin lines, invalid castling, en passant and promotion errors.

### Automatic follow-up checks

mgencheck repeats each reported divide in the same engine process. If the answer changes, the report highlights which rows changed and skips the nearby comparisons for that unstable result. A matching repeat cannot erase the first mismatch.

If a failing divide exactly matches the reference from the previous depth, mgencheck suggests checking depth parsing and recursion limits. Automatic runs reuse the earlier result for this check.

For a stable move discrepancy, mgencheck looks for up to two other boards where the suspect move can be checked at the same depth. It tries changing one of the last four moves, preferring alternatives from the same square, then replays the remaining moves if legal. Some suite cases include the moves leading to the board. A FEN alone supplies no prior moves. When history is limited, mgencheck can also consider up to 512 legal two-ply continuations to find comparable boards.

The comparison keeps the side to move, source piece, pin status, number of checks and move category or violation type comparable. The reference selects the boards before querying the engine. If none qualify, the report says so.

For example, from `startpos` the move changes `d2d3` to `d2d4` and `e7e5` to `e7e6` can both preserve the bishop check above. One engine produced the following pattern.

```text
Across comparable positions including the original
  a3b4 was missing in 3/3 distinct positions tested.
Legal replies listed by your engine: blocks 15/15, captures of the checker 0/3.
```

This points to captures of a checking piece as a useful test case. The counts include counterexamples and apply only to the boards tested. When comparing branch counts, mgencheck treats undercounts and overcounts as different symptoms. A divide cannot prove whether the engine omitted the move during generation, filtering or printing.

### Trace and run summaries

The default budget is five diagnostic positions per run. A suite normally takes one example per failing starting position and skips that position at greater depths. A single FEN can use the budget on multiple branches at its first failing depth, giving other root moves a turn before revisiting siblings.

Multiple discrepancies on one board count as one report. Reloads and nearby checks consume no extra trace slots. If the main trace reaches a nearby board already used to verify the same discrepancies, identical results at the same depth count once. A changed answer or a conflict with the parent branch count gets a fresh investigation. Several reports can still reflect the same code defect.

The run summary gives the failing starting positions, depths, symptoms and diagnostic FENs. The detailed trace includes every root difference. Signed differences are engine minus reference. Each divide shows shortfall and excess separately because opposite errors can cancel in the total.

* A missing row subtracts its reference count. An unexpected row adds its engine count.
* At depth 1 every legal move contributes one node. A different count points to counting or output behaviour.
* A legal move that ends the game before the requested depth can have zero descendants. Omitting that row changes the move list without changing the total.
* If a parent count differs from the total after loading the child FEN, inspect move application, undo, FEN loading and repeatability.
* Untraced branches contribute their remaining net difference. Matching branch counts can still hide offsetting errors further down the tree.

## Positions in the suite

| Positions | Coverage |
| --- | --- |
| [Chess Programming Wiki perft positions](https://chessprogramming.org/Perft_Results) | Starting position, Kiwipete, rook endgame, position 4 and its colour mirror, promotion tactics and the position 6 middlegame |
| Opening lines | Ruy Lopez, Open Sicilian and a bishop check with both blocks and a pawn capture available |
| King safety | Castling through attack, double check and an absolutely pinned rook |
| Pawn and endgame rules | En passant as a check evasion, en passant exposing the king, Black en passant, promotion choices, mate and stalemate in one |

The wiki benchmarks also check the internal reference against stored published totals where available. A failed reference self-check stops the run.

## Interactive and advanced use

Use `mgencheck myengine.exe --interactive` to keep the engine running and request an exact depth per position. Enter a FEN or `startpos`, then a depth from 1 to 255. Blank answers use the supplied command-line defaults or the starting position and depth 5. Type `quit` at either prompt or close stdin to exit. Each prompt starts a fresh trace budget. A mismatch still affects the exit status if a later comparison matches.

| Option | Default | Behaviour |
| --- | --- | --- |
| `--verbose` | off | Show matching rows as well as differences |
| `--max-traces N` | 5 | Limit the number of diagnostic positions |
| `--all` | off | Trace every differing branch at the failing depth, which can be expensive |
| `--timeout N` | 30 | Allow N seconds per divide |
| `--engine-command` | `auto` | Try `divide N`, then `go perft N` if rejected |
| `--completion` | `auto` | Select how the end of a divide is recognised |

Older commands using `--suite`, `--probe` and `--variations` still work. These options are no longer needed.

## Engine requirements

Your engine must support `uci`, `isready`, `position startpos`, `position fen ...` and a perft divide. Use standard chess and standard UCI notation such as `e1g1` for kingside castling and `a7a8n` for promotion.

Each move needs a row such as `e2e4: 405385` or `info string e2e4: 405385`. Counts must fit in an unsigned 64-bit integer. Final totals labelled `Nodes searched:`, `Total nodes:` or `Total moves:` must agree with the row sum. A position with no legal moves requires an explicit zero total.

Duplicate move keys are errors. One diagnostic exception applies to repeated pawn moves to the last rank without a promotion suffix. mgencheck combines their counts under the invalid key, flags the missing suffix and leaves the individual promotion choices unresolved.

Choose `--engine-command perft` or `--engine-command divide` if your engine ignores or exits on unknown commands. Silence can mean a search is still running, so automatic detection avoids overlapping searches.

### Completion markers

The [UCI protocol](https://backscattering.de/chess/uci/#isready) allows an engine to answer `isready` while a search is running. mgencheck sends `isready` after each perft command.

| Mode | When to use it |
| --- | --- |
| `auto` | If `readyok` comes before any rows, wait for a final marker. If rows arrive first without a marker, allow 150 ms for more output after `readyok`. |
| `marker` | For asynchronous engines, wait for both `readyok` and a final node total or `bestmove`, in either order. Use this when output can pause between rows. |
| `readyok` | For synchronous engines that finish printing before `readyok`. An empty initial `divide` response also permits fallback to `go perft` in automatic command mode. |

Move rows received after a final marker or while waiting for a position to load are reported as protocol errors. Each response is limited to 10,000 lines and 2 MiB, with a 64 KiB limit per line.

Exit code **0** means all requested comparisons matched, **1** means a discrepancy was found, and **2** means the run could not finish because of a timeout, invalid input, reference error or engine communication error.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

The tests sweep all positions through depth 3 in debug builds and depth 4 in release builds. They check every source square, destination square and promotion choice on 13 representative boards. Reproducible games from every suite position also check the legality explanations and FEN replay against cozy-chess for up to 48 plies. A UCI fixture exercises the CLI, timing, automatic depth increases, run budget and subprocess pipes without an external engine.
