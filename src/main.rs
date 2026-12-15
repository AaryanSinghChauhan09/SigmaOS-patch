// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! sigmaos-patch — apply unified diffs.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use sigmaos_patch::apply_file;

const USAGE: &str = "usage: sigmaos-patch [options] <patchfile>\n\
         \x20 options:\n\
         \x20  -d DIR   apply under DIR (default: current directory)\n\
         \x20  -p N    strip N leading path components (default 1, a/ b/)\n\
         \x20  --dry-run  check applicability without writing\n\
         \x20  -R        reverse the patch";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut root = PathBuf::from(".");
    let mut dry = false;
    let mut strip = 1usize;
    let mut patch_file: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-d" => {
                i += 1;
                root = args.get(i).map(PathBuf::from).unwrap_or_else(|| usage());
            }
            "-p" => {
                i += 1;
                strip = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(1);
            }
            "--dry-run" => dry = true,
            "-R" | "--reverse" => {
                eprintln!("sigmaos-patch: -R not yet supported");
                return ExitCode::FAILURE;
            }
            "-h" | "--help" => help(),
            a if !a.starts_with('-') && patch_file.is_none() => patch_file = Some(a.to_string()),
            _ => usage(),
        }
        i += 1;
    }
    let Some(pf) = patch_file else { usage() };

    match apply_file(&PathBuf::from(&pf), &root, dry, strip) {
        Ok(report) => {
            for r in &report {
                println!("{r}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("sigmaos-patch: {e}");
            ExitCode::FAILURE
        }
    }
}
