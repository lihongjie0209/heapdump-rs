"""Developer-only timing probes applied to a temporary checkout, never product files."""
from pathlib import Path
import re

HELPER = r'''
fn heap_profile_stage(label: &str, started: std::time::Instant) {
    let elapsed = started.elapsed().as_secs_f64();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let memory: Vec<_> = status.lines().filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmHWM:")).collect();
    eprintln!("HEAP_PROFILE_STAGE\t{}\t{:.9}\t{}", label, elapsed, memory.join("\t"));
}
'''


def replace_once(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f'Expected one source anchor, found {text.count(old)}: {old[:90]}')
    return text.replace(old,new)


def instrument(root):
    parser = root/'crates/heap-parser/src/lib.rs'
    s=parser.read_text()
    s=replace_once(s,'    let mut raw_snapshots = Vec::new();','    let profile_scan = std::time::Instant::now();\n    let mut raw_snapshots = Vec::new();')
    s=replace_once(s,'    let mut snapshots = Vec::new();','    heap_profile_stage("parser_scan_records", profile_scan);\n    let profile_materialize = std::time::Instant::now();\n    let mut snapshots = Vec::new();')
    s=replace_once(s,'    Ok(HeapDump { header, snapshots })','    heap_profile_stage("parser_materialize_snapshots", profile_materialize);\n    Ok(HeapDump { header, snapshots })')
    s=replace_once(s,'    let mut field_cache: BTreeMap<u64, Vec<(u64, u64, u8)>> = BTreeMap::new();','    let profile_instances = std::time::Instant::now();\n    let mut field_cache: BTreeMap<u64, Vec<(u64, u64, u8)>> = BTreeMap::new();')
    s=replace_once(s,'    input.reset_limit();\n    // Primitive array records omit the class ID.', '    heap_profile_stage("parser_decode_instance_fields_and_edges", profile_instances);\n    input.reset_limit();\n    // Primitive array records omit the class ID.')
    s=replace_once(s,'    populate_strings(input, header, &mut result, cancelled)?;','    let profile_strings = std::time::Instant::now();\n    populate_strings(input, header, &mut result, cancelled)?;\n    heap_profile_stage("parser_populate_strings", profile_strings);')
    parser.write_text(s+HELPER)
    analyzer=root/'crates/heap-analyzer/src/lib.rs';s=analyzer.read_text()
    for anchor,label in [
        ('    let histogram = histogram(snapshot, &mut control, &mut warnings)?;','analyzer_histogram'),
        ('    let graph = Graph::build(snapshot, options, &mut control, &mut warnings)?;','analyzer_dense_graph_csr'),
        ('    let tree = dominators(&graph, &mut control)?;','analyzer_dominators_total')]:
        s=replace_once(s,anchor,'    let profile_started = std::time::Instant::now();\n'+anchor+f'\n    heap_profile_stage("{label}", profile_started);')
    s=replace_once(s,'    let mut retained = vec![0_u64; tree.vertex.len()];','    let profile_retained = std::time::Instant::now();\n    let mut retained = vec![0_u64; tree.vertex.len()];')
    s=replace_once(s,'    let mut reachable = Vec::with_capacity(tree.vertex.len().saturating_sub(2));','    heap_profile_stage("analyzer_retained_accumulate", profile_retained);\n    let profile_maps = std::time::Instant::now();\n    let mut reachable = Vec::with_capacity(tree.vertex.len().saturating_sub(2));')
    s=replace_once(s,'    control.finish()?;\n    Ok(AnalysisResult {','    heap_profile_stage("analyzer_result_btree_maps", profile_maps);\n    control.finish()?;\n    Ok(AnalysisResult {')
    s=replace_once(s,'    let virtual_root = graph.ids.len();','    let profile_dfs = std::time::Instant::now();\n    let virtual_root = graph.ids.len();')
    s=replace_once(s,'    let length = vertex.len();','    heap_profile_stage("analyzer_dfs", profile_dfs);\n    let profile_lt = std::time::Instant::now();\n    let length = vertex.len();')
    s=replace_once(s,'    Ok(DominatorTree {','    heap_profile_stage("analyzer_lt_semi_and_idom", profile_lt);\n    Ok(DominatorTree {')
    analyzer.write_text(s+HELPER)
    store=root/'crates/heap-store/src/lib.rs';s=store.read_text()
    s=replace_once(s,'        self.conn.execute_batch(SCHEMA)?;', '''        let profile_schema = std::time::Instant::now();
        let profile_defer = std::env::var_os("HEAP_PROFILE_DEFER_SECONDARY_INDEXES").is_some();
        let profile_indexes = SCHEMA.lines().filter(|line| line.starts_with("CREATE INDEX ")).collect::<Vec<_>>().join("\n");
        if profile_defer {
            let schema = SCHEMA.lines().filter(|line| !line.starts_with("CREATE INDEX ")).collect::<Vec<_>>().join("\n");
            self.conn.execute_batch(&schema)?;
        } else {
            self.conn.execute_batch(SCHEMA)?;
        }
        heap_profile_stage("store_schema", profile_schema);''')
    s=replace_once(s,'                self.import_snapshot(', '                let profile_append = std::time::Instant::now();\n                self.import_snapshot(')
    s=replace_once(s,'                let options = AnalysisOptions::default();','                heap_profile_stage("store_import_snapshot_includes_append_flush", profile_append);\n                let options = AnalysisOptions::default();\n                let profile_analyze = std::time::Instant::now();')
    s=replace_once(s,'                self.save_analysis(index as u64, false, &analysis)?;','                heap_profile_stage("store_internal_analysis", profile_analyze);\n                let profile_save = std::time::Instant::now();\n                self.save_analysis(index as u64, false, &analysis)?;\n                heap_profile_stage("store_save_analysis_append_flush", profile_save);')
    s=replace_once(s,'            self.conn\n                .execute("UPDATE metadata SET value=\'ready\' WHERE key=\'state\'", [])?;', '''            if profile_defer {
                let started = std::time::Instant::now();
                self.conn.execute_batch(&profile_indexes)?;
                heap_profile_stage("store_deferred_secondary_indexes", started);
            }
            self.conn
                .execute("UPDATE metadata SET value='ready' WHERE key='state'", [])?;''')
    s=replace_once(s,'        match result {\n            Ok(()) => self.conn.execute_batch("COMMIT; CHECKPOINT;")?,', '''        match result {
            Ok(()) => {
                let started = std::time::Instant::now();
                self.conn.execute_batch("COMMIT;")?;
                heap_profile_stage("store_commit", started);
                let started = std::time::Instant::now();
                self.conn.execute_batch("CHECKPOINT;")?;
                heap_profile_stage("store_checkpoint", started);
            },''')
    s=replace_once(s,'                    serde_json::to_string(&object.fields)?,','                    if profile_skip_object_json { String::new() } else { serde_json::to_string(&object.fields)? },')
    marker='''        self.conn.execute(
            "INSERT INTO snapshots VALUES (?,?)",'''
    s=replace_once(s,marker,'''        let profile_skip_object_json = std::env::var_os("HEAP_PROFILE_SKIP_OBJECT_FIELDS_JSON").is_some();
'''+marker)
    # Every appender receives an individual wall timer including its flush. This
    # does not separate nested ART work until COMMIT; CPU sampling covers that.
    matches=list(re.finditer(r'let mut a = self\.conn\.appender\("([a-z_]+)"\)\?;',s))
    for match in reversed(matches):
        start=match.start();end=s.index('a.flush()?;',match.end())+len('a.flush()?;')
        block=s[start:end]
        block='let profile_table = std::time::Instant::now();\n            '+block+f'\n            heap_profile_stage("store_append_{match.group(1)}", profile_table);'
        s=s[:start]+block+s[end:]
    store.write_text(s+HELPER)
