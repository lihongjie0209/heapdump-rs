//! Retain a static C++ runtime for the bundled DuckDB on GNU/Linux.
use std::{env, path::Path, process::Command};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=CXX");
    println!("cargo:rerun-if-env-changed=DUCKDB_STATIC");
    println!("cargo:rerun-if-env-changed=DUCKDB_LIB_DIR");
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
    if env::var_os("CARGO_FEATURE_BUNDLED").is_none()
        && env::var("DUCKDB_STATIC").is_ok_and(|v| v != "0")
    {
        let directory = env::var("DUCKDB_LIB_DIR")?;
        let path = Path::new(&directory);
        if !path.join("libcore_functions_extension.a").is_file() {
            return Err("the matching static core_functions extension is required".into());
        }
        let output = env::var("OUT_DIR")?;
        let source = Path::new(&output).join("static_extensions.cpp");
        std::fs::write(
            &source,
            r#"
#include "duckdb_static_extension.h"
extern "C" int32_t duckdb_extension_core_functions_describe(duckdb_extension_descriptor *);
static void heap_register_extensions() {
    (void)duckdb_register_static_extension(duckdb_extension_core_functions_describe);
}
#if defined(_MSC_VER)
#pragma section(".CRT$XCU",read)
__declspec(allocate(".CRT$XCU")) void (*heap_extension_initializer)() = heap_register_extensions;
#else
__attribute__((constructor,used)) static void heap_extension_initializer() { heap_register_extensions(); }
#endif
"#,
        )?;
        cc::Build::new()
            .cpp(true)
            .include(path)
            .file(source)
            .cargo_metadata(false)
            .flag_if_supported("-std=c++17")
            .compile("heap_duckdb_register");
        println!("cargo:rustc-link-search=native={output}");
        println!("cargo:rustc-link-search=native={directory}");
        println!("cargo:rustc-link-lib=static:+whole-archive=heap_duckdb_register");
        println!("cargo:rustc-link-lib=static=core_functions_extension");
    }
    Ok(())
}
