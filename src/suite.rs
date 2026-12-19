//! Run shallow comparisons across all positions before deepening any of them.
#[cfg(test)]
mod tests;

use std::io::Write;

use crate::{
    AppResult,
    diagnose::{self, Options, Root},
    divide::{Divide, QueryResult, total},
    position::Position,
};

struct Case {
    name: &'static str,
    fen: &'static str,
    setup: &'static str,
    totals: &'static [u64],
}

impl Case {
    const fn benchmark(name: &'static str, fen: &'static str, totals: &'static [u64]) -> Self {
        Self {
            name,
            fen,
            setup: "",
            totals,
        }
    }

    const fn scenario(name: &'static str, fen: &'static str, setup: &'static str) -> Self {
        Self {
            name,
            fen,
            setup,
            totals: &[],
        }
    }

    fn position(&self) -> Result<Position, String> {
        let mut position: Position = self.fen.parse()?;
        for mv in self.setup.split_whitespace() {
            position = position.after(mv)?;
        }
        Ok(position)
    }
}

// Published node totals provide an independent check of the reference divide.
// https://chessprogramming.org/Perft_Results (positions 1–6 and the mirror of 4).
const POSITION_4: &[u64] = &[6, 264, 9_467, 422_333, 15_833_292, 706_045_033];
const CASES: &[Case] = &[
    Case::benchmark(
        "CPW 1 / starting position",
        "startpos",
        &[
            20,
            400,
            8_902,
            197_281,
            4_865_609,
            119_060_324,
            3_195_901_860,
            84_998_978_956,
        ],
    ),
    Case::benchmark(
        "CPW 2 / Kiwipete",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        &[48, 2_039, 97_862, 4_085_603, 193_690_690, 8_031_647_685],
    ),
    Case::benchmark(
        "CPW 3 / rook endgame",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        &[
            14,
            191,
            2_812,
            43_238,
            674_624,
            11_030_083,
            178_633_661,
            3_009_794_393,
        ],
    ),
    Case::benchmark(
        "CPW 4 / check evasions",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        POSITION_4,
    ),
    Case::benchmark(
        "CPW 4 mirrored / Black to move",
        "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
        POSITION_4,
    ),
    Case::benchmark(
        "CPW 5 / promotion tactics",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        &[44, 1_486, 62_379, 2_103_487, 89_941_194],
    ),
    Case::benchmark(
        "CPW 6 / middlegame",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        &[46, 2_079, 89_890, 3_894_594, 164_075_551, 6_923_051_137],
    ),
    // Retain the setup moves so a depth-one failure can still be investigated
    // by varying a move before the tested position.
    Case::scenario("Ruy Lopez", "startpos", "e2e4 e7e5 g1f3 b8c6 f1b5"),
    Case::scenario(
        "Open Sicilian",
        "startpos",
        "e2e4 c7c5 g1f3 d7d6 d2d4 c5d4 f3d4",
    ),
    Case::scenario(
        "Capturing a checking bishop",
        "startpos",
        "a2a3 e7e5 d2d3 f8b4",
    ),
    Case::scenario(
        "Castling through attack",
        "4kr2/8/8/8/8/8/8/R3K2R w KQ - 0 1",
        "",
    ),
    Case::scenario("Double check", "4r1k1/8/8/8/1b6/8/8/4K2R w - - 0 1", ""),
    Case::scenario("Pinned rook", "7k/4r3/8/8/8/8/4R3/4K3 b - - 0 1", "e7e8"),
    Case::scenario(
        "En passant evades check",
        "7k/3p4/8/4P3/4K3/8/8/8 b - - 0 1",
        "d7d5",
    ),
    Case::scenario(
        "En passant exposes the king",
        "7k/5p2/8/r5PK/8/8/8/8 b - - 0 1",
        "f7f5",
    ),
    Case::scenario(
        "Black en passant",
        "7k/8/8/8/4p3/8/3P4/7K w - - 0 1",
        "d2d4",
    ),
    Case::scenario(
        "Promotion and underpromotion",
        "7k/P7/8/8/8/8/8/7K w - - 0 1",
        "",
    ),
    Case::scenario(
        "Mate and stalemate in one",
        "7k/5Q2/6K1/8/8/8/8/8 w - - 0 1",
        "",
    ),
];

#[cfg(test)]
pub(crate) fn test_positions() -> impl Iterator<Item = Position> {
    CASES.iter().map(|case| case.position().unwrap())
}

struct Seed {
    previous: Option<Divide>,
    name: &'static str,
    position: Position,
    setup: Option<(&'static str, &'static str)>,
    totals: &'static [u64],
}

pub fn run(
    max_depth: u8,
    options: Options,
    out: &mut impl Write,
    query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    let mut seeds = Vec::new();
    for case in CASES {
        let position = case
            .position()
            .map_err(|e| format!("Invalid suite case {}: {e}", case.name))?;
        seeds.push(Seed {
            previous: None,
            name: case.name,
            position,
            setup: Some((case.fen, case.setup)),
            totals: case.totals,
        });
    }
    writeln!(
        out,
        "Testing {} positions at depths 1 through {max_depth}.",
        seeds.len()
    )?;
    search(seeds, max_depth, options, out, query)
}

pub fn deepen(
    position: Position,
    max_depth: Option<u8>,
    options: Options,
    out: &mut impl Write,
    query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    writeln!(out, "Testing from {position}")?;
    let seed = Seed {
        previous: None,
        name: "FEN",
        position,
        setup: None,
        totals: &[],
    };
    search(
        vec![seed],
        max_depth.unwrap_or(u8::MAX),
        options,
        out,
        query,
    )
}

/// One bounded recap shared by all depths, including partially completed traces.
#[derive(Default)]
struct RunSummary {
    passed: usize,
    reported: usize,
    examples: Vec<String>,
}

impl RunSummary {
    fn record(&mut self, name: &str, depth: u8, issue: String) {
        self.reported += 1;
        if self.examples.len() < 20 {
            self.examples
                .push(format!("{name} at depth {depth} | {issue}"));
        }
    }

    fn print(&self, out: &mut impl Write) -> AppResult<()> {
        if self.reported == 0 {
            return Ok(());
        }
        writeln!(
            out,
            "\nRun summary | matched comparisons {} | diagnostic positions {}",
            self.passed, self.reported
        )?;
        for (index, issue) in self.examples.iter().enumerate() {
            writeln!(out, "  {}. {issue}", index + 1)?;
        }
        if self.reported > self.examples.len() {
            writeln!(out, "  See the trace above for the remaining reports.")?;
        }
        Ok(())
    }
}

fn search(
    seeds: Vec<Seed>,
    max_depth: u8,
    options: Options,
    out: &mut impl Write,
    query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    let suite = seeds.len() > 1;
    let mut summary = RunSummary::default();
    let result = sweep(seeds, max_depth, options, out, query, &mut summary);
    summary.print(out)?;
    let passed = summary.passed;
    result.map_err(|e| format!("Run incomplete after {passed} matching comparisons. {e}"))?;
    if summary.reported == 0 {
        if suite {
            writeln!(out, "All {passed} suite comparisons matched.")?;
        } else {
            writeln!(out, "All move counts match through depth {passed}.")?;
        }
    }
    Ok(summary.reported == 0)
}

/// Advance only positions that matched every shallower depth. Normally a
/// suite takes one example per position, sharing the budget across cases.
fn sweep(
    mut active: Vec<Seed>,
    max_depth: u8,
    options: Options,
    out: &mut impl Write,
    mut query: impl FnMut(&Position, u8) -> QueryResult,
    summary: &mut RunSummary,
) -> AppResult<()> {
    let mut per_position = options;
    if active.len() > 1 && options.trace_limit != usize::MAX {
        per_position.trace_limit = 1;
    }
    for depth in 1..=max_depth {
        let mut next = Vec::new();
        for mut seed in active {
            let name = seed.name;
            let position = &seed.position;
            write!(out, "Depth {depth} | {name} ... ")?;
            out.flush()?;
            let (reference, engine) = query(position, depth)
                .map_err(|e| format!("{name} at depth {depth} from {position}: {e}"))?;
            let nodes = total(&reference);
            if let Some(&published) = seed.totals.get(usize::from(depth - 1))
                && nodes != u128::from(published)
            {
                return Err(format!(
                    "Reference self-check failed for {name} at depth {depth}: expected {published}, got {nodes} from {position}"
                ).into());
            }

            if reference == engine {
                summary.passed += 1;
                writeln!(out, "matched ({} moves, {nodes} nodes)", reference.len())?;
                if options.verbose {
                    writeln!(out, "FEN: {position}")?;
                    for (mv, n) in &reference {
                        writeln!(out, "  {mv}  {n} each")?;
                    }
                }
                if nodes > 0 {
                    seed.previous = Some(reference);
                    next.push(seed);
                } else {
                    writeln!(out, "No remaining paths to deepen.")?;
                }
                continue;
            }

            writeln!(out, "mismatch.")?;
            if seed.previous.as_ref() == Some(&engine) {
                diagnose::report_depth_match(out, depth - 1)?;
            }
            let root = Root {
                position: seed.position,
                depth,
                rows: (reference, engine),
                progressive: true,
                setup: seed.setup,
            };
            diagnose::trace(root, per_position, out, &mut query, |issue| {
                summary.record(name, depth, issue)
            })?;
            if summary.reported >= options.trace_limit {
                writeln!(
                    out,
                    "Run limit reached ({} diagnostic positions).",
                    options.trace_limit
                )?;
                return Ok(());
            }
        }
        if next.is_empty() {
            break;
        }
        active = next;
    }
    Ok(())
}
