//! Whole-divide signatures. Require exact agreement with a pattern and
//! describe the observation separately from possible implementation causes.
use std::io::Write;

use cozy_chess::Move;

use super::evidence::Evidence;
use crate::AppResult;

pub(super) fn report(evidence: &Evidence<'_>, out: &mut impl Write) -> AppResult<()> {
    let expected = evidence.reference;
    let actual = evidence.engine;
    if expected.len() < 2 || expected.len() != actual.len() || expected == actual {
        return Ok(());
    }
    if expected.keys().ne(actual.keys()) {
        let moves = expected
            .iter()
            .map(|(key, count)| key.parse::<Move>().map(|mv| (mv, count)))
            .collect::<Result<Vec<_>, _>>()?;
        for mapping in [
            Mapping::Reverse,
            Mapping::Ranks,
            Mapping::Files,
            Mapping::Rotate,
        ] {
            if moves
                .iter()
                .all(|&(mv, count)| actual.get(&mapping.apply(mv).to_string()) == Some(count))
            {
                writeln!(
                    out,
                    "Every reference move and count matches after {}. Check square indexing, side-to-move handling and UCI conversion.",
                    mapping.description()
                )?;
            }
        }
        return Ok(());
    }

    let mut reference: Vec<_> = expected.values().copied().collect();
    let mut engine: Vec<_> = actual.values().copied().collect();
    let delta = i128::from(engine[0]) - i128::from(reference[0]);
    if evidence.depth > 1 && engine.iter().all(|&n| n == 1) {
        writeln!(
            out,
            "Every legal move has exactly one node. This is the depth-1 divide. Check the requested depth and the recursion stop condition."
        )?;
    } else if engine.iter().all(|&n| n == 0) {
        writeln!(
            out,
            "Every legal move is listed with zero nodes. Check accumulator initialisation, leaf returns and formatting of counts."
        )?;
    } else if delta.abs() == 1
        && engine
            .iter()
            .zip(&reference)
            .all(|(&a, &b)| i128::from(a) - i128::from(b) == delta)
    {
        writeln!(
            out,
            "Every legal branch differs by {delta:+} node. Check whether the branch root is counted and where the per-move counter is reset."
        )?;
    }
    reference.sort_unstable();
    engine.sort_unstable();
    if reference == engine {
        writeln!(
            out,
            "The complete set of counts, including repetitions, is correct but assigned to different move keys. Check move/count indexing, sorting and formatting. Offsetting search errors can also produce this pattern."
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Mapping {
    Reverse,
    Ranks,
    Files,
    Rotate,
}

impl Mapping {
    fn apply(self, mut mv: Move) -> Move {
        match self {
            Self::Reverse => std::mem::swap(&mut mv.from, &mut mv.to),
            Self::Ranks => {
                mv.from = mv.from.flip_rank();
                mv.to = mv.to.flip_rank();
            }
            Self::Files => {
                mv.from = mv.from.flip_file();
                mv.to = mv.to.flip_file();
            }
            Self::Rotate => return Self::Ranks.apply(Self::Files.apply(mv)),
        }
        mv
    }

    fn description(self) -> &'static str {
        match self {
            Self::Reverse => "swapping source and destination",
            Self::Ranks => "mirroring ranks",
            Self::Files => "mirroring files",
            Self::Rotate => "rotating the board 180 degrees",
        }
    }
}
