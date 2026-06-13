use std::io::{self, BufRead, Write};

pub fn input_prompt(prompt: &str) -> io::Result<String> {
    let mut output = io::stdout();
    let mut input = io::stdin().lock();
    let mut buffer = String::new();

    write!(output, "{}", prompt)?;
    output.flush()?;

    input.read_line(&mut buffer)?;
    trim_newline(&mut buffer);

    Ok(buffer)
}

pub fn send_command(child: &mut std::process::Child, cmd: &str) {
    if let Some(stdin) = child.stdin.as_mut() {
        writeln!(stdin, "{}", cmd).expect("Failed to write to engine");
    }
}

fn trim_newline(buffer: &mut String) {
    let len = buffer.trim_end().len();
    buffer.truncate(len);
}
