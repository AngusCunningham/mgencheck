use std::collections::BTreeMap;

use cozy_chess::{Board, Move, Piece, Rank};

pub type Divide = BTreeMap<String, u64>;
/// Successful queries return the reference first, then the tested engine.
pub type QueryResult = Result<(Divide, Divide), QueryError>;

/// Only a deadline may be skipped during random testing. A malformed
/// response or failed reference check always stops the run.
#[derive(Debug)]
pub enum QueryError {
    Timeout(String),
    Failure(String),
}

impl QueryError {
    pub fn context(self, context: impl std::fmt::Display) -> Self {
        let message = format!("{context}: {self}");
        match self {
            Self::Timeout(_) => Self::Timeout(message),
            Self::Failure(_) => Self::Failure(message),
        }
    }
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout(message) | Self::Failure(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for QueryError {}

impl From<String> for QueryError {
    fn from(message: String) -> Self {
        Self::Failure(message)
    }
}

impl From<&str> for QueryError {
    fn from(message: &str) -> Self {
        Self::Failure(message.into())
    }
}

pub fn total(divide: &Divide) -> u128 {
    divide.values().map(|&n| u128::from(n)).sum()
}

/// Some engines wrap divide rows, totals and errors in "info string".
/// Keep the payload intact while allowing tabs and repeated spaces in the prefix.
pub fn payload(line: &str) -> &str {
    let line = line.trim();
    let Some(("info", rest)) = line.split_once(char::is_whitespace) else {
        return line;
    };
    match rest.trim_start().split_once(char::is_whitespace) {
        Some(("string", text)) => text.trim_start(),
        _ => line,
    }
}

fn looks_like_move(text: &str) -> bool {
    // A printed board can also begin with a letter, digit and letter.
    if text
        .split_whitespace()
        .next()
        .is_some_and(|s| s.split('/').count() == 8)
    {
        return false;
    }
    // Also catch typos like i2e4 and a9a8 instead of dropping those rows.
    text == "0000"
        || matches!(text.as_bytes(), [file, rank, dest, ..]
        if file.is_ascii_alphabetic() && rank.is_ascii_digit() && dest.is_ascii_alphabetic())
}

pub fn is_move_row(line: &str) -> bool {
    payload(line)
        .split_once(':')
        .is_some_and(|(key, _)| looks_like_move(key.trim()))
}

/// Accumulate one divide without assuming which side of readyok its rows arrive on.
#[derive(Default)]
pub struct DivideOutput {
    moves: Divide,
    reported: Option<u128>,
    bestmove: bool,
}

impl DivideOutput {
    pub fn has_rows(&self) -> bool {
        !self.moves.is_empty()
    }

    pub fn finished(&self) -> bool {
        self.reported.is_some() || self.bestmove
    }

    /// True for every move row, even when two rows have the same key.
    pub fn push(&mut self, line: &str, board: &Board) -> Result<bool, String> {
        let line = line.trim();
        if line.split_whitespace().next() == Some("bestmove") {
            self.bestmove = true;
            return Ok(false);
        }
        let line = payload(line);
        let Some((key, value)) = line.split_once(':') else {
            if looks_like_move(line) {
                return Err(format!("Expected a 'move: count' row, got '{line}'"));
            }
            return Ok(false);
        };
        let key = key.trim();
        if ["nodes searched", "total moves", "total nodes"]
            .iter()
            .any(|label| key.eq_ignore_ascii_case(label))
        {
            let nodes = value
                .trim()
                .parse::<u128>()
                .map_err(|_| format!("Invalid node total in '{line}'"))?;
            if self
                .reported
                .replace(nodes)
                .is_some_and(|previous| previous != nodes)
            {
                return Err(format!(
                    "Conflicting node totals in engine output: '{line}'"
                ));
            }
            return Ok(false);
        }
        if !looks_like_move(key) {
            return Ok(false);
        }
        if self.finished() {
            return Err(format!("Move row after the final perft marker: '{line}'"));
        }
        // Move::from_str accepts trailing characters, so check the round trip.
        let mv = key
            .parse::<Move>()
            .map_err(|_| format!("Invalid UCI move in '{line}'"))?;
        if mv.to_string() != key {
            return Err(format!("Invalid UCI move in '{line}'"));
        }
        let count = value
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Invalid count in '{line}'"))?;
        if let Some(previous) = self.moves.get_mut(key) {
            // An unsuffixed promotion is never a legal reference key. Preserve
            // its combined weight as an unexpected row, without guessing how
            // it maps to the four promotion choices. All other duplicates fail.
            if unsuffixed_promotion(board, mv) {
                *previous = previous
                    .checked_add(count)
                    .ok_or_else(|| format!("Combined count exceeds 64 bits for '{key}'"))?;
                return Ok(true);
            }
            return Err(format!("Duplicate move '{key}'"));
        }
        self.moves.insert(key.to_owned(), count);
        Ok(true)
    }

    pub fn finish(self) -> Result<Divide, String> {
        if let Some(nodes) = self.reported {
            let sum = total(&self.moves);
            if sum != nodes {
                return Err(format!(
                    "Divide rows sum to {sum}, but the engine reported {nodes} nodes"
                ));
            }
        } else if self.moves.is_empty() {
            // Even bestmove alone cannot prove this was a valid zero-node divide.
            return Err("No divide rows or explicit zero total".into());
        }
        Ok(self.moves)
    }
}

pub fn unsuffixed_promotion(board: &Board, mv: Move) -> bool {
    let side = board.side_to_move();
    board.colored_pieces(side, Piece::Pawn).has(mv.from)
        && mv.from.rank() == Rank::Seventh.relative_to(side)
        && mv.to.rank() == Rank::Eighth.relative_to(side)
        && (mv.from.file() as u8).abs_diff(mv.to.file() as u8) <= 1
        && mv.promotion.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Divide, String> {
        let mut output = DivideOutput::default();
        for line in text.lines() {
            output.push(line, &Board::default())?;
        }
        output.finish()
    }

    #[test]
    fn keeps_ambiguous_promotion_counts_under_an_illegal_key() {
        let board = "7k/P7/8/8/8/8/8/7K w - - 0 1".parse().unwrap();
        let mut output = DivideOutput::default();
        for line in [
            "a7a8: 2",
            "a7a8: 3",
            "a7a8: 5",
            "a7a8: 1",
            "Total nodes: 11",
        ] {
            assert_eq!(output.push(line, &board).unwrap(), line.starts_with("a7a8"));
        }
        let rows = output.finish().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["a7a8"], 11);
    }

    #[test]
    fn handles_promotions_large_counts_and_noise() {
        let result =
            parse("info depth 2\n a7a8n: 65536 \ne2e4: 5000000000\nNodes searched: 5000065536")
                .unwrap();
        assert_eq!(result["a7a8n"], 65536);
        assert_eq!(result["e2e4"], 5_000_000_000);
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn distinguishes_empty_from_unsupported() {
        assert_eq!(
            parse("0 moves found\nTotal moves: 0\nEP captures: 0"),
            Ok(Divide::new())
        );
        assert_eq!(parse("Nodes searched: 0"), Ok(Divide::new()));
        assert!(parse("unknown command").is_err());
    }

    #[test]
    fn parses_spaced_wrappers_and_ignores_printed_boards() {
        let rows = parse("info string r1bqkbnr/pppppppp/2n5/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 1 2\ninfo  string\te2e4: 20\ninfo\tstring Total nodes: 20").unwrap();
        assert_eq!(rows["e2e4"], 20);
    }

    #[test]
    fn rejects_broken_results() {
        for bad in [
            "a7a8k: 1",
            "e2e4: 20\n0000: 1",
            "Nodes searched: 1\ne2e4: 1",
            "e2e4: 20\nbestmove 0000\nd2d4: 20",
            "i2e4: 1",
            "e2e4 1",
            "e2e4: 1\nTotal moves: 2\nNodes searched: 1",
            "a2a4: nope",
            "a2a3: 1\na2a3: 2",
            "e2e4: 1\nNodes searched: 2",
            "a2a3: 18446744073709551616",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
