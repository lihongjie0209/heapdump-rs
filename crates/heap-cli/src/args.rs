//! CLI command grammar; storage selectors and heap addresses remain distinct.
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum OutputFormat {
    Table,
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "heapdump",
    version,
    about = "Standalone JVM heap analysis with persistent per-dump databases"
)]
pub struct Cli {
    #[arg(long, global = true, help = "Local imported-dump registry directory")]
    pub catalog_dir: Option<PathBuf>,
    #[arg(long, global = true, value_enum, default_value = "table")]
    pub format: OutputFormat,
    #[arg(long, global = true, help = "Suppress progress on stderr")]
    pub quiet: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Build a quick index tied to the original HPROF. Use --standalone for a portable file.
    Import(ImportArgs),
    /// Show imported dumps, including missing database files.
    List {
        #[arg(long)]
        search: Option<String>,
    },
    /// Show an imported database's metadata without parsing its source.
    Info {
        dump: String,
    },
    /// Register a database. Quick indexes require their original HPROF.
    Register {
        database: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// Unregister a dump; delete its database only when explicitly requested.
    Remove {
        dump: String,
        #[arg(long)]
        delete_database: bool,
    },
    Summary(QueryArgs),
    Histogram(QueryArgs),
    /// Read a class histogram directly from an HPROF without writing a snapshot.
    Preview {
        source: PathBuf,
        #[arg(long, default_value_t = 0)]
        snapshot: usize,
        #[arg(long)]
        search: Option<String>,
        #[arg(long,default_value_t=50,value_parser=clap::value_parser!(u16).range(1..=1000))]
        limit: u16,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    Classes(QueryArgs),
    Instances(QueryArgs),
    Object(QueryArgs),
    Fields(QueryArgs),
    Array(QueryArgs),
    Refs(QueryArgs),
    Roots(QueryArgs),
    Threads(QueryArgs),
    Thread(QueryArgs),
    Dominators(QueryArgs),
    Path(QueryArgs),
    Report(QueryArgs),
    /// Parse a read-only SQL or OQL query into the independent query IR.
    Query(LanguageArgs),
}

#[derive(Debug, Args)]
pub struct ImportArgs {
    pub source: PathBuf,
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long)]
    pub output: Option<PathBuf>,
    #[arg(
        long,
        help = "Rebuild atomically, preserving the old database if processing fails"
    )]
    pub force: bool,
    #[arg(
        long,
        help = "Experimental: use hash-first import, overlapping hashing and parsing for new-sized large inputs"
    )]
    pub parallel_import: bool,
    #[arg(
        long,
        conflicts_with = "parallel_import",
        visible_alias = "standalone",
        help = "Embed the HPROF and compute full SHA-256. Default quick index requires the unchanged original file"
    )]
    pub copy_first: bool,
    #[arg(long, default_value_t = 1, value_parser = parse_thread_count, help = "Parser worker budget (1..32), including large-table sorting; framing and class metadata stay ordered")]
    pub parse_threads: usize,
}

fn parse_thread_count(value: &str) -> Result<usize, String> {
    let count = value
        .parse::<usize>()
        .map_err(|_| "parse threads must be an integer in 1..32".to_owned())?;
    if (1..=32).contains(&count) {
        Ok(count)
    } else {
        Err("parse threads must be in 1..32".to_owned())
    }
}

#[derive(Debug, Args)]
pub struct QueryArgs {
    /// Registered dump name/ID or an existing database path.
    pub dump: String,
    #[arg(long, default_value_t = 0)]
    pub snapshot: usize,
    #[arg(long)]
    pub include_weak: bool,
    #[arg(long,default_value_t=50,value_parser=clap::value_parser!(u16).range(1..=1000))]
    pub limit: u16,
    #[arg(long, default_value_t = 0)]
    pub offset: u64,
    #[arg(long, alias = "object-id")]
    pub id: Option<String>,
    #[arg(long)]
    pub class_id: Option<String>,
    #[arg(long)]
    pub search: Option<String>,
    #[arg(long,value_parser=["in","out"],default_value="out")]
    pub direction: String,
    #[arg(long, default_value_t = 0)]
    pub start: u64,
    #[arg(long)]
    pub parent_id: Option<String>,
    #[arg(long, default_value_t = 256)]
    pub max_depth: usize,
    #[arg(long, default_value_t = 100000)]
    pub max_visited: usize,
    #[arg(long)]
    pub thread_serial: Option<u32>,
}

#[derive(Debug, Args)]
pub struct LanguageArgs {
    #[arg(required_unless_present = "explain_ir")]
    pub dump: Option<String>,
    #[arg(long, conflicts_with = "oql", required_unless_present = "oql")]
    pub sql: Option<String>,
    #[arg(long, conflicts_with = "sql", required_unless_present = "sql")]
    pub oql: Option<String>,
    #[arg(long, default_value_t = 0)]
    pub snapshot: usize,
    #[arg(long)]
    pub include_weak: bool,
    #[arg(long,default_value_t=50,value_parser=clap::value_parser!(u16).range(1..=1000))]
    pub limit: u16,
    #[arg(long, default_value_t = 0)]
    pub offset: u64,
    #[arg(
        long,
        help = "Print storage-independent IR without opening the database"
    )]
    pub explain_ir: bool,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn sql_and_oql_are_exclusive() {
        assert!(
            Cli::try_parse_from([
                "heapdump",
                "query",
                "prod",
                "--sql",
                "SELECT 1",
                "--oql",
                "SELECT * FROM Foo"
            ])
            .is_err()
        );
    }
    #[test]
    fn standalone_query_parser_needs_no_database() {
        assert!(
            Cli::try_parse_from([
                "heapdump",
                "query",
                "--oql",
                "SELECT * FROM Foo",
                "--explain-ir"
            ])
            .is_ok()
        );
        assert!(Cli::try_parse_from(["heapdump", "query", "--oql", "SELECT * FROM Foo"]).is_err());
    }
    #[test]
    fn pagination_is_bounded_and_global_flags_work_after_commands() {
        assert!(Cli::try_parse_from(["heapdump", "histogram", "prod", "--limit", "0"]).is_err());
        let args = Cli::try_parse_from([
            "heapdump",
            "object",
            "prod",
            "--id",
            "0xffffffffffffffff",
            "--format",
            "json",
        ])
        .unwrap();
        assert_eq!(args.format, OutputFormat::Json);
    }
    #[test]
    fn import_pipeline_options_are_bounded_and_independent() {
        for value in ["0", "33", "-1", "18446744073709551616", "invalid"] {
            assert!(
                Cli::try_parse_from(["heapdump", "import", "dump.hprof", "--parse-threads", value])
                    .is_err()
            );
        }
        assert!(
            Cli::try_parse_from([
                "heapdump",
                "import",
                "dump.hprof",
                "--copy-first",
                "--parallel-import"
            ])
            .is_err()
        );
        let cli = Cli::try_parse_from([
            "heapdump",
            "import",
            "dump.hprof",
            "--copy-first",
            "--parse-threads",
            "4",
        ])
        .unwrap();
        if let Command::Import(args) = cli.command {
            assert!(args.copy_first);
            assert_eq!(args.parse_threads, 4);
            assert!(!args.parallel_import);
        } else {
            panic!("expected import");
        }
    }
}
