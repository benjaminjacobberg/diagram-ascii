//! Command line interface: reads a diagram from a file or stdin and
//! renders it to stdout (or `--output`). Exit codes: 0 success, 1 parse
//! error, 2 usage/IO errors.
//!
//! How an invocation flows through the crate:
//!
//! ```text
//!   ┌──────┐
//!   │main()│
//!   └──────┘
//!       └─┐
//!         ▼
//!    ┌────────┐
//!    │cli::run│
//!    └────────┘
//!         └────────┐
//!                  ▼
//!        ┌──────────────────┐
//!        │Args::parse (clap)│
//!        └──────────────────┘
//!                  └────┐
//!                       ▼
//!                 ┌──────────┐
//!                 │read_input│
//!                 └──────────┘
//!                  └───── file or stdin ─────┐
//!                 ▼─────────┘ IO error       ▼
//!             ┌──────┐           ┌───────────────────────┐
//!             │exit 2│           │pipeline::render_string│
//!             └──────┘           └───────────────────────┘
//!                                 └───────── art, warnings ─────────┐
//!                                    ▼── ParseError ────┘           ▼
//!                                ┌──────┐    ┌─────────────────────────────────────────────┐
//!                                │exit 1│    │warnings to stderr; art to stdout or --output│
//!                                └──────┘    └─────────────────────────────────────────────┘
//!                                                             ┌─────┘
//!                                                             ▼
//!                                                         ┌──────┐
//!                                                         │exit 0│
//!                                                         └──────┘
//! ```

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

use pipeline::diagram::Direction;
use pipeline::error::Warnings;
use pipeline::{render_string, Options};

#[derive(Parser)]
#[command(
    name = "diagram-ascii",
    version,
    about = "Convert text diagrams (Mermaid) to ASCII/Unicode character art"
)]
struct Args {
    /// Input diagram file (reads stdin when omitted or "-")
    file: Option<PathBuf>,
    /// Force the input format
    #[arg(short, long, value_enum, default_value_t = FormatArg::Auto)]
    format: FormatArg,
    /// Use ASCII-only characters (- | + v ^ < >) instead of Unicode box drawing
    #[arg(short, long)]
    ascii: bool,
    /// Override the flowchart direction
    #[arg(short, long, value_enum)]
    direction: Option<DirArg>,
    /// Wrap labels at N display columns
    #[arg(short, long, value_name = "N")]
    wrap: Option<usize>,
    /// Write output to FILE instead of stdout
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Downgrade recoverable parse errors to warnings
    #[arg(long)]
    lenient: bool,
}

#[derive(Copy, Clone, ValueEnum)]
enum FormatArg {
    Auto,
    Mermaid,
}

#[derive(Copy, Clone, ValueEnum)]
enum DirArg {
    #[value(name = "TD")]
    Td,
    #[value(name = "TB", alias = "tb")]
    Tb,
    #[value(name = "LR", alias = "lr")]
    Lr,
    #[value(name = "RL", alias = "rl")]
    Rl,
    #[value(name = "BT", alias = "bt")]
    Bt,
}

impl DirArg {
    fn to_dir(self) -> Direction {
        match self {
            DirArg::Td | DirArg::Tb => Direction::Td,
            DirArg::Lr => Direction::Lr,
            DirArg::Rl => Direction::Rl,
            DirArg::Bt => Direction::Bt,
        }
    }
}

/// Entry point returning the process exit code.
pub fn run() -> ExitCode {
    let args = Args::parse();
    let src = match read_input(&args.file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let mut warnings = Warnings::default();
    let opts = Options {
        ascii: args.ascii,
        wrap: args.wrap,
        lenient: args.lenient,
        direction: args.direction.map(|d| d.to_dir()),
    };
    match render_string(&src, &opts, &mut warnings) {
        Ok(out) => {
            for w in warnings.iter() {
                eprintln!("warning: {w}");
            }
            match &args.output {
                Some(path) => {
                    if let Err(e) = fs::write(path, &out) {
                        eprintln!("error: cannot write {}: {e}", path.display());
                        return ExitCode::from(2);
                    }
                }
                None => println!("{out}"),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn read_input(path: &Option<PathBuf>) -> Result<String, String> {
    match path {
        None => read_stdin(),
        Some(p) if p.as_os_str() == "-" => read_stdin(),
        Some(p) => fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p.display())),
    }
}

fn read_stdin() -> Result<String, String> {
    let mut s = String::new();
    std::io::stdin()
        .read_to_string(&mut s)
        .map_err(|e| format!("cannot read stdin: {e}"))?;
    Ok(s)
}
