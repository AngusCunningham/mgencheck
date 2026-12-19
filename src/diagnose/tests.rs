use super::*;

fn options(trace_limit: usize) -> Options<'static> {
    Options {
        state_checks: None,
        verbose: false,
        trace_limit,
        probe: false,
        variations: false,
    }
}

fn rows(moves: &[(&str, u64)]) -> Divide {
    moves.iter().map(|&(s, n)| (s.to_string(), n)).collect()
}

#[test]
fn whole_divide_signatures_require_an_exact_match() {
    let position = Position::default();
    let reference = rows(&[("a2a3", 13), ("b2b4", 17), ("g1f3", 22)]);
    let pattern = |engine: Divide| {
        let mut out = Vec::new();
        patterns::report(
            &Evidence {
                position: &position,
                depth: 3,
                reference: &reference,
                engine: &engine,
            },
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    };
    for (keys, message) in [
        (["a7a6", "b7b5", "g8f6"], "mirroring ranks"),
        (["h2h3", "g2g4", "b1c3"], "mirroring files"),
        (["h7h6", "g7g5", "b8c6"], "rotating the board"),
        (["a3a2", "b4b2", "f3g1"], "swapping source"),
    ] {
        let [a, b, c] = keys;
        assert!(pattern(rows(&[(a, 13), (b, 17), (c, 22)])).contains(message));
        assert!(pattern(rows(&[(a, 13), (b, 17), (c, 23)])).is_empty());
    }
    for (counts, message) in [
        ([17, 13, 22], "move/count indexing"),
        ([14, 18, 23], "differs by +1"),
        ([12, 16, 21], "differs by -1"),
        ([0, 0, 0], "zero nodes"),
        ([1, 1, 1], "depth-1 divide"),
    ] {
        let [a, b, c] = counts;
        assert!(pattern(rows(&[("a2a3", a), ("b2b4", b), ("g1f3", c)])).contains(message));
    }
    assert!(pattern(reference.clone()).is_empty());
    assert!(pattern(rows(&[("a2a3", 14), ("b2b4", 16), ("g1f3", 22)])).is_empty());
}

#[test]
fn make_and_undo_checklist_uses_the_actual_changed_squares_and_rights() {
    for (fen, mv, clues) in [
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 4 12",
            "e1g1",
            ["rook h1 to f1", "castling KQkq -> kq", "king square to g1"],
        ),
        (
            "7k/8/8/3pP3/8/8/8/7K w - d6 0 2",
            "e5d6",
            [
                "remove Black pawn on d5",
                "en passant d6 -> -",
                "turn w -> b",
            ],
        ),
        (
            "r3k3/1P6/8/8/8/8/8/7K w q - 0 9",
            "b7a8n",
            [
                "remove Black rook on a8",
                "replace the pawn with a Knight",
                "castling q -> -",
            ],
        ),
    ] {
        let parent: Position = fen.parse().unwrap();
        let child = parent.after(mv).unwrap();
        let detail = state::transition(&parent, mv.parse().unwrap(), &child);
        for clue in clues {
            assert!(detail.contains(clue), "{detail}");
        }
    }
}

fn report(depth: u8, queries: Vec<(Divide, Divide)>) -> (bool, String) {
    let mut output = Vec::new();
    let mut queries = queries.into_iter();
    let matches = compare(
        Position::default(),
        depth,
        options(1),
        &mut output,
        |_, _| Ok(queries.next().expect("unexpected query")),
    )
    .unwrap();
    assert!(queries.next().is_none());
    (matches, String::from_utf8(output).unwrap())
}

#[test]
fn traces_startpos_to_capture_of_checking_bishop() {
    let mut output = Vec::new();
    let matched = compare(
        Position::default(),
        5,
        options(1),
        &mut output,
        |board, depth| {
            // Keep just the branch leading to the six legal replies.
            let mv = match depth {
                5 => "a2a3",
                4 => "e7e5",
                3 => "d2d3",
                2 => "f8b4",
                1 => {
                    assert_eq!(
                        board.to_string(),
                        "rnbqk1nr/pppp1ppp/8/4p3/1b6/P2P4/1PP1PPPP/RNBQKBNR w KQkq - 1 3"
                    );
                    let engine = rows(&[
                        ("b1c3", 1),
                        ("b1d2", 1),
                        ("c1d2", 1),
                        ("c2c3", 1),
                        ("d1d2", 1),
                    ]);
                    let mut reference = engine.clone();
                    reference.insert("a3b4".into(), 1);
                    return Ok((reference, engine));
                }
                _ => panic!("invalid depth"),
            };
            Ok((rows(&[(mv, 6)]), rows(&[(mv, 5)])))
        },
    )
    .unwrap();
    let text = String::from_utf8(output).unwrap();
    assert!(!matched);
    assert!(text.contains("Moves played: a2a3 e7e5 d2d3 f8b4"));
    assert!(text.contains("Missing move a3b4 (White pawn)"));
    assert!(text.contains("Black bishop on b4 is giving check"));
    assert!(text.contains("blocks 5/5, captures of the checker 0/1"));
    assert!(text.contains("Legal: axb4 (capture of the checker)"));
    assert!(text.contains("Black has 26 legal replies"));
}

#[test]
fn prioritises_direct_differences_and_lists_every_root_mismatch() {
    let (matched, text) = report(
        3,
        vec![(
            rows(&[("a2a3", 3), ("a2a4", 1), ("g1f3", 1)]),
            rows(&[("a2a3", 2), ("a2a4", 2), ("g1g3", 1)]),
        )],
    );
    assert!(!matched);
    for expected in [
        "too few",
        "too many",
        "Missing move g1f3",
        "Unexpected move g1g3",
        "White knight",
        "2 short, 2 added, net 0",
        "Offsetting differences",
        "cannot move from g1 to g3",
    ] {
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn counts_can_disagree_without_a_missing_move() {
    let difference = (rows(&[("e2e4", 1)]), rows(&[("e2e4", 2)]));
    let (matched, text) = report(1, vec![difference.clone()]);
    assert!(!matched && text.contains("base case"));
    assert!(text.contains("depth-1 count errors 1"));
    let same = rows(&[("c7c5", 1)]);
    let (matched, text) = report(2, vec![difference, (same.clone(), same)]);
    assert!(!matched && text.contains("make/unmake"));
    assert!(text.contains("parent minus reload 1"));
    assert!(text.contains(" b KQkq e3 0 1"));
}

#[test]
fn refuses_to_blame_the_engine_if_the_reference_changes_on_reload() {
    let result = compare(
        Position::default(),
        2,
        options(1),
        &mut Vec::new(),
        |_, depth| {
            Ok(if depth == 2 {
                (rows(&[("e2e4", 2)]), rows(&[("e2e4", 1)]))
            } else {
                (rows(&[("c7c5", 1)]), rows(&[("c7c5", 1)]))
            })
        },
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Inconsistent reference")
    );
}

#[test]
fn trace_budget_counts_positions_and_visits_siblings_in_order() {
    for limit in [1, 2, usize::MAX] {
        let mut output = Vec::new();
        let mut calls = 0;
        let matched = compare(
            Position::default(),
            2,
            options(limit),
            &mut output,
            |_, depth| {
                calls += 1;
                Ok(if depth == 2 {
                    (
                        rows(&[("e2e4", 1), ("d2d4", 1), ("b1c3", 1)]),
                        rows(&[("e2e4", 0), ("d2d4", 0)]),
                    )
                } else {
                    (rows(&[("e7e5", 1)]), Divide::new())
                })
            },
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(!matched);
        assert_eq!(calls, limit.min(3));
        assert!(text.contains("Missing move b1c3"));
        assert_eq!(text.contains("Moves played: d2d4"), limit >= 2);
        assert_eq!(text.contains("Moves played: e2e4"), limit >= 3);
        assert_eq!(text.contains("Trace limit reached"), limit < 3);
        let remaining = 3 - limit.min(3);
        let net = -(remaining as i32);
        assert!(text.contains(&format!("untraced branches {net} ({remaining} pending)")));
    }
}

#[test]
fn all_traces_continue_after_a_matching_reload() {
    let mut output = Vec::new();
    let mut calls = 0;
    let matched = compare(
        Position::default(),
        3,
        options(usize::MAX),
        &mut output,
        |_, depth| {
            calls += 1;
            Ok(match (depth, calls) {
                (3, 1) => (
                    rows(&[("a2a3", 1), ("e2e4", 1)]),
                    rows(&[("a2a3", 2), ("e2e4", 2)]),
                ),
                (2, 2) => (rows(&[("b7b6", 1)]), rows(&[("b7b6", 1)])),
                (2, 3) => (rows(&[("c7c5", 1)]), rows(&[("c7c5", 2)])),
                (1, 4) => (rows(&[("g1f3", 1)]), rows(&[("g1f3", 2)])),
                _ => panic!("unexpected query"),
            })
        },
    )
    .unwrap();
    let text = String::from_utf8(output).unwrap();
    assert!(!matched);
    assert!(text.contains("make/unmake"));
    assert!(text.contains("Moves played: e2e4 c7c5"));
    assert!(text.contains("base case"));
}

#[test]
fn replays_special_moves_and_tailors_hints() {
    for (fen, uci, hint_word, expected) in [
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
            "e1g1",
            "castling",
            "r3k2r/8/8/8/8/8/8/R4RK1 b kq - 1 1",
        ),
        (
            "7k/8/8/3pP3/8/8/8/7K w - d6 0 2",
            "e5d6",
            "en passant",
            "7k/8/3P4/8/8/8/8/7K b - - 0 2",
        ),
        (
            "7k/P7/8/8/8/8/8/7K w - - 0 1",
            "a7a8n",
            "promotion",
            "N6k/8/8/8/8/8/8/7K b - - 0 1",
        ),
    ] {
        let position: Position = fen.parse().unwrap();
        let mut out = Vec::new();
        let legal = rows(&[(uci, 1)]);
        let evidence = Evidence {
            position: &position,
            reference: &legal,
            engine: &Divide::new(),
            depth: 1,
        };
        evidence.direct(&mut out, uci).unwrap();
        assert!(String::from_utf8(out).unwrap().contains(hint_word));
        assert_eq!(position.after(uci).unwrap().to_string(), expected);
    }
    assert!(Position::default().after("e2e5").is_err());
}

#[test]
fn probe_distinguishes_depth_confusion_from_a_changed_repeat() {
    let mut out = Vec::new();
    let mut calls = Vec::new();
    let matched = compare(
        Position::default(),
        2,
        Options {
            probe: true,
            ..options(1)
        },
        &mut out,
        |pos, depth| {
            calls.push(depth);
            let divide =
                |d| crate::perft::divide(pos.board(), d, std::time::Duration::from_secs(5));
            let reference = divide(depth)?;
            let mut engine = reference.clone();
            match calls.as_slice() {
                [2] => engine = divide(1)?,
                [2, 1] | [2, 1, 1, 1] => {}
                [2, 1, 1] => {
                    engine.remove("c7c5");
                }
                _ => panic!("unexpected query {calls:?}"),
            }
            Ok((reference, engine))
        },
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!matched);
    assert!(text.contains("exactly matches the reference at depth 1"));
    assert!(text.contains("c7c5: first absent, repeat 1, reference 1"));
    assert!(text.contains("divides 2 | missing rows 1"));
    assert!(text.contains("Root node difference -380"));
    assert!(text.contains("parent minus reload -18"));
    assert!(text.contains("untraced branches -361 (19 pending)"));
}

#[test]
fn probe_stops_at_first_mismatching_depth_even_when_totals_match() {
    let mut out = Vec::new();
    let mut calls = Vec::new();
    let matched = compare(
        Position::default(),
        4,
        Options {
            probe: true,
            ..options(1)
        },
        &mut out,
        |_, depth| {
            calls.push(depth);
            Ok((rows(&[("e2e4", 1)]), rows(&[("e2e5", 1)])))
        },
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!matched);
    assert_eq!(calls, [4, 1, 4]);
    assert!(text.contains("First observed root difference at depth 1."));
    assert!(text.contains("e2e4: reference 1, engine absent"));
    assert!(text.contains("e2e5: reference absent, engine 1"));
    assert!(text.contains("e2e4 is absent"));
    assert!(text.contains("e2e5 is present"));
}

#[test]
fn missing_zero_node_mate_and_castling_alias_have_distinct_explanations() {
    for (fen, mv, alias, facts) in [
        (
            "7k/5Q2/6K1/8/8/8/8/8 w - - 0 1",
            "f7g7",
            None,
            ["expected 0 nodes", "checkmate", "skips zero-node rows"],
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
            "e1g1",
            Some("e1h1"),
            [
                "king-to-rook encoding",
                "Unexpected move e1h1",
                "rook moves from h1 to f1",
            ],
        ),
    ] {
        let mut out = Vec::new();
        let matched = compare(
            fen.parse().unwrap(),
            2,
            options(1),
            &mut out,
            |pos, depth| {
                let reference =
                    crate::perft::divide(pos.board(), depth, std::time::Duration::from_secs(5))?;
                let mut engine = reference.clone();
                let count = engine.remove(mv).unwrap();
                if let Some(alias) = alias {
                    engine.insert(alias.into(), count);
                }
                Ok((reference, engine))
            },
        )
        .unwrap();
        assert!(!matched);
        let text = String::from_utf8(out).unwrap();
        for fact in facts {
            assert!(text.contains(fact), "{text}");
        }
    }
}

#[test]
fn rule_explanations_agree_with_legal_move_sets() {
    use cozy_chess::{Move, Piece, Square, util::display_uci_move};
    use std::collections::HashSet;
    let positions = [
        "startpos",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1",
        "4kr2/8/8/8/8/8/8/4K2R w K - 0 1",
        "7k/8/8/3pP3/8/8/8/7K w - d6 0 2",
        "7k/8/8/r4pPK/8/8/8/8 w - f6 0 2",
        "7k/8/8/3pP3/4K3/8/8/8 w - d6 0 2",
        "7k/8/8/8/3Pp3/8/8/7K b - d3 0 2",
        "7k/P7/8/8/8/8/8/7K w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        "4r1k1/8/8/8/1b6/8/8/4K2R w - - 0 1",
        "4r2k/8/8/8/8/8/4R3/4K3 w - - 0 1",
        "7k/6Q1/6K1/8/8/8/8/8 b - - 1 1",
    ];
    for fen in positions {
        let position: Position = fen.parse().unwrap();
        let board = position.board();
        let mut legal = HashSet::new();
        board.generate_moves(|moves| {
            legal.extend(
                moves
                    .into_iter()
                    .map(|mv| display_uci_move(board, mv).to_string()),
            );
            false
        });
        for from in Square::ALL {
            for to in Square::ALL {
                for promotion in [
                    None,
                    Some(Piece::Knight),
                    Some(Piece::Bishop),
                    Some(Piece::Rook),
                    Some(Piece::Queen),
                ] {
                    let mv = Move {
                        from,
                        to,
                        promotion,
                    };
                    let rejected = rules::violation_for(board, mv);
                    assert_eq!(
                        rejected.is_none(),
                        legal.contains(&mv.to_string()),
                        "{fen}, {mv}, {:?}",
                        rejected.map(|v| v.fact)
                    );
                }
            }
        }
    }
}

#[test]
fn identifies_actual_attackers_and_blockers() {
    for (fen, mv, reason) in [
        (
            "7k/8/8/r4pPK/8/8/8/8 w - f6 0 2",
            "g5f6",
            "Black rook on a5",
        ),
        (
            "4kr2/8/8/8/8/8/8/4K2R w K - 0 1",
            "e1g1",
            "f1 is attacked by Black rook on f8",
        ),
        (
            "4r2k/8/8/8/8/8/4R3/4K3 w - - 0 1",
            "e2f2",
            "Black rook on e8",
        ),
        ("7k/8/8/8/8/8/8/r2K4 w - - 0 1", "d1e1", "Black rook on a1"),
        ("7k/8/8/8/8/8/4r3/4K3 w - - 0 1", "e1d2", "Black rook on e2"),
        ("startpos", "a1a4", "White pawn on a2"),
        ("startpos", "a2b3", "en passant target is none"),
        ("startpos", "g1g3", "displacement"),
        ("startpos", "e7e5", "White's turn"),
        ("startpos", "a3a4", "no piece on a3"),
    ] {
        let pos: Position = fen.parse().unwrap();
        let violation = rules::violation_for(pos.board(), mv.parse().unwrap()).unwrap();
        assert!(violation.fact.contains(reason), "{mv}: {}", violation.fact);
    }
}

/// Walk reproducible games from several phases. Generate the legal set with
/// cozy-chess, independently of our standard-UCI conversion and rule checks.
#[test]
fn replay_and_explanations_follow_generated_games() {
    use cozy_chess::{Move, Square, util::display_uci_move};
    use std::collections::HashSet;

    let mut choice = 49_u32;
    for mut position in crate::suite::test_positions() {
        let mut board: cozy_chess::Board = position.to_string().parse().unwrap();
        for _ in 0..48 {
            let mut legal = HashSet::new();
            let mut moves = Vec::new();
            board.generate_moves(|group| {
                for mv in group {
                    let uci = display_uci_move(&board, mv).to_string();
                    legal.insert(uci.parse::<Move>().unwrap());
                    moves.push((mv, uci));
                }
                false
            });
            for from in board.colors(board.side_to_move()) {
                for to in Square::ALL {
                    let mv = Move {
                        from,
                        to,
                        promotion: None,
                    };
                    assert_eq!(
                        rules::violation_for(&board, mv).is_none(),
                        legal.contains(&mv),
                        "{board} {mv}"
                    );
                }
            }
            if moves.is_empty() {
                break;
            }
            choice = choice.wrapping_mul(1664525).wrapping_add(1013904223);
            let (mv, uci) = &moves[choice as usize % moves.len()];
            position = position.after(uci).unwrap();
            board.play(*mv);
            assert_eq!(position.to_string(), board.to_string(), "{uci}");
            let reloaded = position.to_string().parse::<Position>().unwrap();
            assert!(board.same_position(reloaded.board()));
        }
    }
}
