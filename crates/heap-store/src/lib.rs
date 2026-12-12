//! Self-contained, versioned per-dump DuckDB storage.
//!
//! The original dump is used only during import. Object metadata, references,
//! primitive array bytes and derived analyses are committed to the database.

mod arrays;
mod ir;
mod queries;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use duckdb::{Connection, params};
use heap_model::{AnalysisOptions, AnalysisResult, HeapDump, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// On-disk schema version. Unsupported versions are rejected rather than rebuilt.
pub const SCHEMA_VERSION: u32 = 1;
const CHUNK_BYTES: usize = 64 * 1024;

/// Import metadata retained independently of the source file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseMetadata {
    /// Persistent schema version.
    pub schema_version: u32,
    /// Original display filename, not a runtime dependency.
    pub source_name: String,
    /// Content SHA-256 supplied by the importer.
    pub source_sha256: String,
    /// Source byte length.
    pub source_size: u64,
    /// Number of isolated heap snapshots.
    pub snapshot_count: usize,
}

/// Errors exposed by the storage/query boundary.
#[derive(Debug, Error)]
pub enum StoreError {
    /// An underlying database operation failed.
    #[error("database: {0}")]
    Database(#[from] duckdb::Error),
    /// Source/payload I/O failed.
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    /// Persisted data is malformed.
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Unsupported or inconsistent persistent data.
    #[error("invalid database: {0}")]
    InvalidDatabase(String),
    /// An input query parameter is invalid.
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    /// A requested snapshot, class or object is absent.
    #[error("not found: {0}")]
    NotFound(String),
    /// The import or analysis was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// A graph analysis failed.
    #[error("analysis: {0}")]
    Analysis(String),
}

/// One connection to a self-contained dump database.
///
/// DuckDB permits multiple connections within one process. Callers should not
/// concurrently mutate the same imported file from multiple CLI processes.
pub struct Database {
    conn: Connection,
    path: PathBuf,
}

impl Database {
    /// Create and fully checkpoint a new dump database.
    ///
    /// This never replaces an existing file. The CLI is responsible for choosing
    /// a temporary output and atomically publishing it after this succeeds.
    pub fn create(
        path: &Path,
        source: &Path,
        source_sha256: &str,
        dump: &HeapDump,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, StoreError> {
        if cancelled() {
            return Err(StoreError::Cancelled);
        }
        if path.exists() {
            return Err(StoreError::InvalidDatabase("output already exists".into()));
        }
        if dump.snapshots.is_empty() {
            return Err(StoreError::InvalidDatabase(
                "dump contains no snapshots".into(),
            ));
        }
        if !matches!(dump.header.id_size, 4 | 8) {
            return Err(StoreError::InvalidDatabase(
                "unsupported HPROF identifier size".into(),
            ));
        }
        let source_size = std::fs::metadata(source)?.len();
        let conn = Connection::open(path)?;
        let db = Self {
            conn,
            path: path.to_owned(),
        };
        db.configure()?;
        let result = db.import(source, source_sha256, source_size, dump, cancelled);
        if let Err(error) = result {
            // Do not leave a partially constructed file masquerading as a ready DB.
            drop(db);
            let _ = std::fs::remove_file(path);
            let mut wal = path.as_os_str().to_os_string();
            wal.push(".wal");
            let _ = std::fs::remove_file(PathBuf::from(wal));
            return Err(error);
        }
        Ok(db)
    }

    /// Open an existing compatible database without consulting the original dump.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if !path.is_file() {
            return Err(StoreError::NotFound(format!("database {}", path.display())));
        }
        let db = Self {
            conn: Connection::open(path)?,
            path: path.to_owned(),
        };
        db.configure()?;
        let metadata = db.metadata()?;
        if metadata.schema_version != SCHEMA_VERSION {
            return Err(StoreError::InvalidDatabase(format!(
                "schema version {} is not supported (expected {})",
                metadata.schema_version, SCHEMA_VERSION
            )));
        }
        let ready: String =
            db.conn
                .query_row("SELECT value FROM metadata WHERE key='state'", [], |r| {
                    r.get(0)
                })?;
        if ready != "ready" {
            return Err(StoreError::InvalidDatabase("import is not complete".into()));
        }
        Ok(db)
    }

    /// Read the source identity and format version from the database.
    pub fn metadata(&self) -> Result<DatabaseMetadata, StoreError> {
        let text: String =
            self.conn
                .query_row("SELECT value FROM metadata WHERE key='metadata'", [], |r| {
                    r.get(0)
                })?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Run a supported domain query or a bounded read-only SQL SELECT.
    pub fn query(&self, name: &str, params: &Value) -> Result<Value, StoreError> {
        queries::query(self, name, params)
    }

    /// Compile and execute validated, storage-independent query algebra.
    pub fn execute_ir(
        &self,
        query: &heap_query::Query,
        params: &Value,
    ) -> Result<Value, StoreError> {
        ir::execute(self, query, params)
    }

    /// Path of this database, independent of its source dump.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn configure(&self) -> Result<(), StoreError> {
        self.conn.execute_batch("SET threads=2; SET memory_limit='1GB'; SET enable_external_access=false; SET autoinstall_known_extensions=false; SET autoload_known_extensions=false;")?;
        Ok(())
    }

    fn import(
        &self,
        source: &Path,
        sha: &str,
        size: u64,
        dump: &HeapDump,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), StoreError> {
        self.conn.execute_batch(SCHEMA)?;
        self.conn.execute_batch("BEGIN TRANSACTION")?;
        let result = (|| {
            let metadata = DatabaseMetadata {
                schema_version: SCHEMA_VERSION,
                source_name: source
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "dump".into()),
                source_sha256: sha.into(),
                source_size: size,
                snapshot_count: dump.snapshots.len(),
            };
            self.conn.execute(
                "INSERT INTO metadata VALUES ('metadata',?),('header',?),('state','building')",
                params![
                    serde_json::to_string(&metadata)?,
                    serde_json::to_string(&dump.header)?
                ],
            )?;
            let mut source_file = File::open(source)?;
            for (index, snapshot) in dump.snapshots.iter().enumerate() {
                check_cancel(cancelled)?;
                self.import_snapshot(
                    index as u64,
                    snapshot,
                    &mut source_file,
                    dump.header.id_size,
                    cancelled,
                )?;
                let options = AnalysisOptions::default();
                let analysis = heap_analyzer::analyze_with_control(snapshot, &options, cancelled)
                    .map_err(|e| {
                    if cancelled() {
                        StoreError::Cancelled
                    } else {
                        StoreError::Analysis(e.to_string())
                    }
                })?;
                self.save_analysis(index as u64, false, &analysis)?;
            }
            self.build_secondary_indexes(cancelled)?;
            check_cancel(cancelled)?;
            self.conn
                .execute("UPDATE metadata SET value='ready' WHERE key='state'", [])?;
            check_cancel(cancelled)?;
            Ok(())
        })();
        match result {
            Ok(()) => self.conn.execute_batch("COMMIT; CHECKPOINT;")?,
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        Ok(())
    }

    // Keep primary-key constraints live during appends, but build secondary
    // lookup indexes only after every snapshot and analysis row is present.
    // This stays in the import transaction, before state becomes ready.
    fn build_secondary_indexes(&self, cancelled: &dyn Fn() -> bool) -> Result<(), StoreError> {
        for statement in SECONDARY_INDEXES {
            check_cancel(cancelled)?;
            self.conn.execute_batch(statement)?;
            check_cancel(cancelled)?;
        }
        Ok(())
    }

    fn import_snapshot(
        &self,
        index: u64,
        snapshot: &Snapshot,
        file: &mut File,
        id_size: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO snapshots VALUES (?,?)",
            params![index, serde_json::to_string(&snapshot.warnings)?],
        )?;
        {
            let mut a = self.conn.appender("heap_classes")?;
            for class in snapshot.classes.values() {
                check_cancel(cancelled)?;
                a.append_row(params![
                    index,
                    class.id,
                    &class.name,
                    class.loader_id,
                    class.super_id,
                    class.instance_size,
                    serde_json::to_string(&class.fields)?,
                    serde_json::to_string(&class.static_fields)?
                ])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_objects")?;
            for object in snapshot.objects.values() {
                check_cancel(cancelled)?;
                a.append_row(params![
                    index,
                    object.id,
                    object.class_id,
                    &object.kind,
                    object.shallow_size,
                    object.file_offset,
                    object.array_length,
                    &object.primitive_type,
                    serde_json::to_string(&object.fields)?,
                    &object.display
                ])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_fields")?;
            for object in snapshot
                .objects
                .values()
                .filter(|object| object.kind != "class")
            {
                for (ordinal, field) in object.fields.iter().enumerate() {
                    a.append_row(params![
                        index,
                        object.id,
                        ordinal as u64,
                        &field.name,
                        field.declaring_class_id,
                        &field.value.type_name,
                        &field.value.value
                    ])?;
                }
            }
            for class in snapshot.classes.values() {
                for (ordinal, field) in class.static_fields.iter().enumerate() {
                    a.append_row(params![
                        index,
                        class.id,
                        ordinal as u64,
                        &field.name,
                        field.declaring_class_id,
                        &field.value.type_name,
                        &field.value.value
                    ])?;
                }
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_refs")?;
            for (seq, r) in snapshot.references.iter().enumerate() {
                if seq % 4096 == 0 {
                    check_cancel(cancelled)?;
                }
                a.append_row(params![
                    index,
                    seq as u64,
                    r.source,
                    r.target,
                    &r.label,
                    &r.strength
                ])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_roots")?;
            for (seq, r) in snapshot.roots.iter().enumerate() {
                a.append_row(params![
                    index,
                    seq as u64,
                    r.object_id,
                    &r.kind,
                    r.thread_serial,
                    r.frame_number
                ])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_threads")?;
            for thread in snapshot.threads.values() {
                a.append_row(params![
                    index,
                    thread.serial,
                    serde_json::to_string(thread)?
                ])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_frames")?;
            for frame in snapshot.frames.values() {
                a.append_row(params![index, frame.id, serde_json::to_string(frame)?])?;
            }
            a.flush()?;
        }
        {
            let mut a = self.conn.appender("heap_traces")?;
            for (serial, frames) in &snapshot.stack_traces {
                a.append_row(params![index, *serial, serde_json::to_string(frames)?])?;
            }
            a.flush()?;
        }
        // The byte representation is retained instead of one VARCHAR per element.
        let mut a = self.conn.appender("array_payloads")?;
        for object in snapshot
            .objects
            .values()
            .filter(|o| o.array_length.is_some())
        {
            check_cancel(cancelled)?;
            let (width, payload_offset) = arrays::payload_location(file, id_size, object)?;
            let length = object.array_length.unwrap_or(0);
            let mut start = 0_u64;
            file.seek(SeekFrom::Start(payload_offset))?;
            while start < length {
                check_cancel(cancelled)?;
                let count = (length - start).min((CHUNK_BYTES / width) as u64);
                let byte_count = usize::try_from(count)
                    .map_err(|_| StoreError::InvalidDatabase("array chunk overflow".into()))?
                    .checked_mul(width)
                    .ok_or_else(|| {
                        StoreError::InvalidDatabase("array byte count overflow".into())
                    })?;
                let mut bytes = vec![0; byte_count];
                file.read_exact(&mut bytes)?;
                a.append_row(params![index, object.id, start, count, width as u32, bytes])?;
                start += count;
            }
        }
        a.flush()?;
        Ok(())
    }

    fn save_analysis(
        &self,
        index: u64,
        weak: bool,
        result: &AnalysisResult,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO analysis_state VALUES (?,?,?)",
            params![index, weak, serde_json::to_string(&result.warnings)?],
        )?;
        let mut appender = self.conn.appender("heap_dominators")?;
        for id in &result.reachable {
            let parent = result.immediate_dominators.get(id).copied().flatten();
            let retained = result.retained_sizes.get(id).copied();
            appender.append_row(params![index, weak, *id, parent, retained])?;
        }
        appender.flush()?;
        Ok(())
    }

    fn ensure_analysis(&self, index: u64, weak: bool) -> Result<(), StoreError> {
        let count: u64 = self.conn.query_row(
            "SELECT count(*) FROM analysis_state WHERE snapshot_index=? AND include_weak=?",
            params![index, weak],
            |r| r.get(0),
        )?;
        if count != 0 {
            return Ok(());
        }
        let snapshot = queries::load_snapshot(self, index)?;
        let result = heap_analyzer::analyze(&snapshot, &AnalysisOptions { include_weak: weak })
            .map_err(|e| StoreError::Analysis(e.to_string()))?;
        self.conn.execute_batch("BEGIN TRANSACTION")?;
        match self.save_analysis(index, weak, &result) {
            Ok(()) => self.conn.execute_batch("COMMIT; CHECKPOINT;")?,
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        Ok(())
    }
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), StoreError> {
    if cancelled() {
        Err(StoreError::Cancelled)
    } else {
        Ok(())
    }
}

const SCHEMA: &str = r#"
CREATE TABLE metadata(key VARCHAR PRIMARY KEY,value VARCHAR NOT NULL);
CREATE TABLE snapshots(snapshot_index UBIGINT PRIMARY KEY,warnings VARCHAR NOT NULL);
CREATE TABLE heap_classes(snapshot_index UBIGINT,id UBIGINT,name VARCHAR,loader_id UBIGINT,super_id UBIGINT,instance_size UBIGINT,fields VARCHAR,static_fields VARCHAR,PRIMARY KEY(snapshot_index,id));
CREATE TABLE heap_objects(snapshot_index UBIGINT,id UBIGINT,class_id UBIGINT,kind VARCHAR,shallow_size UBIGINT,file_offset UBIGINT,array_length UBIGINT,primitive_type VARCHAR,fields VARCHAR,display VARCHAR,PRIMARY KEY(snapshot_index,id));
CREATE TABLE heap_fields(snapshot_index UBIGINT,object_id UBIGINT,ordinal UBIGINT,name VARCHAR,declaring_class_id UBIGINT,type_name VARCHAR,value VARCHAR);
CREATE TABLE heap_refs(snapshot_index UBIGINT,seq UBIGINT,source UBIGINT,target UBIGINT,label VARCHAR,strength VARCHAR);
CREATE TABLE heap_roots(snapshot_index UBIGINT,seq UBIGINT,object_id UBIGINT,kind VARCHAR,thread_serial UINTEGER,frame_number UINTEGER);
CREATE TABLE heap_threads(snapshot_index UBIGINT,serial UINTEGER,value VARCHAR);
CREATE TABLE heap_frames(snapshot_index UBIGINT,id UBIGINT,value VARCHAR);
CREATE TABLE heap_traces(snapshot_index UBIGINT,serial UINTEGER,value VARCHAR);
CREATE TABLE array_payloads(snapshot_index UBIGINT,object_id UBIGINT,start_index UBIGINT,element_count UBIGINT,element_size UINTEGER,payload BLOB);
CREATE TABLE analysis_state(snapshot_index UBIGINT,include_weak BOOLEAN,warnings VARCHAR,PRIMARY KEY(snapshot_index,include_weak));
CREATE TABLE heap_dominators(snapshot_index UBIGINT,include_weak BOOLEAN,object_id UBIGINT,parent_id UBIGINT,retained_size UBIGINT,PRIMARY KEY(snapshot_index,include_weak,object_id));
CREATE VIEW objects AS SELECT * FROM heap_objects;
CREATE VIEW classes AS SELECT * FROM heap_classes;
CREATE VIEW refs AS SELECT * FROM heap_refs;
CREATE VIEW roots AS SELECT * FROM heap_roots;
CREATE VIEW dominators AS SELECT * FROM heap_dominators;
CREATE VIEW histogram AS SELECT o.snapshot_index,o.class_id,coalesce(c.name,'<unknown>') AS class_name,count(*) AS count,sum(o.shallow_size) AS shallow_size FROM heap_objects o LEFT JOIN heap_classes c ON o.snapshot_index=c.snapshot_index AND o.class_id=c.id GROUP BY o.snapshot_index,o.class_id,c.name;
"#;

const SECONDARY_INDEXES: [&str; 5] = [
    "CREATE INDEX fields_object ON heap_fields(snapshot_index,object_id,name);",
    "CREATE INDEX refs_source ON heap_refs(snapshot_index,source);",
    "CREATE INDEX refs_target ON heap_refs(snapshot_index,target);",
    "CREATE INDEX objects_class ON heap_objects(snapshot_index,class_id);",
    "CREATE INDEX array_object ON array_payloads(snapshot_index,object_id,start_index);",
];

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod import_index_tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use heap_model::{Header, HeapDump, Snapshot};
    use tempfile::TempDir;

    use super::{Database, StoreError};

    fn secondary_count(db: &Database) -> u64 {
        db.conn.query_row(
            "SELECT count(*) FROM duckdb_indexes() WHERE index_name IN ('fields_object','refs_source','refs_target','objects_class','array_object')",
            [], |row| row.get(0),
        ).unwrap()
    }

    fn empty_dump() -> HeapDump {
        HeapDump {
            header: Header {
                version: "JAVA PROFILE 1.0.2".into(),
                id_size: 8,
                timestamp_ms: 0,
            },
            snapshots: vec![Snapshot::default()],
        }
    }

    #[test]
    fn cancellation_after_first_secondary_index_rolls_back_the_whole_import() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("empty.hprof");
        std::fs::write(&source, []).unwrap();
        let path = dir.path().join("cancelled.duckdb");
        let db = Database {
            conn: duckdb::Connection::open(&path).unwrap(),
            path: path.clone(),
        };
        db.configure().unwrap();
        let error = db
            .import(&source, &"a".repeat(64), 0, &empty_dump(), &|| {
                secondary_count(&db) > 0
            })
            .unwrap_err();
        assert!(matches!(error, StoreError::Cancelled));
        assert_eq!(secondary_count(&db), 0);
        let ready: u64 = db
            .conn
            .query_row(
                "SELECT count(*) FROM metadata WHERE key='state' AND value='ready'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(ready, 0);
        drop(db);
        assert!(Database::open(&path).is_err());
        assert!(source.exists());
    }

    #[test]
    fn secondary_index_failure_rolls_back_metadata_rows_and_earlier_indexes() {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("empty.hprof");
        std::fs::write(&source, []).unwrap();
        let path = dir.path().join("failed.duckdb");
        let db = Database {
            conn: duckdb::Connection::open(&path).unwrap(),
            path: path.clone(),
        };
        db.configure().unwrap();
        let injected = AtomicBool::new(false);
        // This callback observes the real import phase. Dropping the next index's
        // table injects a DDL error after one secondary index has been built.
        let result = db.import(&source, &"b".repeat(64), 0, &empty_dump(), &|| {
            if secondary_count(&db) > 0 && !injected.swap(true, Ordering::Relaxed) {
                db.conn.execute_batch("DROP TABLE heap_refs").unwrap();
            }
            false
        });
        assert!(matches!(result, Err(StoreError::Database(_))));
        assert!(injected.load(Ordering::Relaxed));
        assert_eq!(secondary_count(&db), 0);
        let ready: u64 = db
            .conn
            .query_row(
                "SELECT count(*) FROM metadata WHERE key='state' AND value='ready'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(ready, 0);
        // The injected DROP was inside the same transaction and is rolled back.
        assert!(
            db.conn
                .query_row("SELECT count(*) FROM heap_refs", [], |row| row
                    .get::<_, u64>(0))
                .is_ok()
        );
        drop(db);
        assert!(Database::open(&path).is_err());
        assert!(source.exists());
    }
}
