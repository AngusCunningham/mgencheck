//! Choose controls with the reference alone, before seeing the engine's answers.
use std::collections::BTreeMap;
use std::io::Write;

use cozy_chess::{Board, Move, util::display_uci_move};

use super::{
    evidence::{Evidence, ReplyGroups, move_class},
    probe::{differences, value},
    rules::violation_for,
};
use crate::{
    AppResult,
    divide::{Divide, QueryResult},
    position::Position,
};

struct Candidate {
    position: Position,
    line: String,
}

const LOOKBACK: usize = 4;
const CONTINUATION_LIMIT: usize = 512;

fn moves(position: &Position) -> Vec<String> {
    let board = position.board();
    let mut rows = Vec::new();
    board.generate_moves(|group| {
        rows.extend(
            group
                .into_iter()
                .map(|mv| display_uci_move(board, mv).to_string()),
        );
        false
    });
    rows.sort_unstable();
    rows
}

// Keep the side, moving piece, check status and rule under test fixed.
// In particular, an ordinary capture cannot stand in for a checker capture.
fn comparable(original: &Board, other: &Board, mv: Move) -> bool {
    if original.same_position(other)
        || original.side_to_move() != other.side_to_move()
        || original.piece_on(mv.from) != other.piece_on(mv.from)
        || original.color_on(mv.from) != other.color_on(mv.from)
        || original.pinned().has(mv.from) != other.pinned().has(mv.from)
        || original.checkers().len() != other.checkers().len()
    {
        return false;
    }
    match (violation_for(original, mv), violation_for(other, mv)) {
        (Some(a), Some(b)) => a.kind == b.kind,
        (None, None) => {
            move_class(original, mv) == move_class(other, mv)
                && original.piece_on(mv.to) == other.piece_on(mv.to)
        }
        _ => false,
    }
}

fn candidates(
    original: &Position,
    mv: Move,
    companion: Option<Move>,
    initial: &Position,
    setup: Option<(&str, &str)>,
    path: &[String],
) -> AppResult<Vec<Candidate>> {
    // A long generated game can have hundreds of plies. Once the trace
    // itself covers the lookback window its starting FEN is sufficient.
    let (mut current, lead) = match setup {
        Some((fen, setup)) if path.len() < LOOKBACK => (fen.parse()?, setup),
        _ => (initial.clone(), ""),
    };
    let line: Vec<_> = lead
        .split_whitespace()
        .chain(path.iter().map(String::as_str))
        .collect();
    let (prefix, line) = line.split_at(line.len().saturating_sub(LOOKBACK));
    for uci in prefix {
        current = current.after(uci)?;
    }
    let mut history = Vec::with_capacity(line.len());
    for &uci in line {
        let next = current.after(uci)?;
        history.push(current);
        current = next;
    }
    if current.to_string() != original.to_string() {
        return Err("Replayed moves do not reach the diagnostic FEN".into());
    }
    let mut found = Vec::<Candidate>::new();
    let mut partial = Vec::new();
    let mut consider = |position: Position, line: String| {
        if comparable(original.board(), position.board(), mv)
            && !found
                .iter()
                .any(|c| c.position.board().same_position(position.board()))
        {
            // Prefer boards which also preserve a second discrepancy from
            // the same piece, e.g. one legal and one illegal king move.
            if companion.is_none_or(|other| comparable(original.board(), position.board(), other)) {
                found.push(Candidate { position, line });
            } else if partial.len() < 2
                && !partial
                    .iter()
                    .any(|c: &Candidate| c.position.board().same_position(position.board()))
            {
                partial.push(Candidate { position, line });
            }
        }
        found.len() == 2
    };

    // Prefer another move by the same piece, starting nearest the problem.
    let mut substitutions = Vec::new();
    for (i, before) in history.iter().enumerate().rev() {
        for alt in moves(before) {
            if alt != line[i] {
                substitutions.push((alt[..2] != line[i][..2], i, alt));
            }
        }
    }
    substitutions.sort_by_key(|&(different_piece, _, _)| different_piece);
    let omitted = if prefix.is_empty() { "" } else { "... " };
    for (_, i, alt) in substitutions {
        let mut changed = line.to_vec();
        changed[i] = &alt;
        let result = changed[i..]
            .iter()
            .try_fold(history[i].clone(), |p, uci| p.after(uci));
        // Changing an earlier move can invalidate a later one.
        if let Ok(p) = result
            && consider(
                p,
                format!("{} -> {alt} | {omitted}{}", line[i], changed.join(" ")),
            )
        {
            return Ok(found);
        }
    }

    // A bare FEN may have no known lead-up. Try legal continuations, keeping
    // the same player on move. Bound the search even for very open boards.
    let mut budget = CONTINUATION_LIMIT;
    'continuations: for first in moves(original) {
        let child = original.after(&first)?;
        for second in moves(&child) {
            budget -= 1;
            if consider(
                child.after(&second)?,
                format!("from diagnostic FEN + {first} {second}"),
            ) || budget == 0
            {
                break 'continuations;
            }
        }
    }
    found.extend(partial.into_iter().take(2 - found.len()));
    Ok(found)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Symptom {
    Missing,
    Unexpected,
    Undercounted,
    Overcounted,
}

impl Symptom {
    fn at(evidence: &Evidence<'_>, uci: &str) -> Option<Self> {
        match (evidence.reference.get(uci), evidence.engine.get(uci)) {
            (Some(_), None) => Some(Self::Missing),
            (None, Some(_)) => Some(Self::Unexpected),
            (Some(a), Some(b)) if b < a => Some(Self::Undercounted),
            (Some(a), Some(b)) if b > a => Some(Self::Overcounted),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Unexpected => "unexpected",
            Self::Undercounted => "undercounted",
            Self::Overcounted => "overcounted",
        }
    }
}

/// A sibling already used to verify the same discrepancy can reappear in
/// the main trace. Only suppress a repeat when the complete answer agrees.
pub(super) type Covered = BTreeMap<(String, u8), Divide>;

pub(super) fn investigate(
    out: &mut impl Write,
    original: &Evidence<'_>,
    initial: &Position,
    setup: Option<(&str, &str)>,
    path: &[String],
    mut covered: Option<&mut Covered>,
    query: &mut impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<String> {
    // Prefer omissions, then illegal rows, then incorrect depth-one counts.
    let reference = original.reference;
    let engine = original.engine;
    let mut targets = Vec::new();
    for uci in differences(reference, engine) {
        if let Some(symptom) = Symptom::at(original, uci) {
            targets.push((uci, uci.parse::<Move>()?, symptom));
        }
    }
    let board = original.position.board();
    // A missing promotion suffix can explain several absent UCI keys at once.
    targets.sort_by_key(|(_, mv, symptom)| {
        (!crate::divide::unsuffixed_promotion(board, *mv), *symptom)
    });
    let Some(&(uci, mv, symptom)) = targets.first() else {
        return Err("Cannot investigate a matching divide".into());
    };
    let companion = targets
        .iter()
        .skip(1)
        .find(|(_, other, _)| other.from == mv.from)
        .map(|&(_, other, _)| other);
    let alternatives = candidates(original.position, mv, companion, initial, setup, path)?;
    if alternatives.is_empty() {
        writeln!(
            out,
            "No comparable legal line found for {uci} within the variation search."
        )?;
        return Ok(format!(
            "{} {uci} (no comparable line found)",
            symptom.label()
        ));
    }

    let class = violation_for(board, mv).map_or_else(|| move_class(board, mv), |v| v.kind);
    let depth = original.depth;
    writeln!(out, "\nNearby lines at depth {depth} for {uci} ({class})")?;
    let mut groups = ReplyGroups::default();
    groups.add(original)?;
    let mut stats = vec![(1, 1); targets.len()];
    for candidate in &alternatives {
        let pos = &candidate.position;
        let (reference, engine) = query(pos, depth).map_err(|e| {
            e.context(format_args!(
                "Variation {} at depth {depth} from {pos}",
                candidate.line
            ))
        })?;
        // Legal moves can have different subtree sizes across the boards.
        if reference.contains_key(uci) != original.reference.contains_key(uci) {
            return Err(format!("Inconsistent reference for variation {uci} from {pos}").into());
        }
        writeln!(
            out,
            "  {} | {uci} reference {}, engine {}",
            candidate.line,
            value(&reference, uci),
            value(&engine, uci)
        )?;
        writeln!(out, "  FEN: {pos}")?;
        let evidence = Evidence {
            position: pos,
            reference: &reference,
            engine: &engine,
            depth,
        };
        for (&(key, target, symptom), (repeated, tested)) in targets.iter().zip(&mut stats) {
            if comparable(board, pos.board(), target) {
                *tested += 1;
                *repeated += usize::from(Symptom::at(&evidence, key) == Some(symptom));
            }
        }
        groups.add(&evidence)?;
        evidence.context(out)?;
        if reference != engine {
            let changed = differences(&reference, &engine);
            let other = changed
                .iter()
                .copied()
                .filter(|&key| key != uci)
                .collect::<Vec<_>>();
            if !other.is_empty() {
                writeln!(out, "  Other differing rows: {}.", other.join(" "))?;
            }
            if let Some(seen) = covered.as_deref_mut()
                && changed.len() == targets.len()
                && targets.iter().all(|&(key, target, symptom)| {
                    comparable(board, pos.board(), target)
                        && Symptom::at(&evidence, key) == Some(symptom)
                })
            {
                seen.insert((pos.to_string(), depth), engine);
            }
        }
    }
    writeln!(out, "Across comparable positions including the original")?;
    let mut recap = Vec::new();
    for ((key, target, symptom), (repeated, tested)) in targets.into_iter().zip(stats) {
        if tested > 1 {
            if recap.len() < 2 {
                let kind = violation_for(board, target)
                    .map_or_else(|| move_class(board, target), |v| v.kind);
                recap.push(format!(
                    "{} {key} ({kind}) in {repeated}/{tested} positions",
                    symptom.label()
                ));
            }
            writeln!(
                out,
                "  {key} was {} in {repeated}/{tested} distinct positions tested.",
                symptom.label()
            )?;
        }
    }
    groups.report(out)?;
    Ok(recap.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_setup_and_trace_use_the_same_last_four_plies() {
        let game = "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6";
        let moves = game.split_whitespace().collect::<Vec<_>>();
        let replay = |line: &[&str]| {
            line.iter()
                .fold(Position::default(), |p, mv| p.after(mv).unwrap())
        };
        let original = replay(&moves);
        let base = replay(&moves[..4]);
        for split in [2, 4, 6, 8] {
            let initial = replay(&moves[..split]);
            let setup = moves[..split].join(" ");
            let path = moves[split..]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
            let alternatives = candidates(
                &original,
                "d2d3".parse().unwrap(),
                None,
                &initial,
                Some(("startpos", &setup)),
                &path,
            )
            .unwrap();
            assert_eq!(alternatives.len(), 2);
            for alt in alternatives {
                let (_, line) = alt.line.split_once(" | ").unwrap();
                let tail = line
                    .trim_start_matches("... ")
                    .split_whitespace()
                    .collect::<Vec<_>>();
                assert_eq!(tail.len(), LOOKBACK);
                let position = tail
                    .iter()
                    .try_fold(base.clone(), |p, mv| p.after(mv))
                    .unwrap();
                assert_eq!(position.to_string(), alt.position.to_string());
                assert_ne!(position.to_string(), original.to_string());
            }
        }
    }
}
