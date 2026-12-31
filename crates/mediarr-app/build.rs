//! Tracks the compiled web interface so a frontend rebuild also rebuilds the binary.

use std::{path::Path, process::ExitCode};

fn main() -> ExitCode {
    let dist = Path::new("../../frontend/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    if dist.join("index.html").is_file() {
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "frontend/dist/index.html is missing. Run `npm ci` and `npm run build` in frontend/ first."
    );
    ExitCode::FAILURE
}
