//! Read the same machine roots used by the service, without starting it.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use pi_argonauts::{Config, paths::Roots};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    const USAGE: &str = "usage: pi-argonauts-paths --config <main-file> | --paths <dependency-roots-file>";
    let option = args.next().context(USAGE)?;
    let file = PathBuf::from(args.next().context(USAGE)?);
    if args.next().is_some() {
        bail!(USAGE);
    }
    let roots = match option.to_str() {
        Some("--config") => Config::load(&file)?.roots,
        Some("--paths") => Roots::load(&file)?,
        _ => bail!(USAGE),
    };
    let stdout = std::io::stdout();
    serde_json::to_writer(stdout.lock(), &roots).context("写入路径根 JSON 失败")?;
    Ok(())
}
