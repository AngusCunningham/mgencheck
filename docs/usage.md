# Usage and engine protocol

[Quick start](../README.md) · [Reading a diagnosis](diagnostics.md)

Use `mgencheck -h` for common options and `mgencheck --help` for all settings. Supply the path to a local engine executable as the only positional argument. Use `./myengine` on Unix-like systems or `.\myengine.exe` on Windows. Paths containing spaces need quotes.

## Fixed suite

```sh
mgencheck ./myengine
mgencheck ./myengine --positions 0
mgencheck ./myengine --positions 12 --depth 3
```

The first command checks all 18 positions at depth 1, then checks passing positions at depths 2, 3 and 4. mgencheck investigates a failing position at its first differing depth and drops it from later passes. The remaining report budget carries over to continuous random testing. The second command ends after the suite. The third caps both stages at depth 3 and adds up to 12 random boards.

By default, mgencheck takes one example per failing starting position and stops after five diagnostic positions. Multiple missing or unexpected moves on one board count as one report. `--max-traces N` changes the limit. A failure during the fixed suite can exhaust the budget before random testing starts.

| Positions | Coverage |
| --- | --- |
| [Chess Programming Wiki perft positions](https://chessprogramming.org/Perft_Results) | Starting position, Peter McKenzie's Kiwipete, rook endgame, position 4 and its colour mirror, promotion tactics and the position 6 middlegame |
| Opening lines | Ruy Lopez, Open Sicilian and a bishop check with both blocks and a pawn capture available |
| King safety | Castling through attack, double check and an absolutely pinned rook |
| Pawn and endgame rules | En passant as a check evasion, en passant exposing the king, Black en passant, promotion choices, mate and stalemate in one |

The wiki benchmarks also check the internal reference against stored published totals where available. A failed reference self-check stops the run.

## Random positions

Generate one legal six-field FEN without starting an engine. The only output is the FEN.

```sh
mgencheck --generate-fen
```

Use `--random` to skip the fixed suite and start random testing immediately.

```sh
mgencheck ./myengine --random
mgencheck ./myengine --random --depth 3 --positions 30
```

Each generated board is printed before testing. mgencheck starts at depth 1 and increases the depth on that board until it reaches the cap (default 4), runs out of paths, times out or finds a mismatch. It investigates a mismatch using the same reload and nearby-line checks as the fixed suite, then moves on to the next board if the report limit allows.

`--positions N` counts only random starting positions. For example, `mgencheck ./myengine --positions 12` runs the suite and up to 12 random boards. A timed-out board counts towards this limit. Use a finite count for unattended runs, especially with `--all`, which removes the report limit.

The generator plays legal moves from the standard starting position using cozy-chess and keeps the game history for diagnostic probes. A standalone FEN uses a randomly chosen phase. Testing cycles through opening, middlegame and endgame, each from a new game. These are sampling rules, so the distribution favours a variety of material levels and is not uniform over all legal positions.

| Phase | How a board is selected |
| --- | --- |
| Opening | After 3–16 plies with at least 28 pieces |
| Middlegame | After 24–56 plies with 15–27 pieces |
| Endgame | At a randomly chosen material count of 5–12 pieces |

Counts include pawns and kings. Longer games favour captures, including en passant. The generator discards games that reach mate, stalemate, the 50-move threshold or a third occurrence of a position. It also discards games with only kings and minor pieces or that miss the target. Each sample allows up to 64 attempts of at most 200 plies each.

To reproduce a random failure, copy the printed starting FEN into `--fen` and set `--depth` to the failing depth. The FEN reproduces the board but does not include the history used for nearby-line checks.

## Single position

To test a single board, pass a quoted six-field FEN or `startpos`.

```sh
mgencheck ./myengine --fen "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1"
mgencheck ./myengine --fen "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1" --depth 4
mgencheck ./myengine --fen startpos --depth 5
```

A single position starts at depth 1. The first differing depth ends the climb and starts the investigation. `--depth N` sets an upper bound, including when used with the suite. Without a depth cap, a single position continues until a mismatch, a timeout, no remaining paths, or the maximum supported depth of 255.

A FEN must describe a standard chess position with all six fields, including the halfmove clock and fullmove number. Chess960 is outside the supported scope. A single FEN run may investigate several branches at its first failing depth.

## Timeouts

Each divide has a **30-second timeout** shared by your engine and the internal reference. The time limit applies separately to each divide, including follow-up checks. Use `--timeout 60` to allow longer searches.

During random testing a timeout cuts short the current board. If the engine timed out, mgencheck starts a new process before testing the next board so late output cannot affect it. A timeout during the fixed suite, a single FEN or an interactive check stops the run as incomplete. Startup failures and invalid output from the main engine process stop every mode. If a required follow-up fails, the summary keeps the observed mismatch and marks the investigation as incomplete. Optional state checks run separately.

## Interactive and advanced use

Use `mgencheck ./myengine --interactive` to keep the engine running and request an exact depth per position. Enter a FEN or `startpos`, then a depth from 1 to 255. Blank answers use the supplied command-line defaults or the starting position and depth 5. Type `quit` at either prompt or close stdin to exit. Each prompt starts a fresh trace budget. A mismatch still affects the exit status if a later comparison matches.

| Option | Default | Behaviour |
| --- | --- | --- |
| `--verbose` | off | Show matching rows as well as differences |
| `--max-traces N` | 5 | Limit the number of diagnostic positions |
| `--all` | off | Trace every differing branch at the failing depth, which can be expensive |
| `--timeout N` | 30 | Allow N seconds per divide |
| `--engine-command` | `auto` | Try `divide N`, then `go perft N` if rejected |
| `--completion` | `auto` | Select how the end of a divide is recognised |

Older commands using `--suite`, `--probe` and `--variations` still work. These options are no longer needed.

`--all` and `--max-traces` are mutually exclusive. The `--random` mode needs at least one board, so it cannot be combined with `--positions 0`. Use `--generate-fen` by itself. Both `--fen` and `--interactive` exclude the random options. In interactive mode, `--fen` and `--depth` set the prompt defaults.

## Engine requirements

The `divide` and `go perft` commands are engine extensions. A UCI engine that only supports ordinary search cannot provide the required counts. Your engine must support `uci`, `isready`, `position startpos`, `position fen ...` and a perft divide. Use standard chess and standard UCI notation such as `e1g1` for kingside castling and `a7a8n` for promotion.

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

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Timeout waiting for `uciok` or `readyok` | Check the executable path, UCI handshake and whether stdout is flushed after each response. |
| The engine ignores `divide` | Select `--engine-command perft` to send `go perft N` directly. |
| Rows arrive after `readyok` or a search pauses mid-output | Print a final node total and use `--completion marker`. The automatic 150 ms wait is a heuristic. |
| Reported total disagrees with the rows | Check for duplicate keys, missing lines and accumulated counts from earlier commands. |
| A terminal board returns no moves | Print an explicit zero total, such as `Nodes searched: 0`. |
| Optional state checks are incomplete | Check whether another engine process can start and whether `position … moves` is supported. The main comparison remains valid. |

See [exit codes](../README.md#exit-codes) when running from a script. For a finite CI job use a position limit and set an overall job timeout. The per-divide timeout does not bound the entire run.
