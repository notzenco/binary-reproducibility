mod experiment;

use bytewhy::{
    Options, Report, compare_files, compare_files_streaming, verify_files, verify_files_streaming,
};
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

  bytewhy [compare] [--stream] [--json | --html | --markdown] [--paths] [--bytes] [--] A B
  bytewhy verify [--stream] [--json | --html | --markdown] [--paths] [--bytes]
                 [--require-unchanged-code] --before A B --after A2 B2
  bytewhy demo [--linked] [--target TRIPLE] [--paths] [--bytes] NEW_DIRECTORY

All files use bounded reads. --stream raises the 256 MiB guard to 1 TiB.
Default output hides paths and byte previews. --bytes includes up to 16 bytes
per side of each retained interval. Offsets are zero-based, end exclusive.
Use -- before names that look like options or subcommands.
Compare exits 0 identical, 1 different, 2 error. Verify uses the after pair
for the same exit codes. --require-unchanged-code also exits 1 if either
code check changes or is unavailable. --markdown writes a CI summary and
rejects --paths and --bytes. Only demo builds. Demo exits 0 on completion,
even if mapped bytes still differ. Demo uses a pinned compiler and an installed
Apple Silicon macOS or x86-64/AArch64 Linux target. --linked builds executables
using native cc on macOS or GNU Linux, or rust-lld for x86-64 Linux musl.
No compared file is executed."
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
    let mut stream = false;
    let mut require_code = false;
    let mut linked = false;
    let mut command = "compare";
    let mut target = None;
    let mut before = None;
    let mut after = None;
    let mut literal = false;
    let mut args = env::args_os().skip(1).enumerate();
    while let Some((index, arg)) = args.next() {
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
            Some("demo") if index == 0 => command = "demo",
            Some("--linked") if command == "demo" && !linked => linked = true,
            Some("--target") if command == "demo" && target.is_none() => {
                target = Some(args.next().ok_or(HELP)?.1.into_string().map_err(|_| HELP)?);
            }
            Some("compare") if index == 0 => (),
            Some("verify") if index == 0 => command = "verify",
            Some(flag @ ("--before" | "--after")) if command == "verify" => {
                let pair = if flag == "--before" {
                    &mut before
                } else {
                    &mut after
                };
                if pair.is_some() {
                    return Err(HELP.into());
                }
                let mut take = || args.next().map(|(_, s)| PathBuf::from(s)).ok_or(HELP);
                *pair = Some([take()?, take()?]);
            }
            Some("--stream") if command != "demo" => stream = true,
            Some("--require-unchanged-code") if command == "verify" => require_code = true,
            Some("--paths") => opts.paths = true,
            Some("--bytes") => opts.bytes = true,
            Some("--json") if format.is_none() => format = Some("json"),
            Some("--html") if format.is_none() => format = Some("html"),
            Some("--markdown") if format.is_none() => format = Some("markdown"),
            Some(s) if s.starts_with('-') => return Err(HELP.into()),
            _ => paths.push(arg.into()),
        }
    }
    if format == Some("markdown") && (opts.paths || opts.bytes) {
        return Err("--markdown cannot include --paths or --bytes".into());
    }
    let (report, code) = match (command, paths.as_slice()) {
        ("demo", [dir]) if format.is_none() => {
            (experiment::run(dir, target.as_deref(), opts, linked)?, 0)
        }
        ("compare", [a, b]) => {
            let compare = if stream {
                compare_files_streaming
            } else {
                compare_files
            };
            let pair = compare(a, b, opts)?;
            let code = u8::from(!pair.identical);
            (Report::pair(pair), code)
        }
        ("verify", []) => {
            let old = before.as_ref().ok_or(HELP)?;
            let new = after.as_ref().ok_or(HELP)?;
            let verify = if stream {
                verify_files_streaming
            } else {
                verify_files
            };
            let mut report = verify(
                old.each_ref().map(PathBuf::as_path),
                new.each_ref().map(PathBuf::as_path),
                opts,
            )?;
            let failed_gate = require_code
                && report
                    .verification
                    .as_mut()
                    .expect("verification result")
                    .require_unchanged_code()
                    != bytewhy::verify::CodeGate::Passed;
            let code = u8::from(failed_gate || !report.comparisons[1].identical);
            (report, code)
        }
        _ => return Err(HELP.into()),
    };
    let text = match format {
        Some("json") => report.json()?,
        Some("html") => report.html()?,
        Some("markdown") => report.markdown(),
        _ => report.terminal(),
    };
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(code)
}
