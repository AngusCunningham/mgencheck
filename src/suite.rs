//! Sweep each fixed depth across the suite, then deepen one random board at a time.
//! All boards in a run share the same report limit and final summary.
#[cfg(test)]
mod tests;

use std::io::Write;

use crate::{
    AppResult,
    diagnose::{self, Options, Root},
    divide::{Divide, QueryError, QueryResult, total},
    position::Position,
    random::{self, PHASES},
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

struct Seed<'a> {
    previous: Option<Divide>,
    name: &'a str,
    position: Position,
    setup: Option<(&'a str, &'a str)>,
    totals: &'static [u64],
}

fn benchmarks() -> AppResult<Vec<Seed<'static>>> {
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
    Ok(seeds)
}

pub struct Plan {
    pub include_suite: bool,
    pub random_positions: Option<usize>,
    pub max_depth: u8,
}

/// One run shares the issue budget across the fixed suite and every
/// generated board. A single user FEN may spend it all on one trace.
struct Run<'a> {
    max_depth: u8,
    per_position: Options<'a>,
    limit: usize,
    summary: RunSummary,
}

pub fn run(
    plan: Plan,
    options: Options<'_>,
    out: &mut impl Write,
    query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    let mut run = Run::new(plan.max_depth, options);
    if options.trace_limit != usize::MAX {
        run.per_position.trace_limit = 1;
    }
    let result = run.test_positions(plan, out, query);
    run.finish(out, result)
}

impl<'a> Run<'a> {
    fn new(max_depth: u8, options: Options<'a>) -> Self {
        Self {
            max_depth,
            per_position: options,
            limit: options.trace_limit,
            summary: RunSummary::default(),
        }
    }

    fn limit_reached(&self) -> bool {
        self.summary.reported >= self.limit
    }

    fn finish(&self, out: &mut impl Write, result: AppResult<()>) -> AppResult<bool> {
        if result.is_ok() && self.limit_reached() {
            let noun = if self.limit == 1 {
                "position"
            } else {
                "positions"
            };
            writeln!(out, "Run limit reached ({} diagnostic {noun}).", self.limit)?;
        }
        self.summary.print(out)?;
        if self.summary.timeouts > 0 {
            writeln!(
                out,
                "Random positions cut short by timeout: {}.",
                self.summary.timeouts
            )?;
        }
        result.map_err(|e| {
            format!(
                "Run incomplete after {} matching comparisons. {e}",
                self.summary.passed
            )
        })?;
        if self.summary.timeouts > 0 && self.summary.reported == 0 {
            return Err("Run incomplete because of timeouts.".into());
        }
        Ok(self.summary.reported == 0)
    }

    fn test_positions(
        &mut self,
        plan: Plan,
        out: &mut impl Write,
        mut query: impl FnMut(&Position, u8) -> QueryResult,
    ) -> AppResult<()> {
        let depth = self.max_depth;
        if plan.include_suite {
            let seeds = benchmarks()?;
            writeln!(
                out,
                "Testing {} positions at depths 1 through {depth}.",
                seeds.len()
            )?;
            self.sweep(seeds, out, &mut query)?;
            if self.summary.reported == 0 {
                writeln!(
                    out,
                    "All {} suite comparisons matched.",
                    self.summary.passed
                )?;
            }
        }
        if self.limit_reached() || plan.random_positions == Some(0) {
            return Ok(());
        }

        self.random_positions(plan.random_positions, out, query)
    }

    fn random_positions(
        &mut self,
        count: Option<usize>,
        out: &mut impl Write,
        mut query: impl FnMut(&Position, u8) -> QueryResult,
    ) -> AppResult<()> {
        writeln!(
            out,
            "Testing random positions at depths 1 through {}.",
            self.max_depth
        )?;
        if count.is_none() {
            writeln!(out, "Continuous random testing. Press Ctrl+C to stop.")?;
        }
        let mut rng = fastrand::Rng::new();
        for (index, phase) in PHASES.into_iter().cycle().enumerate() {
            if count == Some(index) || self.limit_reached() {
                break;
            }
            let sample = random::generate(phase, &mut rng)?;
            let name = format!("Random {} / {phase:?}", index + 1);
            writeln!(out, "\n{name} | FEN: {}", sample.position)?;
            let seed = Seed {
                previous: None,
                name: &name,
                position: sample.position,
                setup: Some(("startpos", &sample.moves)),
                totals: &[],
            };
            if let Err(error) = self.sweep(vec![seed], out, &mut query) {
                if !is_timeout(error.as_ref()) {
                    return Err(error);
                }
                self.summary.timeouts += 1;
                writeln!(out, "Skipping remaining checks for {name}. {error}")?;
            }
        }
        if self.summary.reported == 0 && self.summary.timeouts == 0 {
            writeln!(out, "All {} comparisons matched.", self.summary.passed)?;
        }
        Ok(())
    }

    /// Advance only positions that matched every shallower depth.
    fn sweep(
        &mut self,
        mut active: Vec<Seed<'_>>,
        out: &mut impl Write,
        mut query: impl FnMut(&Position, u8) -> QueryResult,
    ) -> AppResult<()> {
        for depth in 1..=self.max_depth {
            let mut next = Vec::new();
            for mut seed in active {
                if self.check_depth(&mut seed, depth, out, &mut query)? {
                    next.push(seed);
                }
                if self.limit_reached() {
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

    /// True if the next depth can still tell us something about this board.
    fn check_depth(
        &mut self,
        seed: &mut Seed<'_>,
        depth: u8,
        out: &mut impl Write,
        query: &mut impl FnMut(&Position, u8) -> QueryResult,
    ) -> AppResult<bool> {
        let summary = &mut self.summary;
        let name = seed.name;
        let position = &seed.position;
        write!(out, "Depth {depth} | {name} ... ")?;
        out.flush()?;
        let (reference, engine) = query(position, depth)
            .map_err(|e| e.context(format_args!("{name} at depth {depth} from {position}")))?;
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
            if self.per_position.verbose {
                writeln!(out, "FEN: {position}")?;
                for (mv, n) in &reference {
                    writeln!(out, "  {mv}  {n} each")?;
                }
            }
            if nodes == 0 {
                writeln!(out, "No remaining paths to deepen.")?;
                return Ok(false);
            }
            seed.previous = Some(reference);
            return Ok(true);
        }

        writeln!(out, "mismatch.")?;
        if seed.previous.as_ref() == Some(&engine) {
            diagnose::report_depth_match(out, depth - 1)?;
        }
        let root = Root {
            position: seed.position.clone(),
            depth,
            rows: (reference, engine),
            progressive: true,
            setup: seed.setup,
        };
        let before = summary.reported;
        let result = diagnose::trace(root, self.per_position, out, query, |issue| {
            summary.record(name, depth, issue)
        });
        if let Err(error) = &result
            && summary.reported == before
        {
            // The root mismatch is established even if the next
            // measurement fails before the first diagnosis completes.
            let reason = if is_timeout(error.as_ref()) {
                "timed out"
            } else {
                "incomplete"
            };
            summary.record(
                name,
                depth,
                format!("mismatch, investigation {reason}\n    FEN: {position}"),
            );
        }
        result?;
        Ok(false)
    }
}

fn is_timeout(error: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        error.downcast_ref::<QueryError>(),
        Some(QueryError::Timeout(_))
    )
}

pub fn deepen(
    position: Position,
    max_depth: Option<u8>,
    options: Options<'_>,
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
    let mut run = Run::new(max_depth.unwrap_or(u8::MAX), options);
    let result = run.sweep(vec![seed], out, query);
    let matched = run.finish(out, result)?;
    if matched {
        writeln!(
            out,
            "All move counts match through depth {}.",
            run.summary.passed
        )?;
    }
    Ok(matched)
}

/// One bounded recap shared by all depths, including partially completed traces.
#[derive(Default)]
struct RunSummary {
    passed: usize,
    reported: usize,
    timeouts: usize,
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
