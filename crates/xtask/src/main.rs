//! `cargo xtask web [--release] [--out DIR]` builds the browser version of the
//! editor without needing any globally installed tool.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("web") => {
            if let Err(e) = web(&args[1..]) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("usage: cargo xtask web [--release] [--out DIR]");
            std::process::exit(2);
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/xtask lives two levels down")
        .to_path_buf()
}

fn web(args: &[String]) -> Result<(), String> {
    let release = args.iter().any(|a| a == "--release");
    let root = workspace_root();
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("dist"));
    let profile = if release { "web-release" } else { "web-dev" };

    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(&cargo)
        .current_dir(&root)
        .args([
            "build",
            "-p",
            "mdxl-app",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .args([
            "--no-default-features",
            "--features",
            "web",
            "--profile",
            profile,
        ])
        .status()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !status.success() {
        return Err("building the app for wasm32 failed".into());
    }

    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let wasm = target
        .join("wasm32-unknown-unknown")
        .join(profile)
        .join("mdxl-app.wasm");
    if !wasm.exists() {
        return Err(format!("{} was not produced", wasm.display()));
    }
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen
        .input_path(&wasm)
        .out_name("mdxl")
        .web(true)
        .map_err(|e| e.to_string())?
        .typescript(false)
        .generate(&out)
        .map_err(|e| format!("wasm-bindgen: {e:#}"))?;

    let assets = root.join("crates/mdxl-app/assets");
    for name in ["index.html", "favicon.svg", "manifest.webmanifest"] {
        let from = assets.join(name);
        if from.exists() {
            std::fs::copy(&from, out.join(name)).map_err(|e| format!("copying {name}: {e}"))?;
        }
    }
    println!("built {}", out.display());
    Ok(())
}
