//! Retain a static C++ runtime for the bundled DuckDB on GNU/Linux.
use std::{env, path::Path, process::Command};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=CXX");
    if env::var("CARGO_CFG_TARGET_OS")? == "linux" && env::var("CARGO_CFG_TARGET_ENV")? == "gnu" {
        let output = Command::new("c++")
            .arg("-print-file-name=libstdc++.a")
            .output()?;
        if !output.status.success() {
            return Err("cannot locate static C++ runtime".into());
        }
        let archive = String::from_utf8(output.stdout)?;
        let path = Path::new(archive.trim());
        if !path.is_file() {
            return Err("static libstdc++.a is required for standalone GNU/Linux builds".into());
        }
        if let Some(parent) = path.parent() {
            println!("cargo:rustc-link-search=native={}", parent.display());
        }
        println!("cargo:rustc-link-lib=static=stdc++");
    }
    Ok(())
}
