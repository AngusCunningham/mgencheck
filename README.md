# mgencheck

Find move-generation bugs in a UCI chess engine. **mgencheck** compares the number of legal continuations under each move (a *perft divide*) with an internal reference from [cozy-chess](https://github.com/analog-hors/cozy-chess). It follows a failing branch to a position you can load in a debugger, reports the missing or unexpected moves, and suggests what to inspect.

You need only your own engine. It must support standard chess and print per-move counts for `divide N` or `go perft N`. See the [engine protocol and troubleshooting guide](docs/usage.md#engine-requirements) for accepted output.

## Install

Install [Rust and Cargo](https://www.rust-lang.org/tools/install) using the current stable toolchain. From a checkout of this repository, run

```sh
cargo install --path . --locked
mgencheck --help
```

To build without installing, run `cargo build --release --locked`. The executable is `target/release/mgencheck` (`mgencheck.exe` on Windows).

## Identify a build

Git builds use the commit hash as their version. Run `mgencheck -V` for the first 12 characters or `mgencheck --version` for the full hash to include in a bug report. A `-dirty` suffix means the checkout had uncommitted changes to the package files when it was built.

The version is embedded at build time. You can run the executable without Git. If the source has no revision information, the command prints the Cargo package version and `(Git revision unavailable)`.

## Test your engine

```sh
mgencheck ./myengine
```

On Windows, try `mgencheck .\myengine.exe`. Quote paths containing spaces. Only run engines you trust. mgencheck launches the executable locally and may start another copy for diagnostic checks.

The default run tests **18 fixed positions** at increasing depths through depth 4, then cycles through random openings, middlegames and endgames. It stops after **five diagnostic positions**. If your engine keeps passing, testing continues until you press Ctrl+C.

For a finite first run or a CI check, use `--positions 0` to skip the random stage.

```sh
mgencheck ./myengine --positions 0 --depth 2
```

A clean run of that command ends with `All 36 suite comparisons matched.`

| Task | Command |
| --- | --- |
| Test the starting position through depth 4 | `mgencheck ./myengine --fen startpos --depth 4` |
| Test one FEN until a mismatch or timeout | `mgencheck ./myengine --fen "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1"` |
| Test 30 random boards through depth 3 | `mgencheck ./myengine --random --positions 30 --depth 3` |
| Print a random legal FEN without an engine | `mgencheck --generate-fen` |
| Choose the position and depth at a prompt | `mgencheck ./myengine --interactive` |

Each divide has a 30-second timeout by default. `--depth` sets the maximum for each board. `--positions` counts only random boards. See the [usage guide](docs/usage.md) for all modes, timeouts and completion markers.

## Read a failure

In this example the engine blocked a bishop check in every legal way but missed the one pawn capture that removes the checker.

```text
Moves played: d2d3 f8b4
FEN: rnbqk1nr/pppp1ppp/8/4p3/1b6/P2P4/1PP1PPPP/RNBQKBNR w KQkq - 1 3
White to move. The Black bishop on b4 is giving check to the king on e1.
Legal replies listed by your engine: blocks 5/5, captures of the checker 0/1.
Missing move a3b4 (White pawn) — expected 1 node, no row reported.
```

To reproduce the move list, copy the FEN **before** the missing move.

```sh
mgencheck ./myengine --fen "rnbqk1nr/pppp1ppp/8/4p3/1b6/P2P4/1PP1PPPP/RNBQKBNR w KQkq - 1 3" --depth 1 --verbose
```

mgencheck also checks nearby positions, reloads the board and tests whether a search changes the next move list. These comparisons can narrow down where to debug. UCI output alone cannot prove a specific internal defect. See [how to interpret a diagnosis](docs/diagnostics.md).

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | All requested comparisons matched, or FEN generation succeeded. |
| `1` | A discrepancy was found. Some random boards may also have timed out. |
| `2` | Invalid input, a fatal error, or a run that ended with timeouts and no confirmed discrepancy. |

## Contributing

[Report a bug](https://github.com/AngusCunningham/mgencheck/issues) or read the [contribution guide](CONTRIBUTING.md) for reproduction details, tests and release checks.

## Licence and credits

mgencheck is available under the [MIT License](LICENSE). You may use, modify and redistribute it, including commercially, provided you keep the copyright and permission notice in copies or substantial portions.

[cozy-chess](https://github.com/analog-hors/cozy-chess) supplies the chess rules, [clap](https://github.com/clap-rs/clap) parses the command line and [fastrand](https://github.com/smol-rs/fastrand) selects random moves. The fixed suite uses benchmark positions and node counts from the [Chess Programming Wiki's Perft Results](https://chessprogramming.org/Perft_Results).

Third-party components retain their own licences. See [third-party notices](THIRD_PARTY_NOTICES.md) and the [binary release checklist](CONTRIBUTING.md#release-checklist).
