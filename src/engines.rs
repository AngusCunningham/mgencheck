use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use clap::ValueEnum;

use crate::divide::{Divide, DivideOutput, QueryError, is_move_row, payload};
use crate::position::Position;

// Limit both an unterminated line in the reader and a flood of lines per response.
const MAX_LINE_BYTES: u64 = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const ROW_ONLY_GRACE: Duration = Duration::from_millis(150);

fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    let n = reader.take(MAX_LINE_BYTES + 1).read_line(&mut line)?;
    if n as u64 > MAX_LINE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "engine line exceeds 64 KiB",
        ));
    }
    Ok((n != 0).then_some(line))
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
pub enum Completion {
    /// Detect early readyok and support synchronous engines that print only rows.
    Auto,
    /// Require a node total or bestmove, even if rows precede readyok.
    Marker,
    /// Use readyok alone for engines that always finish perft synchronously.
    Readyok,
}

enum EngineError {
    Unsupported,
    Failure,
}

fn engine_error(line: &str) -> Option<EngineError> {
    let lower = payload(line).to_ascii_lowercase();
    let message = lower.as_str();
    // Engines can advertise options or names containing words like "error".
    if message.starts_with("id ") || message.starts_with("option ") {
        return None;
    }
    let detail = ["error:", "error ", "[error]"]
        .iter()
        .find_map(|prefix| message.strip_prefix(prefix))
        .map(str::trim_start);
    // Some engines wrap the rejection in "Error (unknown command): ...".
    let reason = detail.unwrap_or(message).trim_start_matches('(');
    if [
        "unknown command",
        "invalid command",
        "unrecognized command",
        "unrecognised command",
        "unsupported command",
    ]
    .iter()
    .any(|prefix| reason.starts_with(prefix))
    {
        return Some(EngineError::Unsupported);
    }
    if detail.is_some() || message == "error" {
        return Some(EngineError::Failure);
    }
    [
        "invalid fen",
        "invalid position",
        "illegal position",
        "illegal move:",
        "unsupported",
    ]
    .iter()
    .any(|prefix| message.starts_with(prefix))
    .then_some(EngineError::Failure)
}

/// All lines for a command share one deadline and one output budget, including
/// any output that arrives after the engine acknowledges isready.
struct Response<'a> {
    engine: &'a Engine,
    started: Instant,
    lines: usize,
    bytes: usize,
}

impl Response<'_> {
    // None is only returned when the optional compatibility window expires.
    fn next(
        &mut self,
        waiting_for: &str,
        window: Option<Duration>,
    ) -> Result<Option<String>, QueryError> {
        let engine = self.engine;
        let timeout = || {
            QueryError::Timeout(format!(
                "{} timed out after {:?} waiting for {waiting_for}",
                engine.name, engine.timeout
            ))
        };
        let remaining = engine.timeout.saturating_sub(self.started.elapsed());
        if remaining.is_zero() {
            return Err(timeout());
        }
        let wait = window.unwrap_or(remaining).min(remaining);
        let line = match engine.output.recv_timeout(wait) {
            Ok(line) => line.map_err(|e| format!("Cannot read from {}: {e}", engine.name))?,
            Err(RecvTimeoutError::Timeout) if wait < remaining => return Ok(None),
            Err(RecvTimeoutError::Timeout) => return Err(timeout()),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(format!("{} disconnected before {waiting_for}", engine.name).into());
            }
        };
        self.lines += 1;
        self.bytes += line.len();
        if self.lines > 10_000 || self.bytes > MAX_RESPONSE_BYTES {
            return Err(format!(
                "{} produced excessive output before {waiting_for}",
                engine.name
            )
            .into());
        }
        Ok(Some(line))
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum PerftCommand {
    /// Try divide, then go perft if the engine rejects the command.
    Auto,
    /// Send "divide N".
    Divide,
    /// Send "go perft N".
    Perft,
}

#[derive(Clone, Copy)]
pub struct Config<'a> {
    pub path: &'a Path,
    pub command: PerftCommand,
    pub completion: Completion,
    pub timeout: Duration,
}

impl Config<'_> {
    pub fn start(self) -> Result<Engine, String> {
        Engine::spawn(self, None)
    }

    /// An optional diagnostic has one shared deadline, including startup.
    pub fn isolated(self) -> Result<Engine, String> {
        Engine::spawn(self, Some(Instant::now()))
    }
}

pub struct Engine {
    diagnostic_start: Option<Instant>,
    name: String,
    child: Child,
    stdin: ChildStdin,
    output: Receiver<io::Result<String>>,
    timeout: Duration,
    command: PerftCommand,
    completion: Completion,
}

impl Engine {
    fn spawn(config: Config<'_>, diagnostic_start: Option<Instant>) -> Result<Self, String> {
        let Config {
            path,
            command,
            completion,
            timeout,
        } = config;
        let name = format!("engine '{}'", path.display());
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start {name}: {e}"))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        // A blocking pipe read must not prevent the controller timing out and killing the child.
        let (tx, output) = mpsc::sync_channel(32);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Some(line) = read_line(&mut reader).transpose() {
                let failed = line.is_err();
                if tx.send(line).is_err() || failed {
                    break;
                }
            }
        });

        let mut engine = Self {
            diagnostic_start,
            name,
            child,
            stdin,
            output,
            timeout,
            command,
            completion,
        };
        engine.send("uci")?;
        engine
            .until("uciok", Instant::now())
            .map_err(|e| e.to_string())?;
        engine.ready(Instant::now()).map_err(|e| e.to_string())?;
        Ok(engine)
    }

    fn send(&mut self, command: &str) -> Result<(), String> {
        writeln!(self.stdin, "{command}")
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("Cannot send '{command}' to {}: {e}", self.name))
    }

    fn response(&self, started: Instant) -> Response<'_> {
        Response {
            engine: self,
            started: self.diagnostic_start.unwrap_or(started),
            lines: 0,
            bytes: 0,
        }
    }

    fn until(&self, marker: &str, started: Instant) -> Result<(), QueryError> {
        let mut response = self.response(started);
        while let Some(line) = response.next(marker, None)? {
            let line = line.trim();
            if line == marker {
                break;
            }
            if engine_error(line).is_some() {
                return Err(format!("{} before {marker}: {line}", self.name).into());
            }
            if marker == "readyok" && is_move_row(line) {
                return Err(format!(
                    "{} printed a move outside the divide: '{line}'. Check output timing or use --completion marker.",
                    self.name
                ).into());
            }
        }
        Ok(())
    }

    fn ready(&mut self, started: Instant) -> Result<(), QueryError> {
        self.send("isready")?;
        self.until("readyok", started)
    }

    fn read_divide(
        &self,
        started: Instant,
        position: &Position,
    ) -> Result<Option<Divide>, QueryError> {
        let mut response = self.response(started);
        let mut output = DivideOutput::default();
        let mut acknowledged = false;
        let mut rejected = false;
        let mut grace = None;

        loop {
            let waiting_for = if !acknowledged {
                "readyok"
            } else if matches!(self.command, PerftCommand::Auto) && !output.has_rows() {
                "perft output (use --engine-command perft if divide is silently ignored)"
            } else {
                "a final perft total or bestmove"
            };
            let Some(line) = response.next(waiting_for, grace)? else {
                break;
            };
            let line = line.trim();
            if line == "readyok" {
                acknowledged = true;
                if self.completion == Completion::Readyok {
                    break;
                }
                // A synchronous row-only engine has no explicit end marker.
                // Let queued output reveal a mid-divide readyok. Strict marker
                // mode never infers completion from a pause in the stream.
                if self.completion == Completion::Auto && output.has_rows() {
                    grace = Some(ROW_ONLY_GRACE);
                }
            } else if let Some(error) = engine_error(line) {
                if matches!(error, EngineError::Unsupported)
                    && matches!(self.command, PerftCommand::Auto)
                    && !output.has_rows()
                    && !output.finished()
                {
                    rejected = true;
                } else {
                    return Err(line.into());
                }
            } else {
                if output.push(line, position.board())? && acknowledged {
                    grace = None;
                }
            }
            if acknowledged && (output.finished() || rejected) {
                break;
            }
        }

        if rejected && (output.has_rows() || output.finished()) {
            return Err("Engine rejected the command but also returned perft output".into());
        }
        if rejected
            || (self.completion == Completion::Readyok && !output.has_rows() && !output.finished())
        {
            return Ok(None);
        }
        Ok(Some(output.finish()?))
    }

    pub fn divide(&mut self, position: &Position, depth: u8) -> Result<Divide, QueryError> {
        self.request(position, depth, Some(&position.command()))
    }

    /// Deliberately omit "position" so resetting the board cannot mask a change.
    pub fn current(&mut self, expected: &Position, depth: u8) -> Result<Divide, QueryError> {
        self.request(expected, depth, None)
    }

    pub fn replay(
        &mut self,
        parent: &Position,
        mv: &str,
        child: &Position,
        depth: u8,
    ) -> Result<Divide, QueryError> {
        self.request(
            child,
            depth,
            Some(&format!("{} moves {mv}", parent.command())),
        )
    }

    fn request(
        &mut self,
        position: &Position,
        depth: u8,
        load: Option<&str>,
    ) -> Result<Divide, QueryError> {
        let started = Instant::now();
        if let Some(command) = load {
            self.send(command)?;
            self.ready(started)
                .map_err(|e| e.context("Engine rejected the position or failed to synchronise"))?;
        }
        loop {
            let cmd = match self.command {
                PerftCommand::Auto | PerftCommand::Divide => format!("divide {depth}"),
                PerftCommand::Perft => format!("go perft {depth}"),
            };
            self.send(&cmd)?;
            self.send("isready")?;
            let result = self
                .read_divide(started, position)
                .map_err(|e| e.context(format_args!("{} after '{cmd}'", self.name)))?;
            if let Some(divide) = result {
                if matches!(self.command, PerftCommand::Auto) {
                    self.command = PerftCommand::Divide;
                }
                return Ok(divide);
            }
            if !matches!(self.command, PerftCommand::Auto) {
                return Err(format!(
                    "{} returned no divide rows or explicit zero total for '{cmd}'",
                    self.name
                )
                .into());
            }
            self.command = PerftCommand::Perft;
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.send("quit");
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(250) {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
