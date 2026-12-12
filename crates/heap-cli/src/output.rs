//! Result rendering keeps diagnostics/progress separate from script-consumable output.
use std::io::{self, Write};

use serde_json::{Value, json};

use crate::args::OutputFormat;
use crate::error::{CliError, Result};

pub fn success(format: OutputFormat, code: &str, message: &str, data: &Value) -> Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    match format {
        OutputFormat::Json => {
            serde_json::to_writer(
                &mut out,
                &json!({"code":code,"message":message,"data":data}),
            )?;
            writeln!(out)?;
        }
        OutputFormat::Table => render(&mut out, data, 0)?,
    }
    Ok(())
}

pub fn failure(format: OutputFormat, error: &CliError) -> Result<()> {
    match format {
        OutputFormat::Json => success(format, error.code, &error.message, &Value::Null),
        OutputFormat::Table => {
            writeln!(io::stderr().lock(), "{error}")?;
            Ok(())
        }
    }
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(s) => s
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t"),
        Value::Null => "—".into(),
        other => other.to_string(),
    }
}

fn render(out: &mut impl Write, value: &Value, depth: usize) -> io::Result<()> {
    match value {
        Value::Object(map) if map.contains_key("items") => {
            if let Some(items) = map.get("items") {
                render(out, items, depth)?;
            }
            for (key, value) in map.iter().filter(|(key, _)| key.as_str() != "items") {
                writeln!(out, "{key}: {}", scalar(value))?;
            }
        }
        Value::Array(rows) if !rows.is_empty() && rows.iter().all(Value::is_object) => {
            let columns: Vec<String> = rows
                .iter()
                .filter_map(Value::as_object)
                .flat_map(|row| row.keys().cloned())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let cells: Vec<Vec<String>> = rows
                .iter()
                .map(|row| {
                    columns
                        .iter()
                        .map(|key| {
                            let text = scalar(&row[key]);
                            if text.chars().count() > 100 {
                                format!("{}…", text.chars().take(99).collect::<String>())
                            } else {
                                text
                            }
                        })
                        .collect()
                })
                .collect();
            let widths: Vec<usize> = columns
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    cells
                        .iter()
                        .map(|row| row[i].chars().count())
                        .max()
                        .unwrap_or(0)
                        .max(name.chars().count())
                })
                .collect();
            let print_row = |out: &mut dyn Write, row: &[String]| -> io::Result<()> {
                for (i, cell) in row.iter().enumerate() {
                    if i > 0 {
                        write!(out, "  ")?;
                    }
                    write!(
                        out,
                        "{cell}{}",
                        " ".repeat(widths[i] - cell.chars().count())
                    )?;
                }
                writeln!(out)
            };
            print_row(out, &columns)?;
            print_row(
                out,
                &widths
                    .iter()
                    .map(|width| "─".repeat(*width))
                    .collect::<Vec<_>>(),
            )?;
            for row in cells {
                print_row(out, &row)?;
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                if value.is_object() || value.is_array() {
                    writeln!(out, "{}{key}:", "  ".repeat(depth))?;
                    render(out, value, depth + 1)?;
                } else {
                    writeln!(out, "{}{key}: {}", "  ".repeat(depth), scalar(value))?;
                }
            }
        }
        Value::Array(rows) if rows.is_empty() => writeln!(out, "(no results)")?,
        Value::Array(rows) => {
            for row in rows {
                writeln!(out, "{}{}", "  ".repeat(depth), scalar(row))?;
            }
        }
        value => writeln!(out, "{}{}", "  ".repeat(depth), scalar(value))?,
    }
    Ok(())
}
