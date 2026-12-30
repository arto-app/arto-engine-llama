//! Release tasks of this repository.

mod executable;
mod manifest;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [command, version, dist] = args.as_slice() else {
        eprintln!("usage: xtask manifest <version> <dist directory>");
        return ExitCode::from(2);
    };
    if command != "manifest" {
        eprintln!("unknown task: {command}");
        return ExitCode::from(2);
    }
    match write(version, Path::new(dist)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn write(version: &str, dist: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = manifest::build(version, dist)?;
    let mut text = serde_json::to_string_pretty(&manifest)?;
    text.push('\n');
    std::fs::write(dist.join(manifest::FILE_NAME), text)?;
    Ok(())
}
