//! Explain standard UCI moves in the supplied FEN. Never play an illegal
//! move on a Board. For king safety, change only the relevant occupancy.
use cozy_chess::{
    BitBoard, Board, File, Move, Piece, Rank, Square, get_between_rays, get_bishop_moves,
    get_bishop_rays, get_king_moves, get_knight_moves, get_pawn_attacks, get_rook_moves,
    get_rook_rays,
};

pub(super) fn describe(board: &Board, square: Square) -> String {
    match (board.color_on(square), board.piece_on(square)) {
        (Some(color), Some(piece)) => format!("{color:?} {}", format!("{piece:?}").to_lowercase()),
        _ => format!("empty source square {square}"),
    }
}

pub(super) fn pieces(board: &Board, squares: BitBoard) -> String {
    squares
        .into_iter()
        .map(|sq| format!("{} on {sq}", describe(board, sq)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn ep_target(board: &Board) -> Option<Square> {
    board
        .en_passant()
        .map(|file| Square::new(file, Rank::Sixth.relative_to(board.side_to_move())))
}

/// The opponent's attack map is geometric. A pinned attacker still controls
/// a king destination. Remove captured enemies even if our piece replaces them.
fn attackers(board: &Board, king: Square, occupied: BitBoard, captured: BitBoard) -> BitBoard {
    let side = board.side_to_move();
    let enemy = board.colors(!side) - captured;
    let queens = board.pieces(Piece::Queen);
    enemy
        & ((get_rook_moves(king, occupied) & (board.pieces(Piece::Rook) | queens))
            | (get_bishop_moves(king, occupied) & (board.pieces(Piece::Bishop) | queens))
            | (get_knight_moves(king) & board.pieces(Piece::Knight))
            | (get_king_moves(king) & board.pieces(Piece::King))
            | (get_pawn_attacks(king, side) & board.pieces(Piece::Pawn)))
}

pub(super) fn pinner(board: &Board, from: Square) -> Option<Square> {
    if !board.pinned().has(from) || board.color_on(from) != Some(board.side_to_move()) {
        return None;
    }
    let king = board.king(board.side_to_move());
    let exposed = attackers(
        board,
        king,
        board.occupied() - from.bitboard(),
        BitBoard::EMPTY,
    );
    (exposed - board.checkers()).next_square()
}

pub(super) struct Castle {
    pub flank: &'static str,
    pub rook: Square,
    pub transit: Square,
    pub right: bool,
}

/// Only standard king-to-c/g notation denotes castling here.
pub(super) fn castle(board: &Board, mv: Move) -> Option<Castle> {
    let side = board.side_to_move();
    let home = Rank::First.relative_to(side);
    if mv.from != Square::new(File::E, home) || board.king(side) != mv.from || mv.to.rank() != home
    {
        return None;
    }
    let rights = board.castle_rights(side);
    let (flank, rook, transit, right) = match mv.to.file() {
        File::G => ("kingside", File::H, File::F, rights.short.is_some()),
        File::C => ("queenside", File::A, File::D, rights.long.is_some()),
        _ => return None,
    };
    Some(Castle {
        flank,
        rook: Square::new(rook, home),
        transit: Square::new(transit, home),
        right,
    })
}

pub(super) struct Violation {
    pub kind: &'static str,
    pub fact: String,
    pub inspect: &'static str,
}

fn violation(kind: &'static str, fact: String, inspect: &'static str) -> Option<Violation> {
    Some(Violation {
        kind,
        fact,
        inspect,
    })
}

fn illegal_castle(board: &Board, mv: Move, c: Castle) -> Option<Violation> {
    let mut reasons = Vec::new();
    if !c.right {
        reasons.push(format!("the FEN grants no {} castling right", c.flank));
    }
    let has_rook = board
        .colored_pieces(board.side_to_move(), Piece::Rook)
        .has(c.rook);
    if !has_rook {
        reasons.push(format!("no friendly rook on {}", c.rook));
    }
    let blockers = get_between_rays(mv.from, c.rook) & board.occupied();
    if !blockers.is_empty() {
        reasons.push(format!(
            "the path is occupied by {}",
            pieces(board, blockers)
        ));
    }
    if !board.checkers().is_empty() {
        reasons.push(format!(
            "the king starts in check from {}",
            pieces(board, board.checkers())
        ));
    }
    if has_rook && blockers.is_empty() {
        let vacated = board.occupied() - mv.from.bitboard();
        let castled = (vacated - c.rook.bitboard()) | c.transit.bitboard();
        for (sq, occupancy) in [(c.transit, vacated), (mv.to, castled)] {
            let threats = attackers(board, sq, occupancy, BitBoard::EMPTY);
            if !threats.is_empty() {
                reasons.push(format!("{sq} is attacked by {}", pieces(board, threats)));
            }
        }
    }
    if reasons.is_empty() {
        return None;
    }
    violation(
        "illegal castling",
        format!("Cannot castle {} because {}.", c.flank, reasons.join(", ")),
        "Inspect castling rights, occupancy between king and rook, and king safety on all three squares.",
    )
}

/// Check movement, path and resulting king safety in that order. A structural
/// violation suffices. Do not speculate about attacks after an impossible move.
pub(super) fn violation_for(board: &Board, mv: Move) -> Option<Violation> {
    let side = board.side_to_move();
    let from = mv.from;
    let to = mv.to;
    let Some(piece) = board.piece_on(from) else {
        return violation(
            "empty origin",
            format!("There is no piece on {from}."),
            "Inspect square encoding and stale piece lists.",
        );
    };
    if board.color_on(from) != Some(side) {
        return violation(
            "wrong colour",
            format!(
                "It is {side:?}'s turn, but {from} holds a {}.",
                describe(board, from)
            ),
            "Inspect side-to-move selection and piece ownership.",
        );
    }
    if from == to {
        return violation(
            "same square",
            format!("The source and destination are both {from}."),
            "Inspect move packing and UCI conversion.",
        );
    }
    let promote = piece == Piece::Pawn && to.rank() == Rank::Eighth.relative_to(side);
    if promote != mv.promotion.is_some() {
        let fact = if promote {
            "A pawn reaching its last rank must promote to q, r, b or n."
        } else {
            "Only a pawn reaching its last rank can promote."
        };
        return violation(
            "promotion encoding",
            fact.into(),
            "Inspect promotion flags and the UCI suffix.",
        );
    }
    if let Some(c) = castle(board, mv) {
        return illegal_castle(board, mv, c);
    }
    if board.color_on(to) == Some(side) {
        return violation(
            "friendly destination",
            format!("{to} is occupied by a friendly {}.", describe(board, to)),
            "Inspect friendly occupancy and move encoding.",
        );
    }
    if board.piece_on(to) == Some(Piece::King) {
        return violation(
            "king capture",
            format!("The opposing king occupies {to}. Kings cannot be captured."),
            "Inspect destination filtering.",
        );
    }

    let mut captured = to.bitboard() & board.occupied();
    let mut en_passant = false;
    let geometry = match piece {
        Piece::Bishop => get_bishop_rays(from).has(to),
        Piece::Rook => get_rook_rays(from).has(to),
        Piece::Queen => (get_bishop_rays(from) | get_rook_rays(from)).has(to),
        Piece::Knight => get_knight_moves(from).has(to),
        Piece::King => get_king_moves(from).has(to),
        Piece::Pawn => {
            let advance = to.rank().relative_to(side) as i8 - from.rank().relative_to(side) as i8;
            if from.file() == to.file() {
                if matches!(advance, 1 | 2) && !captured.is_empty() {
                    return violation(
                        "occupied pawn push",
                        format!(
                            "A forward pawn push cannot capture the {} on {to}.",
                            describe(board, to)
                        ),
                        "Inspect the empty-square mask for pawn pushes.",
                    );
                }
                if advance == 2 && from.rank() != Rank::Second.relative_to(side) {
                    return violation(
                        "illegal double push",
                        format!("The pawn on {from} is off its starting rank."),
                        "Inspect the starting-rank mask for double pushes.",
                    );
                }
                matches!(advance, 1 | 2)
            } else if get_pawn_attacks(from, side).has(to) {
                if captured.is_empty() {
                    if ep_target(board) != Some(to) {
                        let target = ep_target(board).map_or("none".into(), |sq| sq.to_string());
                        return violation(
                            "empty pawn capture",
                            format!(
                                "A diagonal pawn move needs a capture. {to} is empty and the en passant target is {target}."
                            ),
                            "Inspect diagonal capture masks and when the en passant target expires.",
                        );
                    }
                    captured = Square::new(to.file(), from.rank()).bitboard();
                    en_passant = true;
                }
                true
            } else {
                false
            }
        }
    };
    if !geometry {
        return violation(
            "piece movement",
            format!(
                "A {} cannot move from {from} to {to} with that displacement.",
                describe(board, from)
            ),
            "Inspect piece-specific offsets, pawn direction, board edges and square encoding.",
        );
    }
    let blockers = get_between_rays(from, to) & board.occupied();
    if !blockers.is_empty() {
        return violation(
            "blocked path",
            format!(
                "The path from {from} to {to} crosses {}.",
                pieces(board, blockers)
            ),
            if piece == Piece::Pawn {
                "Inspect the intermediate square on double pushes."
            } else {
                "Inspect sliding rays and truncation at the first occupied square."
            },
        );
    }

    let king = if piece == Piece::King {
        to
    } else {
        board.king(side)
    };
    let occupied = (board.occupied() - from.bitboard() - captured) | to.bitboard();
    let threats = attackers(board, king, occupied, captured);
    if threats.is_empty() {
        return None;
    }
    let (kind, inspect) = if piece == Piece::King {
        (
            "king moves into attack",
            "Inspect enemy attacks with the original king square vacated and any captured piece removed.",
        )
    } else if en_passant {
        (
            "unsafe en passant",
            "Inspect king safety after both pawns leave their original squares.",
        )
    } else if board.checkers().len() > 1 {
        (
            "unresolved double check",
            "Inspect double-check handling. Only king moves can evade both checks.",
        )
    } else if !(threats & board.checkers()).is_empty() {
        (
            "unresolved check",
            "Inspect the permitted replies to check, including captures and blocks.",
        )
    } else {
        (
            "exposed king",
            "Inspect absolute pins and whether the move leaves the blocking line.",
        )
    };
    let removal = if en_passant {
        format!(" and removing {}", pieces(board, captured))
    } else {
        String::new()
    };
    violation(
        kind,
        format!(
            "After {from} to {to}{removal}, the king on {king} would be attacked by {}.",
            pieces(board, threats)
        ),
        inspect,
    )
}
