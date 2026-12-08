//! `{{ row.FIELD }}` templates (spec/SPEC.md section 16).

use crate::records::Record;
use serde_json::Value;

/// One expression inside `{{ }}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// `row.FIELD`, FIELD as written.
    Row(String),
    /// `each.row`: the record number.
    Number,
    /// `each.file`: the file as given.
    File,
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Expr(Expr),
}

/// A parsed template.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    parts: Vec<Part>,
}

/// What filling in a template gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Filled {
    /// Exactly one template whose field is missing, null or empty.
    Unset,
    /// Exactly one template: the field's value as is.
    Value(Value),
    /// Anything else: text.
    Text(String),
}

/// What templates can refer to besides the record.
pub struct Context<'a> {
    pub number: usize,
    pub file: &'a str,
}

impl Template {
    pub fn parse(text: &str) -> Result<Template, String> {
        let mut parts = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find("{{") {
            if at > 0 {
                parts.push(Part::Text(rest[..at].to_string()));
            }
            let after = &rest[at + 2..];
            let Some(end) = after.find("}}") else { return Err(format!("unclosed '{{{{' in '{text}'")) };
            let expr = after[..end].trim();
            parts.push(Part::Expr(match expr {
                "each.row" => Expr::Number,
                "each.file" => Expr::File,
                _ => match expr.strip_prefix("row.") {
                    Some(field) if !field.is_empty() => Expr::Row(field.to_string()),
                    _ => {
                        return Err(format!(
                            "unknown template value '{{{{{expr}}}}}' (expected row.FIELD, each.row or each.file)"
                        ))
                    }
                },
            }));
            rest = &after[end + 2..];
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_string()));
        }
        Ok(Template { parts })
    }

    /// The `row.FIELD` names used.
    pub fn fields(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|p| match p {
            Part::Expr(Expr::Row(f)) => Some(f.as_str()),
            _ => None,
        })
    }

    /// Whether it uses any template at all.
    pub fn is_literal(&self) -> bool {
        self.parts.iter().all(|p| matches!(p, Part::Text(_)))
    }

    pub fn fill(&self, record: &Record, ctx: &Context) -> Result<Filled, String> {
        let value = |expr: &Expr| -> Option<Value> {
            match expr {
                Expr::Row(field) => lookup(record, field).cloned(),
                Expr::Number => Some(Value::from(ctx.number)),
                Expr::File => Some(Value::from(ctx.file)),
            }
        };
        if let [Part::Expr(expr)] = self.parts.as_slice() {
            return Ok(match value(expr) {
                None | Some(Value::Null) => Filled::Unset,
                Some(Value::String(s)) if s.is_empty() => Filled::Unset,
                Some(v) => Filled::Value(v),
            });
        }
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(t) => out.push_str(t),
                Part::Expr(expr) => match value(expr) {
                    Some(v) => out.push_str(&text(&v)),
                    None => {
                        let Expr::Row(field) = expr else { unreachable!() };
                        return Err(format!("no field '{field}'"));
                    }
                },
            }
        }
        Ok(Filled::Text(out))
    }
}

/// A field: the whole name first, then a dot path into nested objects.
pub fn lookup<'a>(record: &'a Record, field: &str) -> Option<&'a Value> {
    if let Some(v) = record.get(field) {
        return Some(v);
    }
    let mut parts = field.split('.');
    let mut current = record.get(parts.next()?)?;
    for part in parts {
        current = current.as_object()?.get(part)?;
    }
    Some(current)
}

/// Whether some record has the field, or the first part of its dot path.
pub fn known(records: &[Record], field: &str) -> bool {
    let first = field.split('.').next().unwrap_or(field);
    records.iter().any(|r| r.contains_key(field) || r.contains_key(first))
}

/// A value as text: strings as given, null as '', the rest as JSON.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(v: Value) -> Record {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn fills() {
        let r = rec(json!({"id": 7, "a b": "x", "n": {"k": "v"}, "e": "", "z": null}));
        let ctx = Context { number: 3, file: "f.csv" };
        let fill = |t: &str| Template::parse(t).unwrap().fill(&r, &ctx);
        assert_eq!(fill("build/{{row.id}}").unwrap(), Filled::Text("build/7".into()));
        assert_eq!(fill("{{ row.a b }}").unwrap(), Filled::Value(json!("x")));
        assert_eq!(fill("{{row.n.k}}").unwrap(), Filled::Value(json!("v")));
        assert_eq!(fill("{{row.e}}").unwrap(), Filled::Unset);
        assert_eq!(fill("{{row.z}}").unwrap(), Filled::Unset);
        assert_eq!(fill("{{row.missing}}").unwrap(), Filled::Unset);
        assert_eq!(fill("x{{row.missing}}").unwrap_err(), "no field 'missing'");
        assert_eq!(fill("{{each.row}}-{{each.file}}").unwrap(), Filled::Text("3-f.csv".into()));
        assert_eq!(fill("plain").unwrap(), Filled::Text("plain".into()));
    }

    #[test]
    fn errors() {
        assert!(Template::parse("{{row.x").unwrap_err().contains("unclosed"));
        assert!(Template::parse("{{params.x}}").unwrap_err().contains("unknown template value '{{params.x}}'"));
    }
}
