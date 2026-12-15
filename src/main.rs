mod experiment;

use bytewhy::{Options, Report, compare_files};
use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = concat!(
    "bytewhy ",
    env!("CARGO_PKG_VERSION"),
    "  •  Compare two local files without running them

  bytewhy [--json | --html] [--paths] [--bytes] [--] A B
  bytewhy demo [--paths] [--bytes] NEW_DIRECTORY

Default output hides paths and byte previews. --bytes includes up to 16 bytes
per side of each retained interval. Offsets are zero-based, end exclusive.
Use -- before names that look like options or the demo subcommand.
Compare exits 0 identical, 1 different, 2 error. Demo exits 0 on completion,
even if mapped bytes still differ. Demo requires the pinned Apple Silicon host."
);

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
    let mut demo = false;
    let mut literal = false;
    for (index, arg) in env::args_os().skip(1).enumerate() {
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
            Some("demo") if index == 0 => demo = true,
            Some("--paths") => opts.paths = true,
            Some("--bytes") => opts.bytes = true,
            Some("--json") if format.is_none() => format = Some("json"),
            Some("--html") if format.is_none() => format = Some("html"),
            Some(s) if s.starts_with('-') => return Err(HELP.into()),
            _ => paths.push(arg.into()),
        }
    }
    let (text, code) = match (demo, paths.as_slice()) {
        (true, [dir]) if format.is_none() => (experiment::run(dir, opts)?.terminal(), 0),
        (false, [a, b]) => {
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
