mod evidence;
mod patterns;
mod probe;
mod rules;
mod state;
mod summary;
mod variations;

use std::collections::BTreeSet;
use std::io::{self, Write};

use crate::AppResult;
use crate::divide::{Divide, QueryResult, total};
use crate::position::Position;
use evidence::Evidence;
pub(crate) use probe::report_depth_match;
use summary::Summary;

#[derive(Clone, Copy)]
pub struct Options<'a> {
    pub verbose: bool,
    pub trace_limit: usize,
    pub probe: bool,
    pub variations: bool,
    pub state_checks: Option<crate::engines::Config<'a>>,
}

/// Keep the first measurement even if the engine changes its answer later.
pub struct Root<'a> {
    pub position: Position,
    pub depth: u8,
    pub rows: (Divide, Divide),
    /// Progressive runs have already compared every shallower depth.
    pub progressive: bool,
    pub setup: Option<(&'a str, &'a str)>,
}

struct Branch<'a> {
    uci: &'a str,
    expected: u64,
    actual: u64,
}

#[derive(Default)]
struct Differences<'a> {
    direct: Vec<&'a str>,
    branches: Vec<Branch<'a>>,
}

impl Differences<'_> {
    fn matched(&self) -> bool {
        self.direct.is_empty() && self.branches.is_empty()
    }

    fn explain_and_repeat(
        &self,
        out: &mut impl Write,
        evidence: &Evidence<'_>,
        path: &[String],
        probe: bool,
        query: &mut impl FnMut(&Position, u8) -> QueryResult,
    ) -> AppResult<bool> {
        let position = evidence.position;
        let depth = evidence.depth;
        if !self.direct.is_empty() {
            writeln!(out, "\nMove lists differ at depth {depth}.")?;
        }
        report_position(out, position, path)?;
        evidence.context(out)?;
        if depth > 1 && !self.direct.is_empty() {
            if !probe {
                writeln!(
                    out,
                    "Check this FEN at depth 1 to separate move listing from deeper perft behaviour."
                )?;
            } else if !path.is_empty() {
                let (_, shallow) = query(position, 1)
                    .map_err(|e| e.context(format_args!("Depth 1 probe of {position} failed")))?;
                probe::listing(out, evidence, &shallow)?;
            }
        }
        if self.matched() {
            writeln!(
                out,
                "The counts match after reloading this FEN at depth {depth}."
            )?;
        }
        for uci in &self.direct {
            evidence.direct(out, uci)?;
        }
        if depth == 1 && !self.branches.is_empty() {
            writeln!(
                out,
                "Check perft's base case. Each move at depth 1 contributes one node."
            )?;
        }
        if probe {
            probe::repeat(out, evidence, query)
        } else {
            Ok(true)
        }
    }
}

/// Print every count discrepancy, but prefer an immediately reproducible
/// missing or extra move over following a deeper branch.
fn compare_rows<'a>(
    evidence: &Evidence<'a>,
    verbose: bool,
    out: &mut impl Write,
) -> AppResult<Differences<'a>> {
    let reference = evidence.reference;
    let engine = evidence.engine;
    let mut deficit = 0_u128;
    let mut excess = 0_u128;
    let mut missing = 0;
    let mut extra = 0;
    let mut matching = 0;
    let mut differences = Differences::default();
    let moves: BTreeSet<_> = reference
        .keys()
        .chain(engine.keys())
        .map(String::as_str)
        .collect();
    for uci in moves {
        match (reference.get(uci), engine.get(uci)) {
            (Some(&expected), Some(&actual)) if expected != actual => {
                evidence.branch(out, uci, expected, actual)?;
                deficit += u128::from(expected.saturating_sub(actual));
                excess += u128::from(actual.saturating_sub(expected));
                differences.branches.push(Branch {
                    uci,
                    expected,
                    actual,
                });
            }
            (Some(count), Some(_)) => {
                matching += 1;
                if verbose {
                    writeln!(out, "  {uci}  {count} each")?;
                }
            }
            (Some(&count), None) => {
                missing += 1;
                deficit += u128::from(count);
                differences.direct.push(uci);
            }
            (None, Some(&count)) => {
                extra += 1;
                excess += u128::from(count);
                differences.direct.push(uci);
            }
            (None, None) => unreachable!("move comes from the union of both divides"),
        }
    }
    if !differences.matched() {
        let net = excess.abs_diff(deficit);
        let sign = match excess.cmp(&deficit) {
            std::cmp::Ordering::Less => "-",
            std::cmp::Ordering::Equal => "",
            std::cmp::Ordering::Greater => "+",
        };
        writeln!(
            out,
            "Rows: {matching} exact, {} different counts, {missing} missing, {extra} unexpected.",
            differences.branches.len()
        )?;
        writeln!(
            out,
            "Nodes relative to reference: {deficit} short, {excess} added, net {sign}{net}."
        )?;
        if deficit > 0 && excess > 0 {
            writeln!(
                out,
                "Offsetting differences hide {} in each direction in the total.",
                deficit.min(excess)
            )?;
        }
        patterns::report(evidence, out)?;
    }
    Ok(differences)
}

fn report_position(out: &mut impl Write, position: &Position, path: &[String]) -> io::Result<()> {
    if !path.is_empty() {
        writeln!(out, "Moves played: {}", path.join(" "))?;
    }
    writeln!(out, "FEN: {position}")
}

struct Trace {
    position: Position,
    depth: u8,
    path: Vec<String>,
    parent: Option<Parent>,
    earlier_findings: Vec<String>,
}

struct Parent {
    position: Position,
    mv: String,
    expected: u64,
    actual: u64,
}

impl Trace {
    fn child(&self, branch: &Branch<'_>) -> Result<Self, String> {
        let mut path = self.path.clone();
        path.push(branch.uci.to_owned());
        Ok(Self {
            position: self.position.after(branch.uci)?,
            depth: self.depth - 1,
            path,
            parent: Some(Parent {
                position: self.position.clone(),
                mv: branch.uci.to_owned(),
                expected: branch.expected,
                actual: branch.actual,
            }),
            earlier_findings: self.earlier_findings.clone(),
        })
    }

    /// Return whether loading this FEN changed the engine's parent count.
    fn check_reload(
        &self,
        expected: u128,
        actual: u128,
        summary: &mut Summary,
        out: &mut impl Write,
    ) -> AppResult<bool> {
        if let Some(parent) = &self.parent {
            let (parent_ref, parent_dev) = (parent.expected, parent.actual);
            if expected != u128::from(parent_ref) {
                return Err(format!(
                    "Inconsistent reference count after {}: expected {parent_ref} nodes, \
                     got {expected} after reloading {} at depth {}",
                    self.path.join(" "),
                    self.position,
                    self.depth
                )
                .into());
            }
            summary.follow(parent_dev, actual)?;
            if actual != u128::from(parent_dev) {
                summary.reload_changes += 1;
                writeln!(
                    out,
                    "Your engine counted {parent_dev} nodes in the parent, but {actual} after reloading this FEN: {}",
                    self.position
                )?;
                writeln!(
                    out,
                    "Check make/unmake, incremental state, FEN loading, perft counting and output repeatability."
                )?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub fn compare(
    position: Position,
    depth: u8,
    options: Options<'_>,
    out: &mut impl Write,
    mut query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    writeln!(out, "Perft depth {depth} from {position}")?;
    let rows = query(&position, depth)
        .map_err(|e| e.context(format_args!("While checking {position} at depth {depth}")))?;
    trace(
        Root {
            position,
            depth,
            rows,
            progressive: false,
            setup: None,
        },
        options,
        out,
        query,
        |_| {},
    )
}

/// Depth-first traversal. Each reported position consumes one trace, regardless
/// of how many missing or unexpected moves it contains. Publish each finding
/// immediately so later timeouts cannot lose completed diagnoses.
pub fn trace(
    start: Root<'_>,
    options: Options<'_>,
    out: &mut impl Write,
    mut query: impl FnMut(&Position, u8) -> QueryResult,
    mut record: impl FnMut(String),
) -> AppResult<bool> {
    let Options {
        verbose,
        trace_limit,
        probe,
        variations,
        state_checks,
    } = options;
    let Root {
        position,
        depth,
        rows,
        progressive,
        setup,
    } = start;
    let mut first = Some(rows);
    if progressive {
        writeln!(out, "Perft depth {depth} from {position}")?;
    }
    let mut pending = vec![Trace {
        position: position.clone(),
        depth,
        path: Vec::new(),
        parent: None,
        earlier_findings: Vec::new(),
    }];
    let mut reported = 0;
    let mut covered = (progressive && trace_limit > 1 && trace_limit != usize::MAX)
        .then(variations::Covered::new);
    let mut summary = Summary::default();
    let initial = position;

    while let Some(mut trace) = pending.pop() {
        let position = &trace.position;
        let depth = trace.depth;
        let root = trace.path.is_empty();
        if !root {
            writeln!(
                out,
                "\nFollowing {} at depth {depth}...",
                trace.path.join(" ")
            )?;
        }
        let (reference, engine) = match first.take() {
            Some(rows) => rows,
            None => query(position, depth).map_err(|e| {
                e.context(format_args!("While checking {position} at depth {depth}"))
            })?,
        };
        let expected = total(&reference);
        let actual = total(&engine);
        let reload_changed = trace.check_reload(expected, actual, &mut summary, out)?;
        let evidence = Evidence {
            position,
            reference: &reference,
            engine: &engine,
            depth,
        };
        if root || verbose {
            writeln!(
                out,
                "cozy-chess: {} moves, {expected} nodes | Your engine: {} distinct move keys, {actual} nodes",
                reference.len(),
                engine.len()
            )?;
        }

        let differences = compare_rows(&evidence, verbose, out)?;
        let matched = differences.matched();
        if root && matched {
            writeln!(out, "All move counts match.")?;
            if depth > 1 && expected > 0 {
                writeln!(
                    out,
                    "Equal branch counts can hide offsetting errors deeper in the tree."
                )?;
            }
            return Ok(true);
        }
        summary.observe(&evidence)?;
        if root {
            if differences.direct.len() + differences.branches.len() > 1 {
                evidence.root_pattern(out)?;
            }
            if probe && depth > 1 {
                if progressive {
                    // The depth-one result matched, so all legal keys were present.
                    writeln!(
                        out,
                        "All lower depths matched. First observed root difference at depth {depth}."
                    )?;
                    probe::listing(out, &evidence, &reference)?;
                } else {
                    probe::first_difference(out, &evidence, &mut query)?;
                }
            }
        }

        let report_here = matched || !differences.direct.is_empty() || depth == 1;
        if (reload_changed || root && depth > 2)
            && !report_here
            && let Some(config) = state_checks
        {
            // A deep search can damage the root even when the last pair
            // of plies reproduces cleanly. Retain evidence along this path.
            let extra = state::inspect(config, out, &trace, &evidence, None, false)?;
            if !extra.is_empty() {
                trace
                    .earlier_findings
                    .push(format!("at depth {depth}: {extra}"));
            }
        }
        let already_checked = report_here
            && !reload_changed
            && covered
                .as_ref()
                .is_some_and(|seen| seen.get(&(position.to_string(), depth)) == Some(&engine));
        if already_checked {
            writeln!(
                out,
                "Same discrepancy already verified on this board in a nearby line."
            )?;
        } else if report_here {
            let stable =
                differences.explain_and_repeat(out, &evidence, &trace.path, probe, &mut query)?;
            let mut finding = if !stable {
                writeln!(
                    out,
                    "Skipping nearby lines because the original divide changed on repeat."
                )?;
                "divide changed on repeat".into()
            } else if matched {
                "parent count differs from the reloaded position".into()
            } else if variations {
                variations::investigate(
                    out,
                    &evidence,
                    &initial,
                    setup,
                    &trace.path,
                    covered.as_mut(),
                    &mut query,
                )?
            } else {
                "divide differs".into()
            };
            if let Some(config) = state_checks {
                let extra = state::inspect(config, out, &trace, &evidence, setup, stable)?;
                if !extra.is_empty() {
                    finding.push_str(" | ");
                    finding.push_str(&extra);
                }
            }
            for earlier in &trace.earlier_findings {
                finding.push_str(" | ");
                finding.push_str(earlier);
            }
            let reload = if reload_changed && !matched {
                " (parent count also changed on reload)"
            } else {
                ""
            };
            record(format!(
                "{finding}{reload}\n    FEN: {position} (depth {depth})"
            ));
            reported += 1;
        }

        let can_descend = depth > 1 && !differences.branches.is_empty();
        if reported >= trace_limit {
            if can_descend || !pending.is_empty() {
                writeln!(
                    out,
                    "Trace limit reached. Use --all to investigate remaining branches."
                )?;
            }
            break;
        }
        if can_descend {
            // Reverse insertion keeps the next move in lexical UCI order.
            for branch in differences.branches.iter().rev() {
                pending.push(trace.child(branch)?);
            }
        }
        if report_here && progressive && trace_limit != usize::MAX && !root {
            // Sample another opening move before returning to more siblings
            // of the same failure. Exhaustive traces retain lexical DFS order.
            let siblings = pending
                .iter()
                .rev()
                .take_while(|next| next.path.first() == trace.path.first())
                .count();
            pending.rotate_right(siblings);
        }
    }
    summary.report(out)?;
    Ok(false)
}

#[cfg(test)]
mod tests;
