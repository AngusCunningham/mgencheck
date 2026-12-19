//! Run this test executable as the engine under test. The reference is built in.
use cozy_chess::{Board, util::display_uci_move};
use std::env;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

const WHITE: &str = "a2a3 a2a4 b2b3 b2b4 b1a3 b1c3 c2c3 c2c4 d2d3 d2d4 \
                     e2e3 e2e4 f2f3 f2f4 g2g3 g2g4 g1f3 g1h3 h2h3 h2h4";
const BLACK: &str = "a7a6 a7a5 b7b6 b7b5 b8a6 b8c6 c7c6 c7c5 d7d6 d7d5 \
                     e7e6 e7e5 f7f6 f7f5 g7g6 g7g5 g8f6 g8h6 h7h6 h7h5";

fn delayed_output(mode: &str) {
    // Simulate an engine that handles isready on its input thread while a
    // worker prints the rest of the divide much later.
    if mode == "late-promotion" {
        // A repeated key is still evidence that the worker is running.
        println!("a7a8: 1");
        std::thread::sleep(Duration::from_millis(250));
        return println!("Total nodes: 3");
    }
    std::thread::sleep(Duration::from_millis(if mode == "async-mid" {
        30
    } else {
        220
    }));
    match mode {
        "async-zero" => return println!("Nodes searched: 0"),
        "async-empty" => return println!("bestmove (none)"),
        "async-incomplete" => return println!("a2a3: 20"),
        "async-error" => return println!("info string Error: aborted perft"),
        _ => {}
    }
    for mv in WHITE.split_whitespace() {
        if mv == "a2a3" && matches!(mode, "async-mid" | "async-strict") {
            continue;
        }
        println!("info string {mv}: 20");
    }
    match mode {
        "async-bestmove" => println!("bestmove 0000"),
        "async-invalid" => println!("Nodes searched: 399"),
        _ => println!("info string Total nodes: 400"),
    }
}

// A subprocess which can answer an entire sweep, optionally swapping two
// king moves without changing the total in the rook endgame.
fn suite_divide(position: &str, depth: u8, swap_king_moves: bool) {
    let board = if position == "position startpos" {
        Board::default()
    } else {
        position
            .strip_prefix("position fen ")
            .unwrap()
            .parse()
            .unwrap()
    };
    let mut total = 0;
    board.generate_moves(|group| {
        for mv in group {
            let mut key = display_uci_move(&board, mv).to_string();
            if swap_king_moves && key == "a5a6" && board.king(board.side_to_move()) == mv.from {
                key = "a5b6".into();
            }
            let mut count = 0;
            if depth == 1 {
                count = 1;
            } else {
                assert_eq!(depth, 2);
                let mut child = board.clone();
                child.play(mv);
                child.generate_moves(|moves| {
                    count += moves.len();
                    false
                });
            }
            println!("{key}: {count}");
            total += count;
        }
        false
    });
    println!("Nodes searched: {total}");
}

fn fixture(mode: &str) {
    let mut position = String::new();
    let mut pending = false;
    for line in io::stdin().lines() {
        let line = line.unwrap();
        match line.as_str() {
            "uci" if mode == "disconnect" => return,
            "uci" if mode == "timeout" => continue,
            "uci" if mode == "flood" => println!("{}", "x".repeat(70_000)),
            "uci" if mode == "metadata" => {
                println!("id name Unknown Command Test");
                println!("option name Unsupported command logging type check default false");
                println!("uciok");
            }
            "uci" => println!("uciok"),
            "isready" => {
                println!("readyok");
                if pending {
                    pending = false;
                    delayed_output(mode);
                }
            }
            "quit" => return,
            s if s.starts_with("position ") => {
                position = line;
                if mode == "bad-position" {
                    println!("info string Error: cannot load FEN");
                }
                if mode == "stray-row" {
                    println!("info string g1f3: 1");
                }
            }
            s if mode.starts_with("suite-") && s.starts_with("divide ") => {
                suite_divide(&position, s[7..].parse().unwrap(), mode == "suite-swap");
            }
            "go perft 1" if mode == "partial" => println!("e2e4: 1"),
            "divide 1" if mode == "stalled" => suite_divide(&position, 1, false),
            "divide 2" if mode == "stalled" => continue,
            "divide 1" if mode == "five" => println!("Nodes searched: 0"),
            "divide 1" if mode == "late-promotion" => {
                println!("a7a8: 1");
                pending = true;
            }
            "go perft 5" if mode == "silent" => continue,
            "divide 255" => println!("e2e4: 1"),
            "divide 5" if mode == "perft-error" => println!("Error: move buffer full"),
            "divide 2" if mode.starts_with("async-") => {
                if matches!(mode, "async-mid" | "async-strict") {
                    println!("a2a3: 20");
                }
                pending = true;
            }
            "go perft 2" if mode.starts_with("async-") => panic!("overlapping perft request"),
            "divide 2" if mode == "silent-probe" => continue,
            "divide 2" if mode == "fallback" => println!("Unknown command"),
            "divide 2" if mode == "wrapped-fallback" => {
                println!("info string Error (unknown command): divide 2");
            }
            "go perft 2" | "divide 2" => {
                assert_eq!(position, "position startpos");
                for mv in WHITE.split_whitespace() {
                    let count = match (line.as_str(), mv) {
                        ("divide 2", "e2e4") => 19,
                        ("divide 2", "d2d4") if mode == "siblings" => 19,
                        _ => 20,
                    };
                    println!("{mv}: {count}");
                }
                if mode == "siblings" {
                    println!("Total moves: 398");
                }
            }
            "divide 1" if position == "position startpos" => {
                for mv in WHITE.split_whitespace() {
                    println!("{mv}: 1");
                }
                println!("Total nodes: 20");
            }
            "divide 1" => {
                assert!(position.starts_with("position fen "));
                for mv in BLACK.split_whitespace() {
                    if mv != "g8f6" {
                        println!("{mv}: 1");
                    }
                }
                if matches!(mode, "siblings" | "probe") {
                    println!("Nodes searched: 19");
                }
            }
            _ => println!("Unknown command"),
        }
    }
}

fn check(mode: &str, args: &[&str], input: &str, code: i32, expected: &str) -> String {
    let engine = env::current_exe().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mgencheck"))
        .env("MGENCHECK_TEST_MODE", mode)
        .arg(&engine)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(code), "{mode}: {text}");
    assert!(text.contains(expected), "{mode}: {text}");
    println!("CLI {mode} passed");
    text
}

// Exercise exact-depth protocol behaviour through the interactive prompt.
fn exact(mode: &str, args: &[&str], code: i32, expected: &str) -> String {
    let mut flags = vec!["--interactive"];
    flags.extend_from_slice(args);
    check(mode, &flags, "\n\nquit\n", code, expected)
}

fn main() {
    if let Ok(mode) = env::var("MGENCHECK_TEST_MODE") {
        return fixture(&mode);
    }
    exact("fallback", &["-d", "2"], 0, "All move counts match");
    exact("wrapped-fallback", &["-d", "2"], 0, "All move counts match");
    check(
        "metadata",
        &["--fen", "startpos", "--depth", "1"],
        "",
        0,
        "All move counts match",
    );
    check(
        "stray-row",
        &["--fen", "startpos", "--depth", "1"],
        "",
        2,
        "outside the divide",
    );
    check(
        "late-promotion",
        &["--fen", "7k/P7/8/8/8/8/8/7K w - - 0 1", "--depth", "1"],
        "",
        2,
        "reported 3 nodes",
    );
    let capped = check(
        "suite-pass",
        &["--fen", "startpos", "--depth", "2"],
        "",
        0,
        "All move counts match through depth 2",
    );
    assert!(capped.contains("Depth 1 | FEN ... matched"));
    assert!(!capped.contains("Depth 3"));
    let stopped = check(
        "stalled",
        &["--fen", "startpos", "--timeout", "1"],
        "",
        2,
        "timed out",
    );
    assert!(stopped.contains("Run incomplete after 1 matching comparisons"));
    assert!(!stopped.contains("Depth 3"));
    let five = check(
        "five",
        &[],
        "",
        1,
        "Run limit reached (5 diagnostic positions)",
    );
    assert_eq!(five.matches("Repeat after reload").count(), 5);
    assert!(!five.contains("CPW 5 / promotion tactics"));
    let passed = check(
        "suite-pass",
        &["--suite", "-d", "2", "--completion", "marker"],
        "",
        0,
        "All 36 suite comparisons matched",
    );
    assert!(passed.contains("Depth 2 | CPW 2 / Kiwipete ... matched (48 moves, 2039 nodes)"));
    let swap = check(
        "suite-swap",
        &["-d", "2"],
        "",
        1,
        "CPW 3 / rook endgame ... mismatch",
    );
    assert!(swap.contains("a5a6 was missing in 3/3"));
    assert!(swap.contains("a5b6 was unexpected in 3/3"));
    assert!(swap.contains("Depth 2 | CPW 4"));
    assert!(!swap.contains("Depth 2 | CPW 3"));
    assert!(swap.contains("Run summary | matched comparisons 34 | diagnostic positions 1"));
    check(
        "suite-swap",
        &[
            "--variations",
            "-d",
            "1",
            "--fen",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        ],
        "",
        1,
        "a5a6 was missing in 3/3",
    );
    check(
        "suite-fen",
        &["--suite", "--fen", "startpos"],
        "",
        2,
        "cannot be used with",
    );
    check(
        "suite-interactive",
        &["--suite", "-i"],
        "",
        2,
        "cannot be used with",
    );
    let probe = check(
        "probe",
        &["--fen", "startpos"],
        "",
        1,
        "First observed root difference at depth 2",
    );
    assert!(probe.contains("identical counts for every move key"));
    assert!(probe.contains("divides 2 | missing rows 1"));
    let limited = check(
        "siblings",
        &["--fen", "startpos", "-d", "2", "--max-traces", "1"],
        "",
        1,
        "Trace limit reached",
    );
    assert_eq!(limited.matches("Missing move g8f6").count(), 1);
    let all = check(
        "siblings",
        &[
            "--fen",
            "startpos",
            "-d",
            "2",
            "--all",
            "--completion",
            "marker",
        ],
        "",
        1,
        "Moves played: e2e4",
    );
    assert!(all.contains("Moves played: d2d4"));
    assert_eq!(all.matches("Missing move g8f6").count(), 2);
    assert!(all.contains("Black knight g8f6: omitted in 2/2 divides where legal"));
    exact(
        "explicit",
        &["--engine-command", "perft", "-d", "2"],
        0,
        "20 moves, 400 nodes",
    );
    check(
        "extra-path",
        &["second-engine"],
        "",
        2,
        "unexpected argument",
    );
    exact(
        "mismatch",
        &["--depth", "2"],
        1,
        "Missing move g8f6 (Black knight)",
    );
    exact(
        "unsupported",
        &["--engine-command", "divide"],
        2,
        "Unknown command",
    );
    check(
        "partial",
        &["--fen", "startpos", "--engine-command", "perft"],
        "",
        1,
        "Missing move a2a3 (White pawn)",
    );
    exact("silent", &["--completion", "readyok"], 2, "no divide rows");
    exact(
        "silent-probe",
        &["-d", "2", "--completion", "readyok"],
        0,
        "All move counts match",
    );
    for mode in ["async-total", "async-mid", "async-bestmove"] {
        exact(
            mode,
            &["-d", "2", "--timeout", "2"],
            0,
            "All move counts match",
        );
    }
    exact(
        "async-strict",
        &["-d", "2", "--completion", "marker"],
        0,
        "All move counts match",
    );
    let repeated = check(
        "async-repeat",
        &["-d", "2", "-i"],
        "\n\n\n\nquit\n",
        0,
        "All move counts match",
    );
    assert_eq!(repeated.matches("All move counts match").count(), 2);
    exact(
        "async-zero",
        &["-d", "2", "-f", "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1"],
        0,
        "0 moves, 0 nodes",
    );
    exact(
        "async-incomplete",
        &["-d", "2", "--timeout", "1"],
        2,
        "timed out",
    );
    exact("async-invalid", &["-d", "2"], 2, "reported 399");
    exact("async-empty", &["-d", "2"], 2, "No divide rows");
    exact("async-error", &["-d", "2"], 2, "aborted perft");
    check("bad-position", &[], "", 2, "rejected the position");
    exact("perft-error", &[], 2, "move buffer full");
    check("flood", &[], "", 2, "exceeds 64 KiB");
    check("disconnect", &[], "", 2, "disconnected");
    check("timeout", &["--timeout", "1"], "", 2, "timed out");
    exact(
        "internal-timeout",
        &["-d", "255", "--timeout", "1"],
        2,
        "Internal perft timed out",
    );
    check("invalid-depth", &["--depth", "0"], "", 2, "invalid value");
    check("invalid-fen", &["--fen", "bad"], "", 2, "six-field FEN");
    check("eof", &["--interactive"], "", 0, "Position [");
    check(
        "retry",
        &["-i", "-d", "2"],
        "bad\n\n0\n\nquit\n",
        1,
        "Missing move g8f6",
    );
}
