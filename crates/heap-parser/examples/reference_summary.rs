//! Independent differential-test adapter. Only summaries are serialized.
use std::path::Path;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: reference_summary DUMP.hprof")?;
    let dump = heap_parser::parse_file(Path::new(&path))?;
    let snapshot = dump.snapshots.first().ok_or("no snapshot")?;
    let mut fixture_classes = Vec::new();
    for class in snapshot
        .classes
        .values()
        .filter(|c| c.name.starts_with("DumpFixture"))
    {
        let instances: Vec<_> = snapshot
            .objects
            .values()
            .filter(|o| o.class_id == class.id && o.kind != "class")
            .map(|o| {
                let number = o
                    .fields
                    .iter()
                    .find(|f| f.name == "number")
                    .map(|f| f.value.value.clone());
                serde_json::json!({"id":o.id.to_string(),"number":number})
            })
            .collect();
        fixture_classes.push(
            serde_json::json!({"name":class.name,"count":instances.len(),"instances":instances}),
        );
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({"classes":snapshot.classes.len(),
        "objects":snapshot.objects.values().filter(|o|o.kind!="class").count(),"fixture_classes":fixture_classes}))?
    );
    Ok(())
}
