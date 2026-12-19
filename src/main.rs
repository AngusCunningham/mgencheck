mod diagnose;
mod divide;
mod engines;
mod perft;
mod position;
mod suite;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Parser;
use engines::{Completion, Engine, PerftCommand};
use position::Position;

/// Test the built-in chess positions, or deepen one FEN until a mismatch.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Path to the UCI engine to check.
    engine: PathBuf,

    /// Check only this quoted FEN or "startpos", starting at depth 1.
    #[arg(short, long)]
    fen: Option<Position>,

    /// Maximum depth (suite defaults to 4, a single FEN deepens until stopped).
    #[arg(short, long, value_parser = parse_depth)]
    depth: Option<u8>,

    // Keep old invocations working. These behaviours are now automatic.
    #[arg(long, hide = true, conflicts_with_all = ["fen", "interactive"])]
    suite: bool,

    #[arg(long, hide = true)]
    variations: bool,

    #[arg(long, hide = true)]
    probe: bool,

    /// Prompt for positions and depths until quit or EOF.
    #[arg(short, long)]
    interactive: bool,

    /// Include matching per-move counts in the report.
    #[arg(short, long)]
    verbose: bool,

    /// Seconds allowed per divide, including the engine and reference.
    #[arg(
        long,
        help_heading = "Advanced",
        hide_short_help = true,
        default_value_t = 30,
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    timeout: u64,

    /// Perft dialect used by your engine.
    #[arg(
        long,
        help_heading = "Advanced",
        hide_short_help = true,
        value_enum,
        default_value_t = PerftCommand::Auto
    )]
    engine_command: PerftCommand,

    /// How to recognise a complete perft response.
    #[arg(
        long,
        help_heading = "Advanced",
        hide_short_help = true,
        value_enum,
        default_value_t = Completion::Auto
    )]
    completion: Completion,

    /// Maximum diagnostic positions per run (per prompt in interactive mode).
    #[arg(
        long,
        help_heading = "Advanced",
        hide_short_help = true,
        default_value_t = 5,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    max_traces: u32,

    /// Follow all branches with differing counts. This can be expensive.
    #[arg(
        long,
        help_heading = "Advanced",
        hide_short_help = true,
        conflicts_with = "max_traces"
    )]
    all: bool,
}

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

fn parse_depth(input: &str) -> Result<u8, String> {
    input
        .parse::<u8>()
        .ok()
        .filter(|&depth| depth > 0)
        .ok_or_else(|| "Depth must be an integer from 1 to 255.".into())
}

fn prompt<T: Clone + std::fmt::Display>(
    label: &str,
    default: &T,
    parse: impl Fn(&str) -> Result<T, String>,
) -> io::Result<Option<T>> {
    loop {
        let mut line = String::new();
        write!(io::stdout(), "{label} [{default}]: ")?;
        io::stdout().flush()?;
        if io::stdin().read_line(&mut line)? == 0 {
            return Ok(None);
        }
        match line.trim() {
            "q" | "quit" | "exit" => return Ok(None),
            "" => return Ok(Some(default.clone())),
            input => match parse(input) {
                Ok(value) => return Ok(Some(value)),
                Err(e) => eprintln!("{e}"),
            },
        }
    }
}

fn run(args: Args) -> AppResult<bool> {
    let timeout = Duration::from_secs(args.timeout);
    let mut engine = Engine::start(&args.engine, args.engine_command, args.completion, timeout)?;
    let trace_limit = if args.all {
        usize::MAX
    } else {
        args.max_traces as usize
    };
    let options = diagnose::Options {
        verbose: args.verbose,
        trace_limit,
        probe: true,
        variations: true,
    };
    let mut query = |position: &Position, depth| {
        let started = Instant::now();
        let actual = engine.divide(position, depth)?;
        let expected = perft::divide(
            position.board(),
            depth,
            timeout.saturating_sub(started.elapsed()),
        )?;
        Ok((expected, actual))
    };
    if !args.interactive {
        return match args.fen {
            Some(position) => {
                suite::deepen(position, args.depth, options, &mut io::stdout(), query)
            }
            None => suite::run(args.depth.unwrap_or(4), options, &mut io::stdout(), query),
        };
    }

    let default_depth = args.depth.unwrap_or(5);
    let default_position = args.fen.unwrap_or_default();
    let mut matched = true;
    writeln!(
        io::stdout(),
        "Enter a FEN or startpos. Press Enter for the defaults, or type quit to exit."
    )?;
    while let Some(position) = prompt("\nPosition", &default_position, str::parse)? {
        let Some(depth) = prompt("Depth", &default_depth, parse_depth)? else {
            break;
        };
        matched &= diagnose::compare(position, depth, options, &mut io::stdout(), &mut query)?;
    }
    Ok(matched)
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("mgencheck: {e}");
            ExitCode::from(2)
        }
    }
}
