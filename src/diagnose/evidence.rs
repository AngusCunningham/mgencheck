//! Report what the divide establishes, then suggest focused checks separately.
use std::collections::BTreeMap;
use std::io::{self, Write};

use cozy_chess::{
    Board, Move, Piece, Square, get_between_rays,
    util::{display_san_move, parse_uci_move},
};

use super::rules::{castle, describe, ep_target, pieces, pinner, violation_for};
use crate::{AppResult, divide::Divide, position::Position};

pub(super) struct Evidence<'a> {
    pub position: &'a Position,
    pub reference: &'a Divide,
    pub engine: &'a Divide,
    pub depth: u8,
}

/// All legal moves come from the reference map. Only these may be replayed.
fn captured_square(board: &Board, mv: Move) -> Option<Square> {
    if board.color_on(mv.to) == Some(!board.side_to_move()) {
        Some(mv.to)
    } else if board.piece_on(mv.from) == Some(Piece::Pawn)
        && mv.to.file() != mv.from.file()
        && ep_target(board) == Some(mv.to)
    {
        Some(Square::new(mv.to.file(), mv.from.rank()))
    } else {
        None
    }
}

fn is_checker_capture(board: &Board, mv: Move) -> bool {
    captured_square(board, mv).is_some_and(|sq| board.checkers().has(sq))
}

// Labels describe reference moves, never the engine's internal representation.
pub(super) fn move_class(board: &Board, mv: Move) -> &'static str {
    if let Some(c) = castle(board, mv) {
        return if c.rook.file() == cozy_chess::File::H {
            "kingside castling"
        } else {
            "queenside castling"
        };
    }
    let captured = captured_square(board, mv);
    if captured.is_some_and(|sq| sq != mv.to) {
        return "en passant";
    }
    if mv.promotion.is_some() {
        return if captured.is_some() {
            "capture promotion"
        } else {
            "promotion"
        };
    }
    if is_checker_capture(board, mv) {
        return "capture of the checker";
    }
    if !board.checkers().is_empty() {
        return if board.piece_on(mv.from) == Some(Piece::King) {
            "king escape"
        } else {
            "check interposition"
        };
    }
    if captured.is_some() {
        return "capture";
    }
    if board.piece_on(mv.from) == Some(Piece::Pawn) {
        return if (mv.to.rank() as u8).abs_diff(mv.from.rank() as u8) == 2 {
            "double pawn push"
        } else {
            "single pawn push"
        };
    }
    "non-capture"
}

fn nodes(n: u64) -> String {
    if n == 1 {
        "1 node".into()
    } else {
        format!("{n} nodes")
    }
}

fn inspect_legal(board: &Board, mv: Move) -> &'static str {
    if castle(board, mv).is_some() {
        return "Inspect castling rights, empty squares, the king's transit squares and UCI castling encoding.";
    }
    if captured_square(board, mv).is_some_and(|sq| sq != mv.to) {
        return "Inspect the en passant target, the captured pawn's square and king safety after both pawns move or disappear.";
    }
    if mv.promotion.is_some() {
        return "Inspect promotion expansion and the UCI suffix for each promotion choice.";
    }
    if is_checker_capture(board, mv) {
        return "Inspect captures of the checking piece in the check-evasion mask and the capture generator.";
    }
    if board.pinned().has(mv.from) {
        return "Inspect legal moves along a pin line, including captures of the pinning piece.";
    }
    if board.piece_on(mv.from) == Some(Piece::King) {
        return "Inspect the attack map with the king's origin vacated and any captured piece removed.";
    }
    if !board.checkers().is_empty() {
        return "Inspect the squares allowed for blocking a sliding check, including pawn pushes.";
    }
    match board.piece_on(mv.from) {
        Some(Piece::Pawn) if captured_square(board, mv).is_some() => {
            "Inspect pawn attack direction, file-edge masks and opposing occupancy."
        }
        Some(Piece::Pawn) => {
            "Inspect pawn push direction, starting rank and the empty-square mask."
        }
        Some(Piece::Knight) => "Inspect knight offsets, board edges and the destination mask.",
        _ => "Inspect sliding attack rays, the first blocker and destination filtering.",
    }
}

fn replies(board: &Board) -> usize {
    let mut count = 0;
    board.generate_moves(|group| {
        count += group.len();
        false
    });
    count
}

fn terminal(board: &Board) -> &'static str {
    if board.checkers().is_empty() {
        "stalemate"
    } else {
        "checkmate"
    }
}

#[derive(Default)]
pub(super) struct ReplyGroups(BTreeMap<&'static str, (usize, usize)>);

impl ReplyGroups {
    pub fn add(&mut self, evidence: &Evidence<'_>) -> AppResult<()> {
        let board = evidence.position.board();
        let Some(checker) = board.checkers().next_square() else {
            return Ok(());
        };
        let between = get_between_rays(board.king(board.side_to_move()), checker);
        for uci in evidence.reference.keys() {
            let mv = uci.parse::<Move>()?;
            let kind = if is_checker_capture(board, mv) {
                "captures of the checker"
            } else if board.piece_on(mv.from) == Some(Piece::King) {
                "other king moves"
            } else if between.has(mv.to) {
                "blocks"
            } else {
                "other evasions"
            };
            let (present, legal) = self.0.entry(kind).or_default();
            *legal += 1;
            *present += usize::from(evidence.engine.contains_key(uci));
        }
        Ok(())
    }

    pub fn report(&self, out: &mut impl Write) -> io::Result<()> {
        if !self.0.is_empty() {
            let groups = self
                .0
                .iter()
                .map(|(kind, (present, legal))| format!("{kind} {present}/{legal}"))
                .collect::<Vec<_>>();
            writeln!(
                out,
                "Legal replies listed by your engine: {}.",
                groups.join(", ")
            )?;
        }
        Ok(())
    }
}

impl Evidence<'_> {
    pub fn root_pattern(&self, out: &mut impl Write) -> AppResult<()> {
        let board = self.position.board();
        let mut groups = BTreeMap::new();
        for (uci, expected) in self.reference {
            let piece = describe(board, uci.parse::<Move>()?.from);
            let (different, legal) = groups.entry(piece).or_insert((0, 0));
            *legal += 1;
            *different += usize::from(self.engine.get(uci) != Some(expected));
        }
        if groups.len() > 1 {
            let groups = groups
                .into_iter()
                .map(|(piece, (different, legal))| format!("{piece} {different}/{legal}"))
                .collect::<Vec<_>>();
            writeln!(
                out,
                "Missing or miscounted legal root rows by moving piece: {}.",
                groups.join(", ")
            )?;
        }
        Ok(())
    }

    pub fn context(&self, out: &mut impl Write) -> AppResult<()> {
        let board = self.position.board();
        let side = board.side_to_move();
        let king = board.king(side);
        if self.reference.is_empty() {
            writeln!(out, "{side:?} has no legal moves ({})", terminal(board))?;
        }
        match board.checkers().len() {
            0 => writeln!(out, "{side:?} to move. The king on {king} is not in check.")?,
            1 => writeln!(
                out,
                "{side:?} to move. The {} is giving check to the king on {king}.",
                pieces(board, board.checkers())
            )?,
            _ => writeln!(
                out,
                "{side:?} to move. Double check on {king} from {}. Only king moves can evade both attacks.",
                pieces(board, board.checkers())
            )?,
        }
        let mut replies = ReplyGroups::default();
        replies.add(self)?;
        replies.report(out)?;
        Ok(())
    }

    pub fn branch(
        &self,
        out: &mut impl Write,
        uci: &str,
        expected: u64,
        actual: u64,
    ) -> AppResult<()> {
        let board = self.position.board();
        let mv = uci.parse::<Move>()?;
        let delta = i128::from(actual) - i128::from(expected);
        let kind = if delta < 0 { "too few" } else { "too many" };
        write!(
            out,
            "  {uci}  {kind} nodes (expected {expected}, got {actual}, {delta:+})"
        )?;
        write!(
            out,
            "  {} / {}",
            describe(board, mv.from),
            move_class(board, mv)
        )?;
        let child = self.position.after(uci)?;
        let no_replies = !child.board().generate_moves(|_| true);
        if no_replies {
            write!(out, " / {}", terminal(child.board()))?;
            if self.depth > 1 {
                write!(out, " ends before the requested depth")?;
            }
        } else if !child.board().checkers().is_empty() {
            write!(out, " / gives check")?;
        }
        writeln!(out)?;
        if no_replies && self.depth > 1 {
            writeln!(
                out,
                "    No legal replies. Check whether perft counts a terminal position as a leaf before depth zero."
            )?;
        }
        Ok(())
    }

    pub fn direct(&self, out: &mut impl Write, uci: &str) -> AppResult<()> {
        let mv = uci.parse::<Move>()?;
        let board = self.position.board();
        let piece = describe(board, mv.from);
        if let Some(&expected) = self.reference.get(uci) {
            writeln!(
                out,
                "Missing move {uci} ({piece}) — expected {}, no row reported.",
                nodes(expected)
            )?;
            self.explain_legal(out, uci, mv)?;
            if expected == 0 {
                writeln!(
                    out,
                    "  This omission does not change the total. Inspect whether the divide printer skips zero-node rows."
                )?;
            }
        } else {
            let actual = self.engine[uci];
            if crate::divide::unsuffixed_promotion(board, mv) {
                writeln!(
                    out,
                    "  Missing promotion suffix on {uci}. Counts for this key include any repeated rows. The output cannot identify individual promotion choices."
                )?;
            }
            writeln!(
                out,
                "Unexpected move {uci} ({piece}) — reported {}.",
                nodes(actual)
            )?;
            if let Some(problem) = violation_for(board, mv) {
                writeln!(out, "  Illegal in this FEN: {}", problem.fact)?;
                writeln!(out, "  Suggested check: {}", problem.inspect)?;
            } else {
                writeln!(
                    out,
                    "  No reference row. The rule checks did not establish a reason."
                )?;
            }
        }
        let alternatives: Vec<_> = self
            .reference
            .keys()
            .filter(|key| key.starts_with(&uci[..2]) && key.as_str() != uci)
            .map(|key| {
                format!(
                    "{key}{}",
                    if self.engine.contains_key(key) {
                        ""
                    } else {
                        " (missing)"
                    }
                )
            })
            .collect();
        if !alternatives.is_empty() {
            writeln!(
                out,
                "  Other legal moves from {}: {}.",
                mv.from,
                alternatives.join(", ")
            )?;
        }
        Ok(())
    }

    fn explain_legal(&self, out: &mut impl Write, uci: &str, mv: Move) -> AppResult<()> {
        let board = self.position.board();
        let next = self.position.after(uci)?;
        let after = next.board();
        let san = display_san_move(board, parse_uci_move(board, uci)?);
        let class = move_class(board, mv);
        write!(out, "  Legal: {san} ({class})")?;
        if let Some(c) = castle(board, mv) {
            write!(
                out,
                ". The king crosses {} and the rook moves from {} to {}",
                c.transit, c.rook, c.transit
            )?;
        } else if let Some(sq) = captured_square(board, mv) {
            write!(out, ". Captures the {} on {sq}", describe(board, sq))?;
        }
        if let Some(piece) = mv.promotion {
            write!(
                out,
                ". Promotes to a {}",
                format!("{piece:?}").to_lowercase()
            )?;
        }
        writeln!(out, ".")?;
        if let Some(sq) = pinner(board, mv.from) {
            writeln!(
                out,
                "  The {} on {sq} pins this piece. The move still keeps the king safe.",
                describe(board, sq)
            )?;
        }
        if !board.checkers().is_empty() {
            writeln!(
                out,
                "  After {uci}, the {:?} king on {} is safe.",
                board.side_to_move(),
                after.king(board.side_to_move())
            )?;
        }
        if !after.checkers().is_empty() {
            writeln!(
                out,
                "  Gives check to {} from {}.",
                after.king(after.side_to_move()),
                pieces(after, after.checkers())
            )?;
        }
        let count = replies(after);
        if count == 0 {
            writeln!(
                out,
                "  The result is {}. No legal replies.",
                terminal(after)
            )?;
        } else if count == 1 {
            writeln!(out, "  {:?} has one legal reply.", after.side_to_move())?;
        } else {
            writeln!(
                out,
                "  {:?} has {count} legal replies.",
                after.side_to_move()
            )?;
        }
        writeln!(out, "  Resulting FEN: {next}")?;
        writeln!(out, "  Suggested check: {}", inspect_legal(board, mv))?;
        if let Some(c) = castle(board, mv) {
            let alias = format!("{}{}", mv.from, c.rook);
            if self.engine.contains_key(&alias) {
                writeln!(
                    out,
                    "  The engine lists {alias}, the king-to-rook encoding of this castle. Verify its UCI notation."
                )?;
            }
        }
        Ok(())
    }
}
