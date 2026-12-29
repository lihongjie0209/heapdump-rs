//! Command orchestration: import is explicit, quick indexes retain a binding to the original HPROF.
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::backend::Database;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::args::{Cli, Command, ImportArgs, LanguageArgs, QueryArgs};
use crate::catalog::{Entry, LockedCatalog, default_directory, timestamp};
use crate::error::{CliError, Result};

pub struct Outcome {
    pub data: Value,
    pub incomplete: bool,
}

pub fn run(cli: &Cli, cancelled: &Arc<AtomicBool>) -> Result<Outcome> {
    if let Command::Preview {
        source,
        snapshot,
        search,
        limit,
        offset,
    } = &cli.command
    {
        if offset.checked_add(u64::from(*limit) + 1).is_none() || usize::try_from(*offset).is_err()
        {
            return Err(CliError::invalid("invalid preview offset"));
        }
        let stop = || cancelled.load(Ordering::Relaxed);
        let rows = heap_parser::compact::preview_histogram(source, *snapshot, &stop).map_err(
            |e| match e {
                heap_parser::ParseError::Cancelled => CliError::cancelled(),
                heap_parser::ParseError::Io(e) => e.into(),
                other => CliError::new("PARSE_ERROR", other.to_string(), 1),
            },
        )?;
        let data = crate::backend::histogram_page(
            rows,
            &json!({"search": search}),
            u64::from(*limit),
            *offset,
        )
        .map_err(store_error)?;
        if stop() {
            return Err(CliError::cancelled());
        }
        return Ok(Outcome {
            data,
            incomplete: false,
        });
    }
    let directory = match &cli.catalog_dir {
        Some(path) => path.clone(),
        None => default_directory()?,
    };
    let data = match &cli.command {
        Command::Import(args) => import(&directory, args, cli.quiet, cancelled)?,
        Command::List { search } => {
            let catalog = LockedCatalog::open(&directory)?;
            let items: Vec<_> = catalog
                .entries()
                .iter()
                .filter(|entry| {
                    search
                        .as_ref()
                        .is_none_or(|s| entry.name.contains(s) || entry.source_name.contains(s))
                })
                .map(|entry| {
                    let mut value = serde_json::to_value(entry)?;
                    value["status"] = json!(if entry.database_path.is_file() {
                        "ready"
                    } else {
                        "missing"
                    });
                    Ok(value)
                })
                .collect::<Result<Vec<_>>>()?;
            json!({"items":items})
        }
        Command::Info { dump } => {
            let path = resolve(&directory, dump)?;
            let database = Database::open(&path).map_err(store_error)?;
            let m = database.metadata().map_err(store_error)?;
            json!({"database_path":path,"schema_version":m.schema_version,
                "source_name":m.source_name,"source_sha256":m.external.is_none().then_some(&m.source_sha256),
                "storage_mode":if m.external.is_some(){"quick-index"}else{"standalone"},"external":m.external,
                "source_size":m.source_size.to_string(),"snapshot_count":m.snapshot_count})
        }
        Command::Register { database, name } => register(&directory, database, name.as_deref())?,
        Command::Remove {
            dump,
            delete_database,
        } => remove(&directory, dump, *delete_database)?,
        Command::Query(args) => language_query(&directory, args, cancelled)?,
        command => {
            let (name, args) = builtin(command)?;
            let params = query_params(name, args)?;
            let path = resolve(&directory, &args.dump)?;
            let database = Database::open(&path).map_err(store_error)?;
            database
                .query(name, &params, cancelled)
                .map_err(store_error)?
        }
    };
    if cancelled.load(Ordering::Relaxed) {
        return Err(CliError::cancelled());
    }
    let incomplete = data.get("truncated").and_then(Value::as_bool) == Some(true)
        && matches!(
            data.get("status").and_then(Value::as_str),
            Some("depth_limit" | "visit_limit")
        );
    Ok(Outcome { data, incomplete })
}

fn builtin(command: &Command) -> Result<(&'static str, &QueryArgs)> {
    let pair = match command {
        Command::Summary(a) => ("summary", a),
        Command::Histogram(a) => ("histogram", a),
        Command::Classes(a) => ("classes", a),
        Command::Instances(a) => ("instances", a),
        Command::Object(a) => ("object", a),
        Command::Fields(a) => ("fields", a),
        Command::Array(a) => ("array", a),
        Command::Refs(a) => ("refs", a),
        Command::Roots(a) => ("roots", a),
        Command::Threads(a) => ("threads", a),
        Command::Thread(a) => ("thread", a),
        Command::Dominators(a) => ("dominators", a),
        Command::Path(a) => ("path", a),
        Command::Report(a) => ("report", a),
        _ => return Err(CliError::invalid("not a built-in analysis command")),
    };
    Ok(pair)
}

fn query_params(name: &str, args: &QueryArgs) -> Result<Value> {
    if matches!(name, "object" | "fields" | "array" | "refs" | "path") && args.id.is_none() {
        return Err(CliError::invalid(format!("{name} requires --id")));
    }
    if name == "instances" && args.class_id.is_none() {
        return Err(CliError::invalid("instances requires --class-id"));
    }
    if name == "thread" && args.thread_serial.is_none() {
        return Err(CliError::invalid("thread requires --thread-serial"));
    }
    if args.max_visited == 0 {
        return Err(CliError::invalid("--max-visited must be positive"));
    }
    let mut params = json!({"snapshot_index":args.snapshot,"include_weak":args.include_weak,
        "limit":args.limit,"offset":args.offset,"direction":args.direction,"start":args.start,
        "max_depth":args.max_depth,"max_visited":args.max_visited});
    for (key, value) in [
        ("object_id", &args.id),
        ("class_id", &args.class_id),
        ("parent_id", &args.parent_id),
    ] {
        if let Some(value) = value {
            params[key] = json!(parse_id(value)?.to_string());
        }
    }
    if let Some(value) = &args.search {
        params["search"] = json!(value);
    }
    if let Some(value) = args.thread_serial {
        params["thread_serial"] = json!(value);
    }
    Ok(params)
}

fn language_query(
    directory: &Path,
    args: &LanguageArgs,
    cancelled: &Arc<AtomicBool>,
) -> Result<Value> {
    let query = if let Some(text) = &args.sql {
        heap_query::parse_sql(text)
    } else if let Some(text) = &args.oql {
        heap_query::parse_oql(text)
    } else {
        return Err(CliError::invalid("provide --sql or --oql"));
    }
    .map_err(|error| CliError::new("QUERY_ERROR", error.to_string(), 2))?;
    if args.explain_ir {
        return Ok(serde_json::to_value(&query)?);
    }
    let selector = args
        .dump
        .as_deref()
        .ok_or_else(|| CliError::invalid("query requires a dump unless --explain-ir is used"))?;
    let path = resolve(directory, selector)?;
    let database = Database::open(&path).map_err(store_error)?;
    database
        .execute_ir(
            &query,
            &json!({"snapshot_index":args.snapshot,
        "include_weak":args.include_weak,"limit":args.limit,"offset":args.offset}),
            Arc::clone(cancelled),
        )
        .map_err(store_error)
}

pub fn parse_id(text: &str) -> Result<u64> {
    let result = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
    } else {
        text.parse()
    };
    result
        .map_err(|_| CliError::invalid(format!("invalid unsigned 64-bit object address {text:?}")))
}

fn resolve(directory: &Path, selector: &str) -> Result<PathBuf> {
    let candidate = Path::new(selector);
    if candidate.is_file() {
        return Ok(candidate.canonicalize()?);
    }
    let catalog = LockedCatalog::open(directory)?;
    let entry = catalog.resolve(selector)?;
    if !entry.database_path.is_file() {
        return Err(CliError::not_found(format!(
            "database is missing: {}",
            entry.database_path.display()
        )));
    }
    Ok(entry.database_path.clone())
}

fn hash_source(path: &Path, cancelled: &AtomicBool) -> Result<(String, u64)> {
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(CliError::invalid("input must be a regular HPROF file"));
    }
    let mut hash = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(CliError::cancelled());
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        bytes = bytes
            .checked_add(count as u64)
            .ok_or_else(|| CliError::invalid("file size overflow"))?;
    }
    Ok((format!("{:x}", hash.finalize()), bytes))
}

#[derive(Debug, PartialEq, Eq)]
struct SourceStamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
fn source_stamp(path: &Path) -> Result<SourceStamp> {
    let metadata = fs::metadata(path)?;
    Ok(SourceStamp {
        len: metadata.len(),
        modified: metadata.modified()?,
        #[cfg(unix)]
        identity: {
            use std::os::unix::fs::MetadataExt;
            (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            )
        },
    })
}
fn check_source_stamp(path: &Path, expected: &SourceStamp) -> Result<()> {
    if source_stamp(path)? != *expected {
        return Err(CliError::conflict(
            "source changed during parallel preparation",
        ));
    }
    Ok(())
}

// New-sized, large imports overlap the first hash and scan. Same-sized catalog
// entries retain hash-first reuse, avoiding speculative heap-sized allocations.
fn prepare_fresh_import(
    source: &Path,
    cancelled: &AtomicBool,
    workers: usize,
) -> Result<(String, u64, heap_parser::compact::spill::NativeDump)> {
    // Overlapping readers must not accept a file modified/replaced between
    // their opens, even if the hash reader only sees its later contents.
    let stamp = source_stamp(source)?;
    std::thread::scope(|scope| {
        let hashing = std::thread::Builder::new()
            .name("heap-source-hash".into())
            .spawn_scoped(scope, || hash_source(source, cancelled))?;
        let dump = heap_parser::compact::scan_for_writer(
            source,
            0,
            stamp.len,
            workers,
            &std::env::temp_dir(),
            &|| cancelled.load(Ordering::Relaxed),
        );
        // Join even after a parse error. Hash/cancellation errors retain their
        // hash-first precedence, and no background work can outlive the import.
        let (hash, size) = hashing
            .join()
            .map_err(|_| CliError::new("INTERNAL_ERROR", "source hash worker panicked", 1))??;
        let dump = dump.map_err(|error| {
            if cancelled.load(Ordering::Relaxed) {
                CliError::cancelled()
            } else {
                store_error(error)
            }
        })?;
        check_source_stamp(source, &stamp)?;
        Ok((hash, size, dump))
    })
}

struct TemporaryDatabase(PathBuf);
impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn import(
    directory: &Path,
    args: &ImportArgs,
    quiet: bool,
    cancelled: &AtomicBool,
) -> Result<Value> {
    if args.copy_first {
        return import_copy_first(directory, args, quiet, cancelled);
    }
    let source = args.source.canonicalize()?;
    if !quiet {
        eprintln!(
            "{} {}",
            if args.parallel_import {
                "Hashing"
            } else {
                "Sampling"
            },
            source.display()
        );
    }
    let fresh_large = if args.parallel_import {
        let source_size = fs::metadata(&source)?.len();
        source_size >= 64 * 1024 * 1024
            && !LockedCatalog::open(directory)?
                .entries()
                .iter()
                .any(|entry| entry.source_size == source_size)
    } else {
        false
    };
    let external = if args.parallel_import {
        None
    } else {
        Some(heap_snapshot::ExternalSource::capture(&source).map_err(store_error)?)
    };
    let (hash, size, prepared) = if let Some(binding) = &external {
        (binding.fingerprint().to_owned(), binding.size(), None)
    } else if fresh_large {
        let (hash, size, dump) = prepare_fresh_import(&source, cancelled, args.parse_threads)?;
        (hash, size, Some(dump))
    } else {
        let (hash, size) = hash_source(&source, cancelled)?;
        (hash, size, None)
    };
    let (id, name, destination, previous) = {
        let catalog = LockedCatalog::open(directory)?;
        let existing = catalog
            .by_hash(&hash)
            .or_else(|| {
                if args.force && external.is_some() {
                    catalog
                        .entries()
                        .iter()
                        .find(|e| e.external.as_ref().is_some_and(|b| b.path() == source))
                } else {
                    None
                }
            })
            .cloned();
        if !args.force
            && let Some(entry) = &existing
        {
            validate_index_reuse(entry, args, &external, &hash)?;
            return Ok(json!({"reused":true,"dump":entry}));
        }
        let id = existing
            .as_ref()
            .map(|e| e.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let name = args
            .name
            .clone()
            .or_else(|| existing.as_ref().map(|e| e.name.clone()))
            .unwrap_or_else(|| {
                format!(
                    "{}-{}",
                    source.file_name().unwrap_or_default().to_string_lossy(),
                    &id[..8]
                )
            });
        catalog.ensure_name(&name, existing.as_ref().map(|e| e.id.as_str()))?;
        let destination = args
            .output
            .clone()
            .or_else(|| existing.as_ref().map(|e| e.database_path.clone()))
            .unwrap_or_else(|| directory.join("dumps").join(format!("{id}.heap")));
        (id, name, destination, existing)
    };
    let destination = absolute_output(&destination)?;
    if destination == source {
        return Err(CliError::invalid("output cannot overwrite the source dump"));
    }
    if destination.exists() {
        if !args.force {
            return Err(CliError::conflict("output exists; use --force to rebuild"));
        }
        heap_snapshot::SnapshotFile::inspect(&destination).map_err(|_| {
            CliError::conflict("refusing to replace a file that is not a valid heap database")
        })?;
    }
    let temporary =
        TemporaryDatabase(destination.with_file_name(format!(".import-{}.heap", Uuid::new_v4())));
    if !quiet {
        if external.is_some() {
            eprintln!("Building quick index; keep the original HPROF unchanged at this path");
        } else {
            eprintln!("Indexing HPROF into a self-contained native snapshot");
        }
    }
    let control = || cancelled.load(Ordering::Relaxed);
    let created = if let Some(binding) = &external {
        let builder = heap_snapshot::SnapshotBuilder::quick(&temporary.0, binding, &control)
            .map_err(store_error)?;
        Database::finish_staged(builder, args.parse_threads, &control)
    } else if let Some(dump) = prepared {
        Database::create_from_dump(&temporary.0, &source, &hash, dump, &control)
    } else {
        Database::create(&temporary.0, &source, &hash, args.parse_threads, &control)
    };
    let database = created.map_err(|error| {
        if cancelled.load(Ordering::Relaxed) {
            CliError::cancelled()
        } else {
            store_error(error)
        }
    })?;
    drop(database);
    if cancelled.load(Ordering::Relaxed) {
        return Err(CliError::cancelled());
    }
    // Confirm source stability: hashing a changed file must never label mixed parsed/payload data ready.
    if let Some(binding) = &external {
        binding.check_stamp().map_err(store_error)?;
    } else {
        let (final_hash, final_size) = hash_source(&source, cancelled)?;
        if final_hash != hash || final_size != size {
            return Err(CliError::conflict("source changed during import"));
        }
    }
    let mut catalog = LockedCatalog::open(directory)?;
    if !args.force
        && let Some(entry) = catalog.by_hash(&hash)
    {
        validate_index_reuse(entry, args, &external, &hash)?;
        return Ok(json!({"reused":true,"dump":entry}));
    }
    catalog.ensure_name(&name, previous.as_ref().map(|e| e.id.as_str()))?;
    if catalog
        .entries()
        .iter()
        .any(|e| e.database_path == destination && e.id != id)
    {
        return Err(CliError::conflict(
            "output database is registered under another dump ID",
        ));
    }
    if destination.exists() && !args.force {
        return Err(CliError::conflict("output appeared during import"));
    }
    let entry = Entry {
        id,
        name,
        database_path: destination,
        source_name: source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        source_sha256: if external.is_some() {
            String::new()
        } else {
            hash
        },
        external,
        source_size: size,
        created_at: timestamp(),
    };
    publish_database(&temporary.0, &entry, &mut catalog)?;
    Ok(json!({"reused":false,"dump":entry}))
}

fn import_copy_first(
    directory: &Path,
    args: &ImportArgs,
    quiet: bool,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let source = args.source.canonicalize()?;
    if !quiet {
        eprintln!("Copying and hashing controlled source {}", source.display());
    }
    let stamp = source_stamp(&source)?;
    let mut size = stamp.len;
    let same_size = LockedCatalog::open(directory)?
        .entries()
        .iter()
        .any(|entry| entry.source_size == size);
    let expected = if same_size {
        Some(hash_source(&source, cancelled)?.0)
    } else {
        None
    };
    check_source_stamp(&source, &stamp)?;
    let provisional_id = Uuid::new_v4().to_string();
    let mut staged = None;
    let hash = if let Some(hash) = &expected {
        hash.clone()
    } else {
        let destination = args.output.clone().unwrap_or_else(|| {
            directory
                .join("dumps")
                .join(format!("{provisional_id}.heap"))
        });
        let destination = absolute_output(&destination)?;
        if destination == source {
            return Err(CliError::invalid("output cannot overwrite the source dump"));
        }
        let temporary = TemporaryDatabase(
            destination.with_file_name(format!(".import-{}.heap", Uuid::new_v4())),
        );
        let builder =
            Database::stage_source(&temporary.0, &source, &|| cancelled.load(Ordering::Relaxed))
                .map_err(|error| {
                    if cancelled.load(Ordering::Relaxed) {
                        CliError::cancelled()
                    } else {
                        store_error(error)
                    }
                })?;
        size = builder.source_size();
        let hash = builder.source_sha256().to_owned();
        staged = Some((temporary, builder));
        hash
    };
    let (id, name, destination, previous) = {
        let catalog = LockedCatalog::open(directory)?;
        let existing = catalog.by_hash(&hash).cloned();
        if !args.force
            && let Some(entry) = &existing
        {
            validate_reuse(entry, args)?;
            // Validate schema and metadata before advertising a successful reuse.
            let db = Database::open(&entry.database_path).map_err(store_error)?;
            if db.metadata().map_err(store_error)?.source_sha256 != hash {
                return Err(CliError::conflict(
                    "catalog fingerprint differs from database",
                ));
            }
            return Ok(json!({"reused":true,"dump":entry}));
        }
        let id = existing
            .as_ref()
            .map(|e| e.id.clone())
            .unwrap_or(provisional_id);
        let name = args
            .name
            .clone()
            .or_else(|| existing.as_ref().map(|e| e.name.clone()))
            .unwrap_or_else(|| {
                format!(
                    "{}-{}",
                    source.file_name().unwrap_or_default().to_string_lossy(),
                    &id[..8]
                )
            });
        catalog.ensure_name(&name, existing.as_ref().map(|e| e.id.as_str()))?;
        let destination = args
            .output
            .clone()
            .or_else(|| existing.as_ref().map(|e| e.database_path.clone()))
            .unwrap_or_else(|| directory.join("dumps").join(format!("{id}.heap")));
        (id, name, destination, existing)
    };
    let destination = absolute_output(&destination)?;
    if destination == source {
        return Err(CliError::invalid("output cannot overwrite the source dump"));
    }
    if destination.exists() {
        if !args.force {
            return Err(CliError::conflict("output exists; use --force to rebuild"));
        }
        heap_snapshot::SnapshotFile::inspect(&destination).map_err(|_| {
            CliError::conflict("refusing to replace a file that is not a valid heap database")
        })?;
    }
    let (temporary, builder) = if let Some((temporary, builder)) = staged {
        if temporary.0.parent() != destination.parent() {
            return Err(CliError::conflict(
                "concurrent catalog change selected another filesystem path; retry import",
            ));
        }
        (temporary, builder)
    } else {
        let temporary = TemporaryDatabase(
            destination.with_file_name(format!(".import-{}.heap", Uuid::new_v4())),
        );
        check_source_stamp(&source, &stamp)?;
        let builder =
            Database::stage_source(&temporary.0, &source, &|| cancelled.load(Ordering::Relaxed))
                .map_err(|error| {
                    if cancelled.load(Ordering::Relaxed) {
                        CliError::cancelled()
                    } else {
                        store_error(error)
                    }
                })?;
        size = builder.source_size();
        if builder.source_sha256() != hash {
            return Err(CliError::conflict("source changed during import"));
        }
        (temporary, builder)
    };
    if !quiet {
        eprintln!("Indexing controlled HPROF copy into a self-contained native snapshot");
    }
    let control = || cancelled.load(Ordering::Relaxed);
    let database =
        Database::finish_staged(builder, args.parse_threads, &control).map_err(|error| {
            if cancelled.load(Ordering::Relaxed) {
                CliError::cancelled()
            } else {
                store_error(error)
            }
        })?;
    drop(database);
    if cancelled.load(Ordering::Relaxed) {
        return Err(CliError::cancelled());
    }
    let mut catalog = LockedCatalog::open(directory)?;
    if !args.force
        && let Some(entry) = catalog.by_hash(&hash)
    {
        validate_reuse(entry, args)?;
        return Ok(json!({"reused":true,"dump":entry}));
    }
    catalog.ensure_name(&name, previous.as_ref().map(|e| e.id.as_str()))?;
    if catalog
        .entries()
        .iter()
        .any(|e| e.database_path == destination && e.id != id)
    {
        return Err(CliError::conflict(
            "output database is registered under another dump ID",
        ));
    }
    if destination.exists() && !args.force {
        return Err(CliError::conflict("output appeared during import"));
    }
    let entry = Entry {
        id,
        name,
        database_path: destination,
        source_name: source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        external: None,
        source_sha256: hash,
        source_size: size,
        created_at: timestamp(),
    };
    publish_database(&temporary.0, &entry, &mut catalog)?;
    Ok(json!({"reused":false,"dump":entry}))
}

fn absolute_output(path: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let parent = path
        .parent()
        .ok_or_else(|| CliError::invalid("database needs a parent directory"))?;
    fs::create_dir_all(parent)?;
    let file = path
        .file_name()
        .ok_or_else(|| CliError::invalid("database path needs a filename"))?;
    Ok(parent.canonicalize()?.join(file))
}

fn register(directory: &Path, path: &Path, name: Option<&str>) -> Result<Value> {
    let path = path.canonicalize()?;
    let database = Database::open(&path).map_err(store_error)?;
    let meta = database.metadata().map_err(store_error)?;
    let mut catalog = LockedCatalog::open(directory)?;
    if let Some(entry) = catalog.entries().iter().find(|e| e.database_path == path) {
        if name.is_some_and(|name| name != entry.name) {
            return Err(CliError::conflict(format!(
                "database is already registered as {:?}; explicit name was not applied",
                entry.name
            )));
        }
        return Ok(json!({"reused":true,"dump":entry}));
    }
    let id = Uuid::new_v4().to_string();
    let entry = Entry {
        id: id.clone(),
        name: name
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}-{}", meta.source_name, &id[..8])),
        database_path: path,
        source_name: meta.source_name,
        external: meta.external,
        source_sha256: meta.source_sha256,
        source_size: meta.source_size,
        created_at: timestamp(),
    };
    catalog.insert(entry.clone())?;
    Ok(json!({"reused":false,"dump":entry}))
}

fn remove(directory: &Path, selector: &str, delete: bool) -> Result<Value> {
    let mut catalog = LockedCatalog::open(directory)?;
    let entry = catalog.resolve(selector)?.clone();
    let quarantine = if delete && entry.database_path.exists() {
        // Validate the registered file before honoring explicit database deletion.
        heap_snapshot::SnapshotFile::inspect(&entry.database_path).map_err(store_error)?;
        let quarantine = adjacent_temporary(&entry.database_path, "delete");
        fs::rename(&entry.database_path, &quarantine)?;
        Some(quarantine)
    } else {
        None
    };
    if let Err(error) = catalog.remove(selector) {
        if let Some(backup) = &quarantine {
            fs::rename(backup, &entry.database_path).map_err(|rollback| {
                rollback_error(&entry.database_path, backup, &error, &rollback)
            })?;
        }
        return Err(error);
    }
    if let Some(quarantine) = quarantine {
        fs::remove_file(&quarantine).map_err(|error| {
            CliError::new(
                "IO_ERROR",
                format!(
                    "dump unregistered; delete remaining database {} manually: {error}",
                    quarantine.display()
                ),
                1,
            )
        })?;
    }
    Ok(json!({"removed":true,"database_deleted":delete,"dump":entry}))
}

fn store_error(error: impl std::fmt::Display) -> CliError {
    CliError::new("STORAGE_ERROR", error.to_string(), 1)
}

fn validate_index_reuse(
    entry: &Entry,
    args: &ImportArgs,
    external: &Option<heap_snapshot::ExternalSource>,
    hash: &str,
) -> Result<()> {
    validate_reuse(entry, args)?;
    let meta = Database::open(&entry.database_path)
        .map_err(store_error)?
        .metadata()
        .map_err(store_error)?;
    if &meta.external != external
        || &entry.external != external
        || (external.is_none() && meta.source_sha256 != hash)
    {
        return Err(CliError::conflict(
            "catalog fingerprint differs from database",
        ));
    }
    Ok(())
}

fn validate_reuse(entry: &Entry, args: &ImportArgs) -> Result<()> {
    if args.name.as_ref().is_some_and(|name| name != &entry.name) {
        return Err(CliError::conflict(format!(
            "this content is already imported as {:?}; omit --name or use --force to rebuild with a new name",
            entry.name
        )));
    }
    if let Some(output) = &args.output
        && absolute_output(output)? != entry.database_path
    {
        return Err(CliError::conflict(format!(
            "this content is already stored at {}; omit --output or use --force",
            entry.database_path.display()
        )));
    }
    Ok(())
}

fn adjacent_temporary(path: &Path, purpose: &str) -> PathBuf {
    path.with_file_name(format!(".heapdump-{purpose}-{}.heap", Uuid::new_v4()))
}

fn rollback_error(
    destination: &Path,
    backup: &Path,
    original: &impl std::fmt::Display,
    rollback: &impl std::fmt::Display,
) -> CliError {
    CliError::new(
        "ROLLBACK_FAILED",
        format!(
            "{original}; restoring {} failed: {rollback}; recover previous database from {}",
            destination.display(),
            backup.display()
        ),
        1,
    )
}

fn publish_database(temporary: &Path, entry: &Entry, catalog: &mut LockedCatalog) -> Result<()> {
    // Keep the previous DB until the registry's atomic rename has also succeeded.
    // A process/power loss between renames still needs recovery; this compensates
    // ordinary I/O failures and preserves recoverable backups if rollback fails.
    let destination = &entry.database_path;
    let backup = if destination.exists() {
        let backup = adjacent_temporary(destination, "backup");
        fs::rename(destination, &backup)?;
        Some(backup)
    } else {
        None
    };
    if let Err(error) = fs::rename(temporary, destination) {
        if let Some(backup) = &backup {
            fs::rename(backup, destination)
                .map_err(|rollback| rollback_error(destination, backup, &error, &rollback))?;
        }
        return Err(error.into());
    }
    if let Err(error) = catalog.insert(entry.clone()) {
        fs::remove_file(destination).map_err(|rollback| {
            CliError::new(
                "ROLLBACK_FAILED",
                format!(
                    "{error}; removing new DB {} failed: {rollback}; previous backup: {backup:?}",
                    destination.display()
                ),
                1,
            )
        })?;
        if let Some(backup) = &backup {
            fs::rename(backup, destination)
                .map_err(|rollback| rollback_error(destination, backup, &error, &rollback))?;
        }
        return Err(error);
    }
    if let Some(backup) = backup {
        // Cleanup failure must not undo an already committed catalog; retain the
        // old copy and report it on stderr for manual cleanup.
        if let Err(error) = fs::remove_file(&backup) {
            eprintln!(
                "warning: import committed; old backup {} remains: {error}",
                backup.display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn addresses_are_not_rounded_through_f64() {
        assert_eq!(parse_id("0xffffffffffffffff").unwrap(), u64::MAX);
        assert_eq!(parse_id("9007199254740993").unwrap(), 9007199254740993);
        assert!(parse_id("18446744073709551616").is_err());
        assert!(parse_id("-1").is_err());
    }
    #[test]
    fn parallel_prepare_preserves_exact_fingerprint_and_snapshot_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.hprof");
        let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
        bytes.extend_from_slice(&4_u32.to_be_bytes());
        bytes.extend_from_slice(&0_u64.to_be_bytes());
        let mut array = vec![0x23];
        array.extend_from_slice(&1_u32.to_be_bytes());
        array.extend_from_slice(&0_u32.to_be_bytes());
        array.extend_from_slice(&3_u32.to_be_bytes());
        array.extend_from_slice(&[8, 1, 2, 3]);
        for (tag, payload) in [(0x1c, array.as_slice()), (0x2c, &[][..])] {
            bytes.push(tag);
            bytes.extend_from_slice(&0_u32.to_be_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            bytes.extend_from_slice(payload);
        }
        fs::write(&source, &bytes).unwrap();
        let cancelled = AtomicBool::new(false);
        let (hash, size, dump) = prepare_fresh_import(&source, &cancelled, 1).unwrap();
        assert_eq!(hash, format!("{:x}", Sha256::digest(&bytes)));
        assert_eq!(size, bytes.len() as u64);
        let serial = dir.path().join("serial.heap");
        let parallel = dir.path().join("parallel.heap");
        Database::create(&serial, &source, &hash, 1, &|| false).unwrap();
        Database::create_from_dump(&parallel, &source, &hash, dump, &|| false).unwrap();
        assert_eq!(fs::read(serial).unwrap(), fs::read(parallel).unwrap());
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(
            prepare_fresh_import(&source, &cancelled, 1)
                .err()
                .unwrap()
                .code,
            "CANCELLED"
        );
        cancelled.store(false, Ordering::Relaxed);
        fs::write(&source, b"invalid hprof").unwrap();
        assert_eq!(
            prepare_fresh_import(&source, &cancelled, 1)
                .err()
                .unwrap()
                .code,
            "STORAGE_ERROR"
        );
        fs::remove_file(&source).unwrap();
        assert_eq!(
            prepare_fresh_import(&source, &cancelled, 1)
                .err()
                .unwrap()
                .code,
            "IO_ERROR"
        );
    }
    #[test]
    fn source_stamp_rejects_modification_and_same_bytes_path_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, b"original").unwrap();
        let stamp = source_stamp(&source).unwrap();
        check_source_stamp(&source, &stamp).unwrap();
        fs::write(&source, b"changed length").unwrap();
        assert_eq!(
            check_source_stamp(&source, &stamp).err().unwrap().code,
            "CONFLICT"
        );
        #[cfg(unix)]
        {
            fs::write(&source, b"original").unwrap();
            let stamp = source_stamp(&source).unwrap();
            let replacement = dir.path().join("replacement");
            fs::write(&replacement, b"original").unwrap();
            File::options()
                .write(true)
                .open(&replacement)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(stamp.modified))
                .unwrap();
            fs::rename(replacement, &source).unwrap();
            assert_eq!(
                check_source_stamp(&source, &stamp).err().unwrap().code,
                "CONFLICT"
            );
        }
    }
    #[test]
    fn parallel_import_requires_explicit_opt_in() {
        use clap::Parser;
        for (arguments, expected) in [
            (vec!["heapdump", "import", "dump.hprof"], false),
            (
                vec!["heapdump", "import", "dump.hprof", "--parallel-import"],
                true,
            ),
        ] {
            let cli = Cli::try_parse_from(arguments).unwrap();
            if let Command::Import(args) = cli.command {
                assert_eq!(args.parallel_import, expected);
            } else {
                panic!("expected import command");
            }
        }
    }
    fn copy_first_fixture(source: &Path) {
        let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
        bytes.extend_from_slice(&8u32.to_be_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes());
        let mut heap = vec![0x23];
        heap.extend_from_slice(&1u64.to_be_bytes());
        heap.extend_from_slice(&0u32.to_be_bytes());
        heap.extend_from_slice(&1u32.to_be_bytes());
        heap.extend_from_slice(&[8, 7]);
        bytes.push(0x0c);
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&(heap.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&heap);
        fs::write(source, bytes).unwrap();
    }
    fn copy_args(source: &Path, output: &Path, force: bool) -> ImportArgs {
        use clap::Parser;
        let mut words = vec![
            "heapdump".into(),
            "import".into(),
            source.as_os_str().to_owned(),
            "--copy-first".into(),
            "--output".into(),
            output.as_os_str().to_owned(),
        ];
        if force {
            words.push("--force".into());
        }
        match Cli::try_parse_from(words).unwrap().command {
            Command::Import(args) => args,
            _ => panic!("expected import"),
        }
    }
    #[test]
    fn copy_first_matches_legacy_bytes_reuses_and_preserves_external_force_destination() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("heap.hprof");
        copy_first_fixture(&source);
        let catalog = directory.path().join("catalog");
        let external = directory.path().join("external").join("dump.heap");
        let args = copy_args(&source, &external, false);
        let cancelled = AtomicBool::new(false);
        let created = import(&catalog, &args, true, &cancelled).unwrap();
        assert_eq!(created["reused"], false);
        let expected = fs::read(&external).unwrap();
        let legacy = directory.path().join("legacy.heap");
        let (sha, _) = hash_source(&source, &cancelled).unwrap();
        Database::create(&legacy, &source, &sha, 1, &|| false).unwrap();
        assert_eq!(fs::read(&legacy).unwrap(), expected);
        let reused = import(&catalog, &args, true, &cancelled).unwrap();
        assert_eq!(reused["reused"], true);
        let mut force = copy_args(&source, &external, true);
        force.output = None;
        let rebuilt = import(&catalog, &force, true, &cancelled).unwrap();
        assert_eq!(rebuilt["reused"], false);
        assert_eq!(rebuilt["dump"]["id"], created["dump"]["id"]);
        assert_eq!(fs::read(&external).unwrap(), expected);
        fs::remove_file(&source).unwrap();
        assert_eq!(
            Database::open(&external)
                .unwrap()
                .metadata()
                .unwrap()
                .source_sha256,
            sha
        );
    }
    #[test]
    fn controlled_parser_reads_only_private_raw_after_original_is_deleted() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("heap.hprof");
        copy_first_fixture(&source);
        let output = directory.path().join("snapshot.heap");
        let staged = Database::stage_source(&output, &source, &|| false).unwrap();
        let hash = staged.source_sha256().to_owned();
        fs::remove_file(&source).unwrap();
        let completed = Database::finish_staged(staged, 1, &|| false).unwrap();
        assert_eq!(completed.metadata().unwrap().source_sha256, hash);
        drop(completed);
        assert_eq!(
            Database::open(&output)
                .unwrap()
                .metadata()
                .unwrap()
                .snapshot_count,
            1
        );
    }
    #[test]
    fn copy_first_malformed_or_cancelled_input_never_registers_or_publishes() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("heap.hprof");
        fs::write(&source, b"invalid HPROF").unwrap();
        let output = directory.path().join("output.heap");
        let catalog = directory.path().join("catalog");
        let args = copy_args(&source, &output, false);
        assert!(import(&catalog, &args, true, &AtomicBool::new(false)).is_err());
        assert!(!output.exists());
        assert!(LockedCatalog::open(&catalog).unwrap().entries().is_empty());
        assert!(!fs::read_dir(directory.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with("partial")
        }));
        assert_eq!(
            import(&catalog, &args, true, &AtomicBool::new(true))
                .err()
                .unwrap()
                .code,
            "CANCELLED"
        );
        assert!(!output.exists());
    }
}
