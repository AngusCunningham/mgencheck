mod diagnose;
mod divide;
mod engines;
mod perft;
mod position;
mod random;
mod suite;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Parser;
use engines::{Completion, Config, PerftCommand};
use position::Position;

/// Test the suite, then random positions, or investigate one FEN.
#[derive(Parser)]
#[command(
    version = env!("MGENCHECK_VERSION"),
    long_version = env!("MGENCHECK_LONG_VERSION")
)]
struct Args {
    /// Path to the UCI engine to check.
    #[arg(required_unless_present = "generate_fen")]
    engine: Option<PathBuf>,

    /// Print one random legal FEN and exit. No engine needed.
    #[arg(long, exclusive = true)]
    generate_fen: bool,

    /// Start with random positions, skipping the built-in suite.
    #[arg(long, conflicts_with_all = ["fen", "interactive", "suite"])]
    random: bool,

    /// Limit random positions (default unlimited, 0 for the suite alone).
    #[arg(long, conflicts_with_all = ["fen", "interactive"])]
    positions: Option<usize>,

    /// Check only this quoted FEN or "startpos", starting at depth 1.
    #[arg(short, long)]
    fen: Option<Position>,

    /// Maximum depth per board (4 by default, uncapped for a single FEN).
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

/// A timed-out worker can still write to stdout. Only return the process
/// to the session after a complete response, before checking the reference.
fn comparisons(
    config: Config<'_>,
) -> AppResult<impl FnMut(&Position, u8) -> divide::QueryResult + '_> {
    let mut idle = Some(config.start()?);
    Ok(move |position: &Position, depth| {
        let mut engine = match idle.take() {
            Some(engine) => engine,
            None => config.start()?,
        };
        let started = Instant::now();
        let actual = engine.divide(position, depth)?;
        idle = Some(engine);
        let expected = perft::divide(
            position.board(),
            depth,
            config.timeout.saturating_sub(started.elapsed()),
        )?;
        Ok((expected, actual))
    })
}

fn run(args: Args) -> AppResult<bool> {
    if args.generate_fen {
        writeln!(io::stdout(), "{}", random::random_position()?)?;
        return Ok(true);
    }
    if args.random && args.positions == Some(0) {
        return Err("--random requires at least one position".into());
    }
    let path = args.engine.as_deref().ok_or("An engine is required")?;
    let config = Config {
        path,
        command: args.engine_command,
        completion: args.completion,
        timeout: Duration::from_secs(args.timeout),
    };
    let mut query = comparisons(config)?;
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
        state_checks: Some(config),
    };
    if !args.interactive {
        return match args.fen {
            Some(position) => {
                suite::deepen(position, args.depth, options, &mut io::stdout(), query)
            }
            None => suite::run(
                suite::Plan {
                    include_suite: !args.random,
                    random_positions: args.positions,
                    max_depth: args.depth.unwrap_or(4),
                },
                options,
                &mut io::stdout(),
                query,
            ),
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
