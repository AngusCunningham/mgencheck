use crate::engines::Engine;
use crate::io::input_prompt;
use crate::io::send_command;

mod engines;
mod io;

pub const REFERENCE_ENGINE: &str = "stockfish";
pub const DEVELOPMENT_ENGINE: &str =
    r"C:\Users\Angus\Development\Rust\laoch-rust\target\debug\laoch.exe";

fn main() {
    // initialise reference engine and development engine
    let mut ref_eng = Engine::new(REFERENCE_ENGINE.to_string());
    let mut dev_eng = Engine::new(DEVELOPMENT_ENGINE.to_string());

    // synchronise engines
    ref_eng.send("uci");
    ref_eng.wait_for("uciok");
    ref_eng.send("isready");
    ref_eng.wait_for("readyok");
    print!("Reference engine ready\n");

    dev_eng.send("uci");
    dev_eng.wait_for("uciok");
    dev_eng.send("isready");
    dev_eng.wait_for("readyok");
    print!("Development engine ready\n");

    loop {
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
            ref_eng.send("position startpos");
            dev_eng.send("position startpos");
        } else {
            ref_eng.send(&format!("position fen {}", initial_fen));
            dev_eng.send(&format!("position fen {}", initial_fen));
        }

        ref_eng.send(&format!("go perft {}", depth));
        ref_eng.send("isready");
        let lines = ref_eng.wait_for("readyok");
        for line in lines {}

        dev_eng.send(&format!("divide {}", depth));

        ref_eng.send("isready");
        ref_eng.wait_for("readyok");
        print!("Reference engine ready\n");

        dev_eng.send("isready");
        dev_eng.wait_for("readyok");
        print!("Development engine ready\n");
    }
}
