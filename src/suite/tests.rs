use super::*;
use crate::perft;
use std::time::Duration;

fn run(
    max_depth: u8,
    options: Options<'_>,
    out: &mut impl Write,
    query: impl FnMut(&Position, u8) -> QueryResult,
) -> AppResult<bool> {
    super::run(
        Plan {
            include_suite: true,
            random_positions: Some(0),
            max_depth,
        },
        options,
        out,
        query,
    )
}

fn options() -> Options<'static> {
    Options {
        state_checks: None,
        verbose: false,
        trace_limit: 1,
        probe: true,
        variations: true,
    }
}

#[test]
fn suite_and_random_positions_share_one_budget_and_recap() {
    let mut out = Vec::new();
    let mut calls = 0;
    let matched = super::run(
        Plan {
            include_suite: true,
            random_positions: None,
            max_depth: 1,
        },
        Options {
            trace_limit: 2,
            ..options()
        },
        &mut out,
        |pos, depth| {
            calls += 1;
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            // The first fixed and first generated boards fail, then match
            // on repeat. No variation calls are needed for unstable output.
            if calls == 1 || calls == CASES.len() + 2 {
                engine.pop_first();
            }
            assert!(calls <= CASES.len() + 3);
            Ok((rows, engine))
        },
    )
    .unwrap();
    assert!(!matched);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("1. CPW 1 / starting position at depth 1"));
    assert!(text.contains("2. Random 1 / Opening at depth 1"));
    assert!(!text.contains("Random 2"));
}

#[test]
fn random_probe_timeout_retains_the_mismatch_and_continues() {
    let mut out = Vec::new();
    let mut calls = 0;
    let matched = super::run(
        Plan {
            include_suite: false,
            random_positions: Some(2),
            max_depth: 1,
        },
        Options {
            trace_limit: 5,
            ..options()
        },
        &mut out,
        |pos, depth| {
            calls += 1;
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            match calls {
                1 => {
                    engine.pop_first();
                }
                2 => return Err(QueryError::Timeout("test deadline".into())),
                3 => {}
                _ => panic!("unexpected probe"),
            }
            Ok((rows, engine))
        },
    )
    .unwrap();
    assert!(!matched);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Random 2 / Middlegame ... matched"));
    assert!(text.contains("1. Random 1 / Opening at depth 1 | mismatch, investigation timed out"));
    assert!(text.contains("Random positions cut short by timeout: 1"));
}

#[test]
fn timeout_during_last_diagnosis_still_announces_the_limit() {
    let mut out = Vec::new();
    let mut calls = 0;
    let result = super::run(
        Plan {
            include_suite: false,
            random_positions: Some(3),
            max_depth: 1,
        },
        options(),
        &mut out,
        |pos, depth| {
            calls += 1;
            match calls {
                1 => Ok((reference(pos, depth), Divide::new())),
                2 => Err(QueryError::Timeout("repeat deadline".into())),
                _ => panic!("continued after the report limit"),
            }
        },
    );
    assert!(!result.unwrap());
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        text.matches("Run limit reached (1 diagnostic position")
            .count(),
        1,
        "{text}"
    );
    assert!(text.contains("mismatch, investigation timed out"));
    assert!(!text.contains("Random 2"));
}

#[test]
fn fatal_probe_error_keeps_previous_timeout_and_observed_mismatch() {
    let mut out = Vec::new();
    let mut calls = 0;
    let result = super::run(
        Plan {
            include_suite: false,
            random_positions: Some(3),
            max_depth: 1,
        },
        options(),
        &mut out,
        |pos, depth| {
            calls += 1;
            match calls {
                1 => Err(QueryError::Timeout("initial deadline".into())),
                2 => Ok((reference(pos, depth), Divide::new())),
                3 => Err("malformed response".into()),
                _ => panic!("continued after a fatal error"),
            }
        },
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("malformed response")
    );
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("Random positions cut short by timeout: 1"),
        "{text}"
    );
    assert!(text.contains("Random 2 / Middlegame at depth 1 | mismatch, investigation incomplete"));
    assert!(!text.contains("Run limit reached"));
}

#[test]
fn random_mode_does_not_skip_protocol_failures_that_mention_timeouts() {
    let mut calls = 0;
    let error = super::run(
        Plan {
            include_suite: false,
            random_positions: Some(2),
            max_depth: 1,
        },
        options(),
        &mut Vec::new(),
        |_, _| {
            calls += 1;
            Err("engine error: move generator timed out".into())
        },
    )
    .unwrap_err();
    assert_eq!(calls, 1);
    assert!(error.to_string().contains("move generator timed out"));
}

fn reference(position: &Position, depth: u8) -> Divide {
    perft::divide(position.board(), depth, Duration::from_secs(30)).unwrap()
}

#[test]
fn verifies_benchmarks_and_visits_each_position_before_deepening() {
    let mut calls = 0;
    let mut out = Vec::new();
    let depth = if cfg!(debug_assertions) { 3 } else { 4 };
    let passed = run(depth, options(), &mut out, |pos, d| {
        let case = &CASES[calls % CASES.len()];
        assert_eq!(d as usize, calls / CASES.len() + 1);
        assert_eq!(pos.to_string(), case.position()?.to_string());
        calls += 1;
        let rows = reference(pos, d);
        Ok((rows.clone(), rows))
    })
    .unwrap();
    assert!(passed);
    assert_eq!(calls, CASES.len() * usize::from(depth));
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains(&format!("All {calls} suite comparisons matched"))
    );
}

#[test]
fn fails_closed_on_reference_or_protocol_errors() {
    let err = run(1, options(), &mut Vec::new(), |_, _| {
        Ok((Divide::new(), Divide::new()))
    })
    .unwrap_err();
    assert!(err.to_string().contains("Reference self-check failed"));
    let err = run(1, options(), &mut Vec::new(), |_, _| Err("timeout".into())).unwrap_err();
    assert!(err.to_string().contains("starting position at depth 1"));
    assert!(err.to_string().contains("timeout"));
}

#[test]
fn keeps_the_first_mismatch_when_a_repeat_matches() {
    let mut calls = 0;
    let mut out = Vec::new();
    let matched = run(3, options(), &mut out, |pos, depth| {
        calls += 1;
        let reference = reference(pos, depth);
        let mut engine = reference.clone();
        if calls == 1 {
            engine.remove("e2e4");
            engine.insert("e2e5".into(), 1);
        }
        Ok((reference, engine))
    })
    .unwrap();
    assert!(!matched);
    assert_eq!(calls, 2);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("net 0."));
    assert!(text.contains("e2e4: first absent, repeat 1"));
    assert!(text.contains("Skipping nearby lines"));
    assert!(!text.contains("Kiwipete"));
}

#[test]
fn compares_two_legal_changes_and_reports_counterexamples() {
    for persistent in [false, true] {
        let mut out = Vec::new();
        let mut visited = Vec::new();
        let matched = run(2, options(), &mut out, |pos, depth| {
            assert_eq!(depth, 1);
            let reference = reference(pos, depth);
            let mut engine = reference.clone();
            if reference.contains_key("a3b4") && !pos.board().checkers().is_empty() {
                visited.push(pos.to_string());
                if persistent || visited.len() <= 2 {
                    engine.remove("a3b4");
                }
            }
            Ok((reference, engine))
        })
        .unwrap();
        assert!(!matched);
        assert_eq!(visited.len(), 4);
        assert_eq!(visited[0], visited[1]);
        assert_ne!(visited[2], visited[3]);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("d2d3 -> d2d4"), "{text}");
        assert!(text.contains("e7e5 -> e7e6"), "{text}");
        assert!(text.contains("divides 1 | missing rows 1"));
        if persistent {
            assert!(text.contains("a3b4 was missing in 3/3"));
            assert!(text.contains("blocks 15/15, captures of the checker 0/3"));
        } else {
            assert!(text.contains("a3b4 was missing in 1/3"));
            assert!(text.contains("blocks 15/15, captures of the checker 2/3"));
        }
    }
}

#[test]
fn traces_a_deeper_failure_without_repeating_passing_depths() {
    let mut out = Vec::new();
    let mut root_calls = Vec::new();
    let matched = run(3, options(), &mut out, |pos, depth| {
        let reference = reference(pos, depth);
        let mut engine = reference.clone();
        if pos.command() == "position startpos" {
            root_calls.push(depth);
            if depth == 2 {
                engine.insert("e2e4".into(), 19);
            }
        } else if root_calls.len() == 2 {
            assert_eq!(depth, 1);
            engine.remove("g8f6");
        }
        Ok((reference, engine))
    })
    .unwrap();
    assert!(!matched);
    assert_eq!(root_calls, [1, 2]);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("All lower depths matched"));
    assert!(text.contains("Moves played: e2e4"));
    assert!(text.contains("g8f6 was missing in 3/3"));
    assert!(text.contains("divides 2 | missing rows 1"));
}
#[test]
fn a_missing_deeper_row_is_checked_at_the_failing_depth() {
    let mut out = Vec::new();
    let mut tested = Vec::new();
    let matched = run(3, options(), &mut out, |pos, depth| {
        let reference = reference(pos, depth);
        let mut engine = reference.clone();
        if depth > 1 {
            tested.push(depth);
            engine.remove("e2e4");
        }
        Ok((reference, engine))
    })
    .unwrap();
    assert!(!matched);
    assert_eq!(tested, [2, 2, 2, 2]);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Depth 1 probe: e2e4 is present"));
    assert!(text.contains("Nearby lines at depth 2 for e2e4"));
    assert!(text.contains("e2e4 was missing in 3/3"));
}

#[test]
fn an_expired_en_passant_target_is_not_a_comparable_move() {
    let mut calls = 0;
    let mut out = Vec::new();
    let matched = diagnose::compare(
        "7k/8/8/3pP3/8/8/8/7K w - d6 0 2".parse().unwrap(),
        1,
        options(),
        &mut out,
        |pos, depth| {
            calls += 1;
            let reference = reference(pos, depth);
            let mut engine = reference.clone();
            engine.remove("e5d6");
            Ok((reference, engine))
        },
    )
    .unwrap();
    assert!(!matched);
    assert_eq!(calls, 2);
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("No comparable legal line found for e5d6")
    );
}
#[test]
fn single_fen_probes_every_report_and_stops_at_first_failing_depth() {
    let mut out = Vec::new();
    let mut roots = Vec::new();
    let matched = deepen(
        Position::default(),
        None,
        Options {
            trace_limit: 5,
            ..options()
        },
        &mut out,
        |pos, depth| {
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            if pos.command() == "position startpos" {
                roots.push(depth);
                if depth == 2 {
                    for key in ["e2e4", "d2d4"] {
                        engine.insert(key.into(), 19);
                    }
                }
            } else {
                assert_eq!(depth, 1);
                engine.remove(if pos.to_string().contains("4P3") {
                    "g8f6"
                } else {
                    "b8c6"
                });
            }
            Ok((rows, engine))
        },
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!matched);
    assert_eq!(roots, [1, 2]);
    assert_eq!(text.matches("Nearby lines at depth 1").count(), 2);
    assert_eq!(text.matches("Repeat after reload").count(), 2);
    assert!(text.contains("diagnostic positions 2"));
}

#[test]
fn a_verified_sibling_only_uses_another_slot_when_its_answer_changes() {
    for changed in [false, true] {
        let mut out = Vec::new();
        let mut e4_visits = 0;
        let matched = deepen(
            Position::default(),
            Some(2),
            Options {
                trace_limit: 5,
                ..options()
            },
            &mut out,
            |pos, depth| {
                let rows = reference(pos, depth);
                let mut engine = rows.clone();
                if depth == 2 {
                    engine.insert("e2e3".into(), 19);
                    engine.insert("e2e4".into(), 19);
                } else if pos.board().side_to_move() == cozy_chess::Color::Black {
                    let after_e4 = pos.to_string().contains("4P3");
                    e4_visits += usize::from(after_e4);
                    engine.remove(if changed && after_e4 && e4_visits > 1 {
                        "b8c6"
                    } else {
                        "g8f6"
                    });
                }
                Ok((rows, engine))
            },
        )
        .unwrap();
        assert!(!matched);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.contains("already verified"), !changed, "{text}");
        assert_eq!(
            text.matches("Repeat after reload").count(),
            if changed { 2 } else { 1 }
        );
        assert!(text.contains("untraced branches 0 (0 pending)"));
    }
}

#[test]
fn suite_carries_budget_across_depths_and_keeps_findings_on_error() {
    for fail in [false, true] {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let result = run(
            3,
            Options {
                trace_limit: 2,
                ..options()
            },
            &mut out,
            |pos, depth| {
                if pos.command() == "position startpos" {
                    assert_eq!(depth, 1);
                }
                if depth == 2 {
                    if fail {
                        return Err("engine timed out".into());
                    }
                    seen.push(pos.to_string());
                }
                let rows = reference(pos, depth);
                let mut engine = rows.clone();
                if pos.command() == "position startpos" || depth == 2 {
                    engine.pop_first();
                }
                Ok((rows, engine))
            },
        );
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("1. CPW 1 / starting position at depth 1"));
        if fail {
            assert!(result.unwrap_err().to_string().contains("timed out"));
        } else {
            assert!(!result.unwrap());
            assert!(text.contains("2. CPW 2 / Kiwipete at depth 2"));
            assert_eq!(seen.len(), 4);
            assert!(!text.contains("Depth 2 | CPW 3"));
        }
    }
}
#[test]
fn failed_sibling_preserves_completed_findings_from_the_same_position() {
    let mut out = Vec::new();
    let error = deepen(
        Position::default(),
        Some(2),
        Options {
            trace_limit: 5,
            ..options()
        },
        &mut out,
        |pos, depth| {
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            if depth == 2 {
                engine.insert("a2a3".into(), 19);
                engine.insert("h2h4".into(), 19);
            } else if pos.board().side_to_move() == cozy_chess::Color::Black {
                if pos.board().piece_on(cozy_chess::Square::H4).is_some() {
                    return Err("engine timed out".into());
                }
                engine.remove("g8f6");
            }
            Ok((rows, engine))
        },
    )
    .unwrap_err();
    let text = String::from_utf8(out).unwrap();
    assert!(error.to_string().contains("engine timed out"));
    assert!(text.contains("1. FEN at depth 2 | missing g8f6"), "{text}");
    assert!(!text.contains("All move counts match through"));
}

#[test]
fn opposite_count_errors_do_not_confirm_each_other() {
    let mut out = Vec::new();
    let matched = deepen(
        Position::default(),
        Some(1),
        options(),
        &mut out,
        |pos, depth| {
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            let count = if pos.command() == "position startpos" {
                0
            } else {
                2
            };
            engine.insert("e2e4".into(), count);
            Ok((rows, engine))
        },
    )
    .unwrap();
    assert!(!matched);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("e2e4 was undercounted in 1/3"), "{text}");
}

#[test]
fn reloaded_count_change_is_reported_even_for_a_verified_sibling() {
    let mut out = Vec::new();
    let matched = deepen(
        Position::default(),
        Some(2),
        Options {
            trace_limit: 5,
            ..options()
        },
        &mut out,
        |pos, depth| {
            let rows = reference(pos, depth);
            let mut engine = rows.clone();
            if depth == 2 {
                engine.insert("e2e3".into(), 19);
                engine.insert("e2e4".into(), 18);
            } else if pos.board().side_to_move() == cozy_chess::Color::Black {
                engine.remove("g8f6");
            }
            Ok((rows, engine))
        },
    )
    .unwrap();
    assert!(!matched);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("diagnostic positions 2"), "{text}");
    assert!(text.contains("parent count also changed on reload"));
}

#[test]
fn progressive_search_recognises_a_repeat_of_the_previous_depth() {
    let mut out = Vec::new();
    let matched = deepen(
        Position::default(),
        Some(2),
        options(),
        &mut out,
        |pos, depth| Ok((reference(pos, depth), reference(pos, 1))),
    )
    .unwrap();
    assert!(!matched);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("exactly matches the reference at depth 1"),
        "{text}"
    );
}
