use std::collections::HashMap;

use crate::engines::Engine;
use crate::io::input_prompt;
use regex::Regex;

mod engines;
mod io;

const REFERENCE_ENGINE: &str = "stockfish";
const DEVELOPMENT_ENGINE: &str =
    r"C:\Users\Angus\Development\Rust\laoch-rust\target\release\laoch.exe";

fn main() {
    let uci_mv_regex = Regex::new("^[a-h][1-8][a-h][1-8][qrnb]?:.*").expect("Invalid regex format");

    // initialise reference engine and development engine
    let mut ref_eng = Engine::new(REFERENCE_ENGINE.to_string());
    let mut dev_eng = Engine::new(DEVELOPMENT_ENGINE.to_string());

    // synchronise engines
    ref_eng.send("uci");
    ref_eng.wait_for("uciok");
    print!("Reference engine uci OK\n");

    dev_eng.send("uci");
    dev_eng.wait_for("uciok");
    print!("Development engine uci OK\n");

    loop {
        sync_engines(&mut ref_eng, &mut dev_eng);

        let initial_fen = input_prompt("Starting fen (default startpos): ")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "startpos".to_string());
        let depth_str = input_prompt("Depth of search (default 1): ")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "1".to_string());
        let depth: u8 = depth_str.parse().unwrap_or(1);

        if initial_fen == "startpos" {
            ref_eng.send(&format!("position startpos"));
            dev_eng.send(&format!("position startpos"));
        } else {
            ref_eng.send(&format!("position fen {initial_fen}"));
            dev_eng.send(&format!("position fen {initial_fen}"));
        }
        sync_engines(&mut ref_eng, &mut dev_eng);
        print!("\nQuerying reference moves from {}\n", initial_fen);
        ref_eng.send(&format!("go perft {}", depth));
        ref_eng.send("isready");
        let mut ref_mvs = ref_eng.wait_for("readyok");
        ref_mvs.retain(|s| uci_mv_regex.is_match(s));
        ref_mvs.sort();

        print!(
            "Reference {} moves from {} are:\n",
            ref_mvs.len(),
            initial_fen
        );
        for line in &ref_mvs {
            print!("{}\n", line);
        }

        print!("\nQuerying your engine's moves from {}\n", initial_fen);
        dev_eng.send(&format!("divide {}", depth));
        dev_eng.send("isready");
        let mut dev_mvs = dev_eng.wait_for("readyok");
        dev_mvs.retain(|s| uci_mv_regex.is_match(s));
        dev_mvs.sort();

        print!(
            "Your engine's {} moves from {} are: \n",
            dev_mvs.len(),
            initial_fen
        );
        for line in &dev_mvs {
            print!("{}\n", line);
        }

        // add the moves to maps for easier comparison
        let mut ref_map = HashMap::new();
        for line in ref_mvs {
            let (uci, count) = line.split_once(':').expect("Invalid format");

            let uci = uci.trim().to_string();
            let count: u16 = count.trim().parse().expect("Invalid count");

            ref_map.insert(uci, count);
        }

        let mut dev_map = HashMap::new();

        for line in dev_mvs {
            let (uci, count) = line.split_once(':').expect("Invalid format");

            let uci = uci.trim().to_string();
            let count: u16 = count.trim().parse().expect("Invalid count");

            dev_map.insert(uci, count);
        }

        let mut had_error = false;
        println!("\nDiagonistics for {initial_fen} to depth {depth}:");
        for (uci, &ref_count) in &ref_map {
            match dev_map.get(uci) {
                Some(&dev_count) => {
                    if ref_count > dev_count {
                        println!(
                            "Too few positions after: '{uci}' - your engine finds {dev_count}, should find {ref_count}"
                        );
                        println!("  The issue lies in a deeper position");
                        had_error = true;
                    } else if dev_count > ref_count {
                        println!(
                            "Too many positions after: '{uci}' - your engine finds {dev_count}, should find {ref_count}"
                        );
                        println!("  The issue lies in a deeper position");
                        had_error = true;
                    }
                }
                None => {
                    println!("Failed to find: '{uci}'");
                    println!("  Your engine fails to generate this move from this root position");
                    had_error = true;
                }
            }
        }

        for (uci, &dev_count) in &dev_map {
            if !ref_map.contains_key(uci) {
                println!("Shouldn't have found: '{uci}'");
                println!("  Your engine should not generate this move from this root position");
                had_error = true;
            }
        }

        if !had_error {
            println!(
                "\n\n ***No issues found with your engine's move generation for {initial_fen} with depth {depth}*** \n\n"
            );
        }

        // auto debug continue
    }
}

fn sync_engines(ref_eng: &mut Engine, dev_eng: &mut Engine) {
    ref_eng.send("isready");
    ref_eng.wait_for("readyok");
    print!("\nReference engine ready\n");

    dev_eng.send("isready");
    dev_eng.wait_for("readyok");
    print!("Development engine ready\n");
}
