use bytewhy::{Options, Report, compare_files};
use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "\
bytewhy 0.1.0  •  Compare two local files without running them

  bytewhy [--json | --html] [--paths] [--bytes] [--] A B

Default output hides paths and byte previews. --bytes includes up to 16 bytes
per side of each retained interval. Offsets are zero-based, end exclusive.
Use -- before names that look like options.
Compare exits 0 identical, 1 different, 2 error.";

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("bytewhy: {e}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<u8, Box<dyn Error>> {
    let mut opts = Options::default();
    let mut paths = Vec::<PathBuf>::new();
    let mut format = None;
    let mut literal = false;
    for arg in env::args_os().skip(1) {
        if literal {
            paths.push(arg.into());
            continue;
        }
        match arg.to_str() {
            Some("--") => literal = true,
            Some("--help" | "-h") => {
                println!("{HELP}");
                return Ok(0);
            }
            Some("--version") => {
                println!("bytewhy {}", env!("CARGO_PKG_VERSION"));
                return Ok(0);
            }
            Some("--paths") => opts.paths = true,
            Some("--bytes") => opts.bytes = true,
            Some("--json") if format.is_none() => format = Some("json"),
            Some("--html") if format.is_none() => format = Some("html"),
            Some(s) if s.starts_with('-') => return Err(HELP.into()),
            _ => paths.push(arg.into()),
        }
    }
    let (text, code) = match paths.as_slice() {
        [a, b] => {
            let pair = compare_files(a, b, opts)?;
            let code = u8::from(!pair.identical);
            let report = Report::pair(pair);
            let text = match format {
                Some("json") => report.json()?,
                Some("html") => report.html()?,
                _ => report.terminal(),
            };
            (text, code)
        }
        _ => return Err(HELP.into()),
    };
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(code)
}
