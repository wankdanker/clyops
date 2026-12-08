//! Reading records from CSV, TSV, JSON and JSONL (spec/SPEC.md section 16).

use serde_json::{Map, Value};

/// A record: a JSON object, numbered from 1 in file order.
pub type Record = Map<String, Value>;

/// Input formats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    Jsonl,
}

impl Format {
    /// The format named by `--format`.
    pub fn parse(name: &str) -> Option<Format> {
        match name {
            "csv" => Some(Format::Csv),
            "tsv" => Some(Format::Tsv),
            "json" => Some(Format::Json),
            "jsonl" | "ndjson" => Some(Format::Jsonl),
            _ => None,
        }
    }

    /// The format a file name's extension implies.
    pub fn from_path(path: &str) -> Option<Format> {
        let ext = std::path::Path::new(path).extension()?.to_string_lossy().to_ascii_lowercase();
        Format::parse(&ext)
    }
}

/// Parse `text` as `format`. Errors name the line (CSV, TSV, JSONL) or the
/// record (JSON); every bad record is reported, not just the first.
pub fn parse(text: &str, format: Format) -> Result<Vec<Record>, Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let one = |e: String| vec![e];
    match format {
        Format::Csv => table(csv_rows(text).map_err(one)?),
        Format::Tsv => table(tsv_rows(text)),
        Format::Json => {
            let value: Value = serde_json::from_str(text).map_err(|e| one(format!("invalid JSON: {e}")))?;
            let Value::Array(items) = value else { return Err(one("a JSON file must hold an array of objects".into())) };
            collect(items.into_iter().enumerate().map(|(i, item)| match item {
                Value::Object(map) => Ok(map),
                _ => Err(format!("record {} is not an object", i + 1)),
            }))
        }
        Format::Jsonl => collect(text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()).map(|(n, line)| {
            match serde_json::from_str::<Value>(line) {
                Ok(Value::Object(map)) => Ok(map),
                Ok(_) => Err(format!("line {}: not a JSON object", n + 1)),
                Err(e) => Err(format!("line {}: invalid JSON: {e}", n + 1)),
            }
        })),
    }
}

/// The records, or every error.
fn collect(items: impl Iterator<Item = Result<Record, String>>) -> Result<Vec<Record>, Vec<String>> {
    let (mut records, mut errors) = (Vec::new(), Vec::new());
    for item in items {
        match item {
            Ok(r) => records.push(r),
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(records)
    } else {
        Err(errors)
    }
}

/// A header row and data rows, each with the line it starts on.
type Rows = Vec<(usize, Vec<String>)>;

fn table(rows: Rows) -> Result<Vec<Record>, Vec<String>> {
    let mut rows = rows.into_iter();
    let Some((header_line, header)) = rows.next() else { return Ok(Vec::new()) };
    // A repeated name would silently keep only the last column's value.
    let mut seen = std::collections::HashSet::new();
    let duplicates: Vec<String> = header
        .iter()
        .filter(|name| !seen.insert(name.as_str()))
        .map(|name| format!("line {header_line}: the header names '{name}' twice"))
        .collect();
    if !duplicates.is_empty() {
        return Err(duplicates);
    }
    collect(rows.map(|(line, fields)| {
        if fields.len() != header.len() {
            return Err(format!("line {line}: {} fields, but the header has {}", fields.len(), header.len()));
        }
        Ok(header.iter().cloned().zip(fields.into_iter().map(Value::String)).collect())
    }))
}

/// Whether a row is a blank line (one empty, unquoted field).
fn blank(fields: &[String], quoted: bool) -> bool {
    !quoted && fields.len() == 1 && fields[0].is_empty()
}

fn tsv_rows(text: &str) -> Rows {
    let mut out = Vec::new();
    for (n, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let fields: Vec<String> = line.split('\t').map(str::to_string).collect();
        if !blank(&fields, false) {
            out.push((n + 1, fields));
        }
    }
    out
}

/// RFC 4180: quoted fields may hold commas, `""` and line endings.
fn csv_rows(text: &str) -> Result<Rows, String> {
    let mut out = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let (mut line, mut start, mut quoted_row) = (1, 1, false);
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    // Just past a closing quote, only a separator or a line ending may follow.
    let mut closed = false;
    while let Some(c) = chars.next() {
        if closed && !matches!(c, ',' | '\n' | '\r') {
            return Err(format!("line {line}: text after a closing quote"));
        }
        closed = false;
        if in_quotes {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => {
                    in_quotes = false;
                    closed = true;
                }
                '\n' => {
                    line += 1;
                    field.push(c);
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                in_quotes = true;
                quoted_row = true;
            }
            '"' => return Err(format!("line {line}: a quote inside an unquoted field")),
            ',' => fields.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                fields.push(std::mem::take(&mut field));
                if !blank(&fields, quoted_row) {
                    out.push((start, std::mem::take(&mut fields)));
                }
                fields.clear();
                line += 1;
                start = line;
                quoted_row = false;
            }
            _ => field.push(c),
        }
    }
    if in_quotes {
        return Err(format!("line {start}: unterminated quoted field"));
    }
    fields.push(field);
    if !blank(&fields, quoted_row) {
        out.push((start, fields));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quotes_and_newlines() {
        let rows = parse("a,b\r\n\"x, \"\"y\"\"\",\"1\n2\"\n\nplain,\n", Format::Csv).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["a"], "x, \"y\"");
        assert_eq!(rows[0]["b"], "1\n2");
        assert_eq!(rows[1]["b"], "");
    }

    #[test]
    fn csv_field_counts_are_all_reported() {
        let err = parse("a,b\n1,2\n3\n4,5,6\n", Format::Csv).unwrap_err();
        assert_eq!(err, ["line 3: 1 fields, but the header has 2", "line 4: 3 fields, but the header has 2"]);
    }

    #[test]
    fn csv_rejects_text_after_a_closing_quote_and_duplicate_headers() {
        assert_eq!(parse("a,b\n\"foo\"bar,baz\n", Format::Csv).unwrap_err(), ["line 2: text after a closing quote"]);
        assert_eq!(parse("a,b\n\"x\"\r\n", Format::Csv).unwrap_err(), ["line 2: 1 fields, but the header has 2"]);
        assert!(parse("a\n\"x\"\r\n\"y\"", Format::Csv).is_ok());
        assert_eq!(parse("a,b,a\n1,2,3\n", Format::Csv).unwrap_err(), ["line 1: the header names 'a' twice"]);
    }

    #[test]
    fn bom_and_tsv() {
        let rows = parse("\u{feff}a\tb\n1\t2\n", Format::Tsv).unwrap();
        assert_eq!(rows[0]["a"], "1");
    }

    #[test]
    fn json_and_jsonl() {
        assert_eq!(parse("[{\"a\":1}]", Format::Json).unwrap()[0]["a"], 1);
        assert_eq!(parse("[1, {}, 2]", Format::Json).unwrap_err(), ["record 1 is not an object", "record 3 is not an object"]);
        let rows = parse("{\"a\":[1,2]}\n\n{\"a\":null}\n", Format::Jsonl).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(parse("{}\n[]\n", Format::Jsonl).unwrap_err()[0].starts_with("line 2"));
    }
}
