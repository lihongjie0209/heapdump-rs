//! Differential-test adapter over compact facts and lazy field pages.
use heap_model::compact::ObjectKind;
use std::fs::File;
use std::path::Path;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: compact_reference_summary DUMP.hprof")?;
    let dump = heap_parser::compact::scan_file_with_control(Path::new(&path), &|| false)?;
    let snapshot = dump.snapshots.first().ok_or("no snapshot")?;
    let mut source = File::open(&path)?;
    let mut fixture_classes = Vec::new();
    for class in snapshot
        .metadata
        .classes
        .values()
        .filter(|c| c.name.starts_with("DumpFixture"))
    {
        let mut instances = Vec::new();
        for object in snapshot
            .objects
            .iter()
            .filter(|o| o.class_address() == Some(class.id) && o.kind != ObjectKind::Class)
        {
            let fields = heap_parser::compact::read_fields(
                &mut source,
                &dump.header,
                &snapshot.metadata,
                &object.to_fact(),
                0,
                1000,
            )?;
            let number = fields
                .iter()
                .find(|field| field.name == "number")
                .map(|field| field.value.value.clone());
            instances.push(serde_json::json!({"id":object.address.to_string(),"number":number}));
        }
        fixture_classes.push(
            serde_json::json!({"name":class.name,"count":instances.len(),"instances":instances}),
        );
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"classes":snapshot.metadata.classes.len(),
        "objects":snapshot.objects.iter().filter(|o|o.kind!=ObjectKind::Class).count(),"fixture_classes":fixture_classes})
        )?
    );
    Ok(())
}
