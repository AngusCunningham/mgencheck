use std::io::{BufRead, BufReader, Write};
use std::process::{self, Child, ChildStdin, Command, Stdio};

pub struct Engine {
    path: String,
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
}

impl Engine {
    pub fn new(executable: String) -> Self {
        let mut child = Command::new(&executable)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("Failed to start engine");

        let stdout = child.stdout.take().expect("Failed to capture stdout");
        let stdin = child.stdin.take().expect("Failed to capture stdin");

        let reader = BufReader::new(stdout);

        Self {
            path: executable,
            child,
            stdin,
            reader,
        }
    }

    pub fn send(&mut self, cmd: &str) {
        writeln!(self.stdin, "{}", cmd).expect("Failed to write to engine stdin");

        self.stdin.flush().expect("Failed to flush stdin");
    }

    pub fn read_line(&mut self) -> Option<String> {
        let mut buf = String::new();

        match self.reader.read_line(&mut buf) {
            Ok(0) => None, // engine closed
            Ok(_) => Some(buf.trim().to_string()),
            Err(_) => None,
        }
    }

    pub fn wait_for(&mut self, target: &str) -> Vec<String> {
        let mut lines = Vec::new();
        let mut buf = String::new();

        loop {
            let buf = self.read_line().expect("Engine disconnected");
            if buf == target {
                break;
            }
            lines.push(buf);
        }

        lines
    }

    pub fn collect_lines(&mut self, target: &str) -> Vec<String> {
        let mut lines = Vec::new();
        let mut buf = String::new();

        loop {
            buf.clear();

            match self.reader.read_line(&mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let line = buf.trim().to_string();
                    if !line.is_empty() {
                        lines.push(line);
                    }
                }
                Err(_) => break,
            }

            // IMPORTANT: break immediately if no more buffered data
            if let Ok(available) = self.reader.fill_buf() {
                if available.is_empty() {
                    break;
                }
            }
        }

        lines
    }
}
