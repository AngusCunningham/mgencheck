# Contributing to mgencheck

## Report a problem

[Open an issue](https://github.com/AngusCunningham/mgencheck/issues) with the smallest example that shows the problem. Include whatever you can reproduce from this list.

- Full output of `mgencheck --version`, operating system and engine version. If the hash ends in `-dirty`, describe any local changes that might affect the result.
- Exact command, starting FEN, failing depth and moves leading to the diagnostic FEN
- Expected and observed counts for the affected moves
- Whether the result changes when repeated, after a reload or in a fresh process
- For communication issues, the engine's raw perft output including totals, `bestmove` and the timing of `readyok`

For a random failure, save the starting FEN and the diagnostic FEN. A position number alone cannot reproduce a random game. Remove private paths or other sensitive information from transcripts before sharing them. Engine source and binaries are generally unnecessary.

## Build and test

Use current stable Rust with Cargo, rustfmt and Clippy. From the repository root, run

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

The CLI tests launch a fixture in `tests/cli.rs` as a UCI subprocess. The tests do not require an installed chess engine. Debug builds sweep the fixed positions through depth 3 and release builds through depth 4. The tests also compare rule explanations with cozy-chess and replay generated games to check FENs, clocks and special moves.

## Submit a change

Keep changes focused. Include a regression test for a bug or a small reproducible example for a change to the report. Update the [usage guide](docs/usage.md) or [diagnostic guide](docs/diagnostics.md) when the user-facing behaviour changes.

- For engine communication, cover the relevant command and response order in `tests/cli.rs`.
- For a new benchmark, include the FEN or setup moves, the rule it tests and the source of any published node totals.
- For a diagnostic, separate the observation from likely causes. Include a counterexample where the suspected cause would be misleading.

Submit work you have the right to contribute under the project's [MIT License](LICENSE). Preserve third-party notices and identify the source and licence of any imported material.

## Build identifiers

Build from a Git checkout with Git available for an exact commit ID. The build script also recognises revisions recorded in Cargo source packages and archives produced by `git archive` with `export-subst`. Archive builds identify the source snapshot. They cannot detect subsequent edits to unpacked files.

GitHub builds need no manual version bump. Keep the numeric version in `Cargo.toml` for Cargo packaging. Publishing a new version to a package registry is a separate step that requires a new package version.

## Release checklist

1. Start from a clean checkout. Run the tests above and compare the examples in the [README](README.md) with the built CLI.
2. Review `cargo tree --locked --target all` and `cargo metadata --locked --format-version 1` against [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Check the exact crate versions, licence expressions, bundled licence files and source notices. Include build dependencies and platform-specific crates. Update the notices when `Cargo.lock` changes.
3. For the two cozy-chess crates, check the Git revision recorded in each crate's `.cargo_vcs_info.json`. Their published archives may omit the repository-level licence. The notices link to the revision used for the current lockfile. Retain the Unicode notice supplied with `unicode-ident` in addition to its MIT terms.
4. From a clean checkout, run `cargo package --locked --list` and `cargo package --locked`. Inspect the package for the sources, tests, lockfile, documentation, `LICENSE` and `THIRD_PARTY_NOTICES.md`. Confirm that Git tracks the same release files before tagging.
5. For prebuilt executables, run `cargo build --release --locked` for each target. Ship the executable with `LICENSE`, `THIRD_PARTY_NOTICES.md`, `Cargo.lock`, `README.md`, `CONTRIBUTING.md` and `docs/`. Include the standard library notices from the exact toolchain that built the binary. Look under `share/doc/rust/` in the directory printed by `rustc --print sysroot` for `COPYRIGHT-library.html` or the full `COPYRIGHT.html`. Check any additional runtime libraries bundled for the target.
6. Verify that `mgencheck --version` reports the full output of `git rev-parse HEAD` with no `-dirty` suffix. Use the short ID from `mgencheck -V` in the archive name, for example `mgencheck-<12-character-hash>-x86_64-pc-windows-msvc.zip`.
7. Unpack each archive in an empty directory. Run `mgencheck --version` and `mgencheck --generate-fen` from that directory and check that the licence and notices are readable.
