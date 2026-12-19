//! Internal reference divide for standard chess.
use std::time::{Duration, Instant};

use cozy_chess::{Board, Move, util::display_uci_move};

use crate::divide::{Divide, QueryError};

/// Count every legal root move, including those with no descendants.
pub fn divide(board: &Board, depth: u8, timeout: Duration) -> Result<Divide, QueryError> {
    let remaining = depth.checked_sub(1).ok_or("A divide needs depth >= 1")?;
    let search = Search {
        started: Instant::now(),
        timeout,
    };
    search.check_time()?;
    let mut rows = Divide::new();
    let mut root = Vec::new();
    collect_moves(board, &mut root);
    let mut buffers = vec![Vec::new(); usize::from(remaining)];
    for mv in root {
        let mut child = board.clone();
        child.play_unchecked(mv);
        let count = search.count(&child, &mut buffers)?;
        // Internally cozy-chess encodes castling as the king capturing its rook.
        rows.insert(display_uci_move(board, mv).to_string(), count);
    }
    search.check_time()?;
    Ok(rows)
}

struct Search {
    started: Instant,
    timeout: Duration,
}

impl Search {
    fn check_time(&self) -> Result<(), QueryError> {
        if self.started.elapsed() >= self.timeout {
            return Err(QueryError::Timeout(format!(
                "Internal perft timed out after {:?}. Increase --timeout or reduce --depth.",
                self.timeout
            )));
        }
        Ok(())
    }

    // One reusable move list per remaining ply. Finish generating moves before
    // recursing so the generator's stack frames don't accumulate at high depth.
    fn count(&self, board: &Board, buffers: &mut [Vec<Move>]) -> Result<u64, QueryError> {
        let Some((moves, rest)) = buffers.split_first_mut() else {
            return Ok(1);
        };
        let mut nodes = 0_u64;
        if rest.is_empty() {
            // Count the last ply in bulk, including all four promotion choices.
            board.generate_moves(|moves| {
                nodes += moves.len() as u64;
                false
            });
            return Ok(nodes);
        }

        // Keep clock reads out of the two busiest levels of the tree.
        if rest.len() >= 2 {
            self.check_time()?;
        }
        collect_moves(board, moves);
        for &mv in moves.iter() {
            let mut child = board.clone();
            child.play_unchecked(mv);
            nodes = nodes
                .checked_add(self.count(&child, rest)?)
                .ok_or("Internal perft count exceeds 64 bits")?;
        }
        Ok(nodes)
    }
}

fn collect_moves(board: &Board, moves: &mut Vec<Move>) {
    moves.clear();
    board.generate_moves(|group| {
        moves.extend(group);
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::total;

    fn rows(fen: &str, depth: u8) -> Divide {
        divide(&fen.parse().unwrap(), depth, Duration::from_secs(30)).unwrap()
    }

    #[test]
    fn startpos_counts_and_depth_five_branches() {
        let board = Board::default();
        for (depth, expected) in [(1, 20), (2, 400), (3, 8902), (4, 197_281), (5, 4_865_609)] {
            let result = divide(&board, depth, Duration::from_secs(30)).unwrap();
            assert_eq!(result.len(), 20);
            assert_eq!(total(&result), expected, "depth {depth}");
            if depth == 5 {
                assert_eq!(result["e2e4"], 405_385);
                assert_eq!(result["a2a3"], 181_046);
            }
        }
    }

    #[test]
    fn special_moves_use_standard_uci_keys() {
        let castles = rows("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1", 1);
        assert_eq!(castles["e1g1"], 1);
        assert_eq!(castles["e1c1"], 1);
        assert!(!castles.contains_key("e1h1"));
        let promotions = rows("7k/P7/8/8/8/8/8/7K w - - 0 1", 1);
        for mv in ["a7a8q", "a7a8r", "a7a8b", "a7a8n"] {
            assert_eq!(promotions[mv], 1);
        }
        let ep = rows("7k/8/8/3pP3/8/8/8/7K w - d6 0 2", 3);
        assert!(ep.contains_key("e5d6"));
        assert_eq!(total(&ep), 112);
    }

    #[test]
    fn terminal_positions_and_zero_node_branches() {
        for fen in [
            "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1",
            "7k/6Q1/6K1/8/8/8/8/8 b - - 1 1",
        ] {
            assert!(rows(fen, 2).is_empty());
        }
        let fen = "7k/5Q2/6K1/8/8/8/8/8 w - - 0 1";
        assert_eq!(rows(fen, 1)["f7g7"], 1);
        assert_eq!(rows(fen, 2)["f7g7"], 0);
    }

    #[test]
    fn timeout_never_returns_a_partial_divide() {
        let error = divide(&Board::default(), 10, Duration::ZERO).unwrap_err();
        assert!(matches!(error, QueryError::Timeout(_)));
    }
}
