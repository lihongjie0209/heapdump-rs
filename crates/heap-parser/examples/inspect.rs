//! Development helper; the final product CLI lives in heap-cli.
use std::path::Path;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: inspect DUMP.hprof")?;
    let dump = heap_parser::parse_file(Path::new(&path))?;
    let summaries:Vec<_>=dump.snapshots.iter().map(|s|serde_json::json!({"classes":s.classes.len(),"objects":s.objects.len(),"edges":s.references.len(),"roots":s.roots.len(),"warnings":s.warnings,"dangling_examples":s.references.iter().filter(|r| !s.objects.contains_key(&r.target)).take(12).collect::<Vec<_>>()})).collect();
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"header":dump.header,"snapshots":summaries})
        )?
    );
    Ok(())
}
