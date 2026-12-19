//! Accounting for all visited divides, excluding the independent follow-up checks.
use std::collections::BTreeMap;
use std::io::{self, Write};

use cozy_chess::Move;

use super::evidence::{Evidence, move_class};
use super::rules::{describe, violation_for};
use crate::AppResult;

#[derive(Default)]
pub(super) struct Summary {
    visits: usize,
    pub reload_changes: usize,
    direct_missing: usize,
    direct_extra: usize,
    wrong_counts: usize,
    balance: Balance,
    // Group opportunities and omissions together. Repeated positions in
    // different paths count as separate observations, never independent bugs.
    classes: BTreeMap<String, (usize, usize)>,
    moves: BTreeMap<String, (usize, usize)>,
    unexpected: BTreeMap<&'static str, usize>,
}

/// A parent's row is replaced by its child divide when traced. Any change
/// between those two measurements must be retained to reconcile the root.
#[derive(Default)]
struct Balance {
    root: i128,
    direct: i128,
    depth_one: i128,
    reload: i128,
    pending: usize,
}

impl Summary {
    pub fn follow(&mut self, parent: u64, reloaded: u128) -> AppResult<()> {
        self.balance.pending -= 1;
        self.balance.reload += i128::from(parent) - i128::try_from(reloaded)?;
        Ok(())
    }

    pub fn observe(&mut self, evidence: &Evidence<'_>) -> AppResult<()> {
        self.visits += 1;
        let board = evidence.position.board();
        for (uci, count) in evidence.reference {
            let mv = uci.parse::<Move>()?;
            let piece = describe(board, mv.from);
            let class = format!("{piece} / {}", move_class(board, mv));
            let actual = evidence.engine.get(uci);
            let delta = i128::from(actual.copied().unwrap_or(0)) - i128::from(*count);
            if self.visits == 1 {
                self.balance.root += delta;
            }
            if actual.is_none() {
                self.direct_missing += 1;
                self.balance.direct += delta;
            } else if delta != 0 {
                self.wrong_counts += 1;
                if evidence.depth == 1 {
                    self.balance.depth_one += delta;
                } else {
                    self.balance.pending += 1;
                }
            }
            for (missing, legal) in [
                self.classes.entry(class).or_default(),
                self.moves.entry(format!("{piece} {uci}")).or_default(),
            ] {
                *legal += 1;
                *missing += usize::from(actual.is_none());
            }
        }
        for (uci, count) in evidence.engine {
            if !evidence.reference.contains_key(uci) {
                self.direct_extra += 1;
                if let Some(problem) = violation_for(board, uci.parse()?) {
                    *self.unexpected.entry(problem.kind).or_default() += 1;
                }
                self.balance.direct += i128::from(*count);
                if self.visits == 1 {
                    self.balance.root += i128::from(*count);
                }
            }
        }
        Ok(())
    }

    pub fn report(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "\nTrace summary | divides {} | missing rows {} | unexpected rows {} | differing counts {} | changed totals on reload {}",
            self.visits,
            self.direct_missing,
            self.direct_extra,
            self.wrong_counts,
            self.reload_changes
        )?;
        let Balance {
            root,
            direct,
            depth_one,
            reload,
            pending,
        } = self.balance;
        let remaining = root - direct - depth_one - reload;
        debug_assert!(pending > 0 || remaining == 0);
        writeln!(
            out,
            "Root node difference {root} | missing and unexpected rows {direct} | depth-1 count errors {depth_one} | parent minus reload {reload} | untraced branches {remaining} ({pending} pending)"
        )?;
        for (class, (missing, legal)) in &self.classes {
            if *missing > 0 {
                writeln!(out, "  {class}: {missing}/{legal} legal rows omitted.")?;
            }
        }
        for (mv, (missing, legal)) in &self.moves {
            if *missing > 0 && *legal > 1 {
                writeln!(
                    out,
                    "  {mv}: omitted in {missing}/{legal} divides where legal."
                )?;
            }
        }
        for (kind, n) in &self.unexpected {
            writeln!(out, "  {kind}: {n}")?;
        }
        writeln!(
            out,
            "Rows along the same line may reflect one discrepancy. These observations do not establish a specific code defect."
        )
    }
}
