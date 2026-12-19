//! Black-box controls for board setup and restoration. Use a separate process
//! so a failed optional command cannot contaminate the original trace.
use std::io::{self, Write};

use cozy_chess::{Board, Move, Piece, util::display_uci_move};

use super::{
    Trace,
    evidence::Evidence,
    probe::{differences, value},
    rules::{castle, describe},
};
use crate::{
    divide::{Divide, QueryError, total},
    engines::{Config, Engine},
    position::{Position, captured_square},
};

#[derive(Default)]
struct Report {
    lines: Vec<String>,
    findings: Vec<&'static str>,
}

impl Report {
    fn note(&mut self, text: impl Into<String>) {
        self.lines.push(text.into());
    }

    fn finding(&mut self, label: &'static str, explanation: &str) {
        self.findings.push(label);
        self.note(explanation);
    }

    fn changes(&mut self, first: &Divide, next: &Divide) {
        let changed = differences(first, next);
        let examples = changed
            .iter()
            .take(6)
            .map(|mv| format!("{mv} {} -> {}", value(first, mv), value(next, mv)))
            .collect::<Vec<_>>();
        self.note(format!(
            "{} changed keys. {}",
            changed.len(),
            examples.join(", ")
        ));
    }
}

pub(super) fn inspect(
    config: Config<'_>,
    out: &mut impl Write,
    trace: &Trace,
    evidence: &Evidence<'_>,
    setup: Option<(&str, &str)>,
    stable: bool,
) -> io::Result<String> {
    writeln!(out, "\nState checks in a separate engine process")?;
    out.flush()?;
    let mut report = Report::default();
    if let Err(error) = measure(config, trace, evidence, setup, stable, &mut report) {
        report.note(format!("Optional state checks incomplete. {error}"));
    }
    for line in report.lines {
        writeln!(out, "  {line}")?;
    }
    Ok(report.findings.join(", "))
}

fn measure(
    config: Config<'_>,
    trace: &Trace,
    evidence: &Evidence<'_>,
    setup: Option<(&str, &str)>,
    stable: bool,
    report: &mut Report,
) -> Result<(), QueryError> {
    let mut engine = config.isolated()?;
    let (position, depth) = match &trace.parent {
        Some(parent) => (&parent.position, trace.depth + 1),
        None => (&trace.position, trace.depth),
    };
    report.note(format!("Search at depth {depth} from {position}"));
    let before = engine.divide(position, 1)?;
    let search = if depth == 1 {
        before.clone()
    } else {
        engine.divide(position, depth)?
    };
    let reproduced = if let Some(parent) = &trace.parent {
        let key = &parent.mv;
        report.note(format!(
            "Branch {key}: reference {}, original {}, isolated {}. Child FEN total {}.",
            parent.expected,
            parent.actual,
            value(&search, key),
            total(evidence.engine)
        ));
        search.get(key) == Some(&parent.actual)
    } else {
        &search == evidence.engine
    };
    if !reproduced {
        report.finding("result changed in isolation",
            "The original result did not reproduce in this process. Check initialisation, stale caches, races and output synchronisation before assuming a deterministic rule error.");
    }
    restoration(&mut engine, position, depth, &before, &search, report)?;

    let direct = if trace.parent.is_some() {
        engine.divide(evidence.position, evidence.depth)?
    } else {
        search
    };
    let consistent = &direct == evidence.engine;
    if !consistent && trace.parent.is_some() {
        report.finding("child result varied", "The reloaded child divide changed between measurements. Check reproducibility and engine state first.");
        report.changes(evidence.engine, &direct);
    }
    if stable && consistent && &direct != evidence.reference {
        let shallow = if evidence.depth == 1 {
            &direct
        } else if trace.parent.is_none() {
            &before
        } else {
            &engine.divide(evidence.position, 1)?
        };
        classify(evidence, shallow, report);
    }
    if let Some(parent) = &trace.parent {
        let comparison = replay(
            &mut engine,
            &parent.position,
            &parent.mv,
            evidence,
            &direct,
            report,
        )?;
        if let Replay::Different(played) = comparison
            && reproduced
            && consistent
        {
            let branch = u128::from(parent.actual);
            if played == branch && total(&direct) != branch {
                report.note("The parent count agrees with move replay alone. Check the move application code shared by those paths. Equal totals do not establish equal subtrees.");
            } else if total(&direct) == branch && played != branch {
                report.note("The parent count agrees with the loaded FEN alone. Check how the UCI moves suffix is parsed and applied separately from perft.");
            }
        }
        if stable
            && consistent
            && reproduced
            && comparison == Replay::Same
            && total(&direct) != u128::from(parent.actual)
        {
            if &direct == evidence.reference {
                report.finding("parent traversal differs",
                    "Both child setups match the reference, but the parent branch is wrong. Prioritise the recursive perft path, undo between siblings, cached counts and the depth-one bulk counter. Log the state entering this child inside perft.");
            } else {
                report.finding("additional parent discrepancy",
                    "Both child setups give the same wrong divide. Its total still differs from the parent branch. Check both the child discrepancy and state or counting inside the parent search.");
            }
        }
    } else if let Some((fen, moves)) = setup {
        // Suite scenarios and generated boards can have a known last move
        // even when the first disagreement is at the root.
        let mut line = moves.split_whitespace();
        if let Some(last) = line.next_back() {
            let mut parent: Position = fen.parse()?;
            for mv in line {
                parent = parent.after(mv)?;
            }
            replay(&mut engine, &parent, last, evidence, &direct, report)?;
        }
    }
    Ok(())
}

fn restoration(
    engine: &mut Engine,
    position: &Position,
    depth: u8,
    before: &Divide,
    search: &Divide,
    report: &mut Report,
) -> Result<(), QueryError> {
    // No position command between the search and the observation.
    let after = engine.current(position, 1)?;
    let reset = engine.divide(position, 1)?;
    if before != &reset {
        report.finding("reload unstable",
            "Depth-1 results differ even after reloading the same board. The restoration check is inconclusive. Check command reset, deterministic output and stale shared state.");
        report.changes(before, &reset);
    } else if before == &after {
        if depth == 1 {
            report.note("Three depth-1 divides agreed, including one without a reload. No deeper search was tested here.");
        } else {
            report.note("Depth 1 was identical before the search, without reloading afterwards and after reset. This cannot exclude transient corruption between siblings or changes invisible at depth 1.");
        }
    } else {
        report.note("Depth 1 changed without a reload. Reloading restored the original rows.");
        report.changes(before, &after);
        if depth > 1 {
            child_signature(position, &after, report);
        }
        let repeated = engine.divide(position, depth)?;
        let again = engine.current(position, 1)?;
        let restored = engine.divide(position, 1)?;
        if &repeated != search || again != after || &restored != before {
            report.finding("inconsistent post-search results",
                "The change did not repeat consistently. Check nondeterminism, search completion and per-command buffer reset.");
        } else {
            if depth > 1 && engine.current(position, 1)? == restored {
                report.finding("possible make/unmake leak",
                    "Twice, the depth-1 divide changed after the deeper search and recovered on reload. Two depth-1 requests alone agreed. Suspect incomplete make/unmake or search state leaking across commands. Compare a saved root snapshot with the state after each undo.");
            } else {
                report.finding("state changes between requests",
                    "Even consecutive depth-1 requests can differ without a reload. Check whether perft consumes the position, leaves stale output or fails to undo legality checks. This does not isolate deeper recursion.");
            }
            report.note("Compare piece lists and bitboards, side to move, king squares, castling rights, en passant, clocks, undo stack and a recomputed hash. UCI rows cannot prove which field changed.");
        }
    }
    Ok(())
}

fn legal_keys(board: &Board) -> Divide {
    let mut rows = Divide::new();
    board.generate_moves(|group| {
        for mv in group {
            rows.insert(display_uci_move(board, mv).to_string(), 1);
        }
        false
    });
    rows
}

fn child_signature(position: &Position, after: &Divide, report: &mut Report) {
    if after.is_empty() || after.values().any(|&n| n != 1) {
        return;
    }
    let board = position.board();
    let mut candidates = Vec::new();
    board.generate_moves(|group| {
        for mv in group {
            let mut child = board.clone();
            child.play_unchecked(mv);
            if legal_keys(&child) == *after {
                candidates.push(display_uci_move(board, mv).to_string());
            }
        }
        false
    });
    if candidates.len() > 4 {
        report.note(format!("The changed rows exactly match the legal replies to {} different moves. They cannot identify which board was retained.", candidates.len()));
    } else if !candidates.is_empty() {
        report.note(format!(
            "The changed rows exactly match the legal replies after {}. Check the return from those moves. Different boards can have identical move lists.",
            candidates.join(", ")
        ));
    }
}

#[derive(PartialEq)]
enum Replay {
    Same,
    Different(u128),
    Inconclusive,
}

fn replay(
    engine: &mut Engine,
    parent: &Position,
    mv: &str,
    evidence: &Evidence<'_>,
    direct: &Divide,
    report: &mut Report,
) -> Result<Replay, QueryError> {
    let child = evidence.position;
    let depth = evidence.depth;
    if parent.after(mv)?.to_string() != child.to_string() {
        return Err("Replay would reach a different FEN".into());
    }
    report.note(format!(
        "Replay at depth {depth}: {} moves {mv}",
        parent.command()
    ));
    report.note(transition(
        parent,
        mv.parse().map_err(|_| "Invalid replay move")?,
        child,
    ));
    let played = engine
        .replay(parent, mv, child, depth)
        .map_err(|e| e.context("UCI move replay unavailable"))?;
    if &played == direct {
        report.note("Playing the move and loading the child FEN gave identical rows and counts.");
        return Ok(Replay::Same);
    }
    report.note(format!(
        "Child FEN {} nodes, move replay {} nodes, reference {} nodes.",
        total(direct),
        total(&played),
        total(evidence.reference)
    ));
    report.changes(direct, &played);
    let reset = engine.divide(child, depth)?;
    let again = engine.replay(parent, mv, child, depth)?;
    if &reset != direct || played != again {
        report.finding("setup results unstable", "The setup difference was not repeatable. Check position reset and output timing first.");
        return Ok(Replay::Inconclusive);
    }
    if !played.is_empty() && played.keys().eq(legal_keys(parent.board()).keys()) {
        report.finding("possible ignored UCI moves",
            "Replay listed exactly the parent's legal move keys. Check support for the UCI moves suffix and side-to-move update before investigating undo.");
        return Ok(Replay::Inconclusive);
    }
    let direction = if direct == evidence.reference {
        "Loading the FEN matched the reference twice. Check UCI move parsing and incremental make."
    } else if &played == evidence.reference {
        "Playing the move matched the reference twice. Prioritise FEN parsing and reconstruction of derived state."
    } else {
        "Neither setup matched the reference. Compare FEN loading with incremental move application."
    };
    report.finding("setup-dependent divide", direction);
    report.note("The two setup paths disagree reproducibly. This comparison alone does not test undo. Check history-dependent draw handling and cached state too.");
    Ok(Replay::Different(total(&played)))
}

fn classify(evidence: &Evidence<'_>, shallow: &Divide, report: &mut Report) {
    let reference = evidence.reference;
    let engine = evidence.engine;
    if evidence.depth == 1 {
        if reference.keys().eq(engine.keys()) {
            report.finding("depth-1 counting error",
                "The legal move keys are complete at depth 1. Check the one-node base case, duplicate accumulation and count printing.");
        } else {
            report.finding("repeatable depth-1 move-list error",
                "The move-list discrepancy reproduces in a depth-1 divide of the directly loaded board. If the setup paths agree, inspect generation, legality filtering and UCI encoding. A legality filter may itself make and undo moves.");
        }
    } else if reference.keys().ne(engine.keys()) && !reference.is_empty() {
        if shallow == &legal_keys(evidence.position.board()) {
            report.finding("depth-dependent move list",
                "The isolated depth-1 divide is correct. The deeper search changes the move keys. Check move buffers shared across plies, zero-count suppression and differences between bulk and recursive generation.");
        } else {
            report.note("The isolated depth-1 divide also differs from the reference. Resolve its move-list or counting errors before relying on deeper totals.");
        }
    }
}

/// Describe only changes required by the legal transition, never inferred
/// contents of the tested engine's board.
pub(super) fn transition(parent: &Position, mv: Move, child: &Position) -> String {
    let board = parent.board();
    let mut changes = vec![format!(
        "{} {} to {}",
        describe(board, mv.from),
        mv.from,
        mv.to
    )];
    if let Some(c) = castle(board, mv) {
        changes.push(format!("rook {} to {}", c.rook, c.transit));
    }
    if let Some(square) = captured_square(board, mv) {
        changes.push(format!("remove {} on {square}", describe(board, square)));
    }
    if let Some(piece) = mv.promotion {
        changes.push(format!("replace the pawn with a {piece:?}"));
    }
    if board.piece_on(mv.from) == Some(Piece::King) {
        changes.push(format!("update king square to {}", mv.to));
    }
    let from = parent.to_string();
    let to = child.to_string();
    for (label, (old, new)) in ["turn", "castling", "en passant", "halfmove", "fullmove"]
        .into_iter()
        .zip(
            from.split_whitespace()
                .skip(1)
                .zip(to.split_whitespace().skip(1)),
        )
    {
        if old != new {
            changes.push(format!("{label} {old} -> {new}"));
        }
    }
    format!("Expected on make, reverse on undo: {}.", changes.join(", "))
}
