//! Optional measurements stay separate from the original trace and its totals.
use std::collections::BTreeSet;
use std::io::Write;

use super::evidence::Evidence;
use crate::{
    AppResult,
    divide::{Divide, QueryResult},
    position::Position,
};

pub(super) fn differences<'a>(a: &'a Divide, b: &'a Divide) -> BTreeSet<&'a str> {
    a.keys()
        .chain(b.keys())
        .filter(|mv| a.get(*mv) != b.get(*mv))
        .map(String::as_str)
        .collect()
}

pub(super) fn value(map: &Divide, mv: &str) -> String {
    map.get(mv).map_or_else(|| "absent".into(), u64::to_string)
}

pub(super) fn listing(
    out: &mut impl Write,
    original: &Evidence<'_>,
    shallow: &Divide,
) -> AppResult<()> {
    for mv in differences(original.reference, original.engine) {
        if original.reference.contains_key(mv) != original.engine.contains_key(mv) {
            let listed = if shallow.contains_key(mv) {
                "present"
            } else {
                "absent"
            };
            writeln!(
                out,
                "Depth 1 probe: {mv} is {listed} in the engine's move list."
            )?;
        }
    }
    Ok(())
}

pub(crate) fn report_depth_match(out: &mut impl Write, depth: u8) -> std::io::Result<()> {
    writeln!(
        out,
        "The original engine divide exactly matches the reference at depth {depth}. Check depth parsing and recursion limits."
    )
}

pub(super) fn first_difference(
    out: &mut impl Write,
    root: &Evidence<'_>,
    query: &mut impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<()> {
    // A mismatch at one depth can disappear at another. Search in order.
    for depth in 1..root.depth {
        let (reference, engine) = query(root.position, depth).map_err(|e| {
            e.context(format_args!(
                "Depth {depth} probe of {} failed",
                root.position
            ))
        })?;
        if depth == 1 {
            listing(out, root, &engine)?;
        }
        if !reference.is_empty() && root.engine == &reference {
            report_depth_match(out, depth)?;
        }
        if reference != engine {
            writeln!(out, "First observed root difference at depth {depth}.")?;
            for mv in differences(&reference, &engine) {
                writeln!(
                    out,
                    "  {mv}: reference {}, engine {}.",
                    value(&reference, mv),
                    value(&engine, mv)
                )?;
            }
            return Ok(());
        }
    }
    writeln!(
        out,
        "All lower root depths matched. First observed root difference at depth {}.",
        root.depth
    )?;
    Ok(())
}

pub(super) fn repeat(
    out: &mut impl Write,
    original: &Evidence<'_>,
    query: &mut impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    let (reference, engine) = query(original.position, original.depth).map_err(|e| {
        e.context(format_args!(
            "Repeat of {} at depth {} failed",
            original.position, original.depth
        ))
    })?;
    if &reference != original.reference {
        return Err(format!(
            "Internal reference changed on repeat for {}",
            original.position
        )
        .into());
    }
    if &engine == original.engine {
        writeln!(
            out,
            "Repeat after reload: identical counts for every move key on both runs."
        )?;
    } else {
        writeln!(
            out,
            "Repeat after reload: the engine returned different rows for the same FEN and depth."
        )?;
        for mv in differences(original.engine, &engine) {
            writeln!(
                out,
                "  {mv}: first {}, repeat {}, reference {}.",
                value(original.engine, mv),
                value(&engine, mv),
                value(&reference, mv)
            )?;
        }
        writeln!(
            out,
            "Check state reset between commands, output completeness and repeatability before attributing a move-generation defect."
        )?;
    }
    Ok(&engine == original.engine)
}
