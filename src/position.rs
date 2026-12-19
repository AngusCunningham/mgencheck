use std::fmt;
use std::str::FromStr;

use cozy_chess::{
    Board, Color, File, Move, Piece, Rank, Square, get_king_moves,
    util::{display_uci_move, parse_uci_move},
};

pub(crate) fn ep_target(board: &Board) -> Option<Square> {
    board
        .en_passant()
        .map(|file| Square::new(file, Rank::Sixth.relative_to(board.side_to_move())))
}

/// For legal moves only. En passant removes a pawn off the destination
/// square, and cozy-chess encodes castling as a move onto a friendly rook.
pub(crate) fn captured_square(board: &Board, mv: Move) -> Option<Square> {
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

/// cozy-chess caps the halfmove clock at 100 and fullmove number at 65535.
/// Preserve the FEN counters separately so replay never silently changes them.
#[derive(Clone, Debug)]
pub struct Position {
    board: Board,
    halfmove: u64,
    fullmove: u64,
}

impl Default for Position {
    fn default() -> Self {
        Board::default().into()
    }
}

impl From<Board> for Position {
    fn from(board: Board) -> Self {
        Self {
            halfmove: board.halfmove_clock().into(),
            fullmove: board.fullmove_number().into(),
            board,
        }
    }
}

impl FromStr for Position {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, String> {
        if input.trim() == "startpos" {
            return Ok(Self::default());
        }
        let fields: Vec<_> = input.split_whitespace().collect();
        let [pieces, turn, rights, ep, halfmove, fullmove] = fields.as_slice() else {
            return Err("Expected startpos or a six-field FEN".into());
        };
        if pieces.split('/').count() != 8
            || pieces.contains('0')
            || pieces
                .as_bytes()
                .windows(2)
                .any(|w| w.iter().all(u8::is_ascii_digit))
        {
            return Err("Expected eight FEN ranks with one digit per run of empty squares".into());
        }

        let board = Board::from_fen(&format!("{pieces} {turn} {rights} {ep} 0 1"), false)
            .map_err(|e| format!("Invalid FEN: {e}"))?;
        if get_king_moves(board.king(Color::White)).has(board.king(Color::Black)) {
            return Err("Invalid FEN: the kings are adjacent".into());
        }
        for color in Color::ALL {
            let rights = board.castle_rights(color);
            if (rights.short.is_some() || rights.long.is_some())
                && board.king(color).file() != File::E
            {
                return Err(format!("Invalid standard castling rights for {color:?}"));
            }
        }

        if !halfmove
            .bytes()
            .chain(fullmove.bytes())
            .all(|b| b.is_ascii_digit())
        {
            return Err("FEN move counters must contain only decimal digits".into());
        }
        let halfmove = halfmove.parse().map_err(|_| "Invalid FEN halfmove clock")?;
        let fullmove = fullmove
            .parse()
            .map_err(|_| "Invalid FEN fullmove number")?;
        if fullmove == 0 {
            return Err("The FEN fullmove number starts at 1".into());
        }
        Ok(Self {
            board,
            halfmove,
            fullmove,
        })
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fen = self.board.to_string();
        let state = fen.rsplitn(3, ' ').nth(2).ok_or(fmt::Error)?;
        write!(f, "{state} {} {}", self.halfmove, self.fullmove)
    }
}

impl Position {
    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn command(&self) -> String {
        if self.halfmove == 0 && self.fullmove == 1 && self.board == Board::default() {
            "position startpos".into()
        } else {
            format!("position fen {self}")
        }
    }

    pub fn after(&self, uci: &str) -> Result<Self, String> {
        let mv = parse_uci_move(&self.board, uci).map_err(|e| e.to_string())?;
        // The library also accepts trailing characters and king-to-rook
        // castling. Only replay the standard UCI spelling we sent the engine.
        if display_uci_move(&self.board, mv).to_string() != uci {
            return Err(format!("Invalid standard UCI move '{uci}'"));
        }
        let mut next = self.clone();
        next.board
            .try_play(mv)
            .map_err(|_| format!("Cannot replay '{uci}' from {self}"))?;
        next.halfmove = if next.board.halfmove_clock() == 0 {
            0
        } else {
            self.halfmove
                .checked_add(1)
                .ok_or("FEN halfmove clock overflow")?
        };
        if self.board.side_to_move() == Color::Black {
            next.fullmove = self
                .fullmove
                .checked_add(1)
                .ok_or("FEN fullmove number overflow")?;
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_large_clocks_and_resets_after_pawn_moves() {
        let fen = "7k/8/8/8/8/8/P7/7K b - - 100 65535";
        let position: Position = fen.parse().unwrap();
        assert_eq!(position.command(), format!("position fen {fen}"));
        let next = position.after("h8g8").unwrap();
        assert_eq!(next.to_string(), "6k1/8/8/8/8/8/P7/7K w - - 101 65536");
        let restored: Position = next.to_string().parse().unwrap();
        assert_eq!(
            restored.after("a2a4").unwrap().to_string(),
            "6k1/8/8/8/P7/8/8/7K b - a3 0 65536"
        );
    }

    #[test]
    fn replay_rejects_trailing_characters_and_internal_castle_encoding() {
        let start = Position::default();
        for mv in ["e2e4k", "e2e4p", "e2e4extra"] {
            assert!(start.after(mv).is_err(), "{mv}");
        }
        let castle: Position = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1".parse().unwrap();
        assert!(castle.after("e1h1").is_err());
        assert!(castle.after("e1g1").is_ok());
    }

    #[test]
    fn rejects_malformed_and_nonstandard_positions() {
        for fen in [
            "8/8/8/8/8/8/4k3/4K3 w - - 0 1",
            "k7/8/8/8/8/8/8/3K3R w K - 0 1",
            "7k/8/8/8/8/8/8/7K w - - 0 0",
            "7k/8/8/8/8/8/8/7K w - - +0 1",
            "7k/8/8/8/8/8/8/7K w - - 0 +1",
            "7k/44/8/8/8/8/8/7K w - - 0 1",
            "7k/8/8/8/8/8/7K w - - 0 1",
            "7k/8/8/8/8/8/8/7K w - - 0 1\nquit",
        ] {
            assert!(fen.parse::<Position>().is_err(), "{fen}");
        }
    }
}
