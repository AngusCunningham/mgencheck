//! Generate reachable positions and retain the moves for nearby-line probes.
use cozy_chess::{Board, GameStatus, Piece, util::display_uci_move};
use fastrand::Rng;

use crate::position::{Position, captured_square};

const MAX_GAMES: usize = 64;
const MAX_PLIES: u32 = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Opening,
    Middlegame,
    Endgame,
}

pub const PHASES: [Phase; 3] = [Phase::Opening, Phase::Middlegame, Phase::Endgame];

pub struct Sample {
    pub position: Position,
    pub moves: String,
}

pub fn random_position() -> Result<Position, String> {
    let mut rng = Rng::new();
    let phase = PHASES[rng.usize(..PHASES.len())];
    Ok(generate(phase, &mut rng)?.position)
}

pub fn generate(phase: Phase, rng: &mut Rng) -> Result<Sample, String> {
    // Discard games that finish early or miss the chosen material window.
    (0..MAX_GAMES)
        .find_map(|_| play(phase, rng))
        .ok_or_else(|| {
            format!("Could not generate a playable {phase:?} position in {MAX_GAMES} games")
        })
}

fn third_occurrence(board: &Board, history: &[Board]) -> bool {
    // A legal en passant capture can distinguish otherwise identical boards.
    history
        .iter()
        .filter(|prior| board.same_position(prior))
        .nth(1)
        .is_some()
}

fn play(phase: Phase, rng: &mut Rng) -> Option<Sample> {
    // Sample early games at a chosen ply. For endgames stop as soon as
    // exchanges have reduced the board to the chosen material count.
    let (last_ply, material) = match phase {
        Phase::Opening => (rng.u32(3..=16), 28..=32),
        Phase::Middlegame => (rng.u32(24..=56), 15..=27),
        Phase::Endgame => {
            let target = rng.u32(5..=12);
            (MAX_PLIES, target..=target)
        }
    };
    let mut board = Board::default();
    let mut history = Vec::new();
    let mut line = String::new();
    let mut moves = Vec::new();
    let mut captures = Vec::new();
    for ply in 0..=last_ply {
        // A pawn move or capture makes every earlier position unreachable.
        if board.halfmove_clock() == 0 {
            history.clear();
        }
        if board.status() != GameStatus::Ongoing
            || (board.pieces(Piece::Pawn) | board.pieces(Piece::Rook) | board.pieces(Piece::Queen))
                .is_empty()
            || third_occurrence(&board, &history)
        {
            return None;
        }
        let in_range = material.contains(&board.occupied().len());
        if ply == last_ply || (phase == Phase::Endgame && in_range) {
            return in_range.then(|| Sample {
                position: board.into(),
                moves: line,
            });
        }
        history.push(board.clone());

        moves.clear();
        captures.clear();
        let prefer_capture = match phase {
            Phase::Opening => false,
            Phase::Middlegame => rng.u8(0..4) == 0,
            Phase::Endgame => rng.bool(),
        };
        board.generate_moves(|group| {
            for mv in group {
                moves.push(mv);
                if prefer_capture && captured_square(&board, mv).is_some() {
                    captures.push(mv);
                }
            }
            false
        });
        let pool = if captures.is_empty() {
            &moves
        } else {
            &captures
        };
        let mv = *rng.choice(pool)?;
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&display_uci_move(&board, mv).to_string());
        board.play_unchecked(mv);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn repetition_depends_on_legal_en_passant_rights() {
        let ep: Board = "7k/8/8/3pP3/8/8/8/7K w - d6 0 2".parse().unwrap();
        let expired: Board = "7k/8/8/3pP3/8/8/8/7K w - - 4 4".parse().unwrap();
        let history = [ep.clone(), expired.clone()];
        assert!(!third_occurrence(&expired, &history));
        assert!(third_occurrence(
            &expired,
            &[expired.clone(), expired.clone()]
        ));
        assert_eq!(
            captured_square(&ep, "e5d6".parse().unwrap()),
            Some(cozy_chess::Square::D5)
        );
    }

    #[test]
    fn every_phase_replays_from_start_and_has_legal_continuations() {
        let mut rng = Rng::with_seed(47);
        for phase in PHASES {
            let mut sides = HashSet::new();
            let mut positions = HashSet::new();
            let samples = if cfg!(debug_assertions) { 48 } else { 512 };
            for _ in 0..samples {
                let sample = generate(phase, &mut rng).unwrap();
                let mut replay = Position::default();
                let plies = sample.moves.split_whitespace().count();
                assert!(match phase {
                    Phase::Opening => (3..=16).contains(&plies),
                    Phase::Middlegame => (24..=56).contains(&plies),
                    Phase::Endgame => plies <= MAX_PLIES as usize,
                });
                for mv in sample.moves.split_whitespace() {
                    assert_eq!(replay.board().status(), GameStatus::Ongoing);
                    replay = replay.after(mv).unwrap();
                }
                assert_eq!(replay.to_string(), sample.position.to_string());
                let fen = sample.position.to_string();
                let reloaded = fen.parse::<Position>().unwrap();
                assert_eq!(fen, reloaded.to_string());
                let board = sample.position.board();
                assert!(board.same_position(reloaded.board()));
                assert_eq!(board.status(), GameStatus::Ongoing);
                let pieces = board.occupied().len();
                assert!(match phase {
                    Phase::Opening => pieces >= 28,
                    Phase::Middlegame => (15..=27).contains(&pieces),
                    Phase::Endgame => (5..=12).contains(&pieces),
                });
                sides.insert(board.side_to_move());
                positions.insert(board.hash());
            }
            assert_eq!(sides.len(), 2);
            assert!(positions.len() >= 45);
        }
    }
}
