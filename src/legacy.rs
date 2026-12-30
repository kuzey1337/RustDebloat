use crate::common::{Res, equal, io_error};
use crate::engine::{Catalog, list, text_of};
use crate::reg::{Key, RegValue, SZ};
use serde_json::{Map, Value, json};
use std::path::Path;

fn names() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    include_str!("../assets/legacy.tsv").lines().filter_map(|row| {
        let mut columns = row.split('\t');
        Some((columns.next()?, columns.next()?, columns.next()?))
    })
}

fn renamed(group: &str, old: &str) -> Option<&'static str> {
    names().find(|n| n.0 == group && n.1 == old).map(|n| n.2)
}

fn formerly(group: &str, new: &str) -> Option<&'static str> {
    names().find(|n| n.0 == group && n.2 == new).map(|n| n.1)
}

fn with_new_prefix(text: &str) -> String {
    match names().find(|n| n.0 == "prefix" && text.starts_with(n.1)) {
        Some((_, old, new)) => format!("{new}{}", &text[old.len()..]),
        None => text.into(),
    }
}

fn upgrade(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut upgraded = Map::new();
            for (key, field) in fields {
                let key = renamed("key", &key).unwrap_or(&key).to_string();
                let field = match (key.as_str(), field) {
                    ("kind", Value::String(s)) => json!(renamed("kind", &s).unwrap_or(&s)),
                    ("id" | "raw", Value::String(s)) => json!(with_new_prefix(&s)),
                    (_, other) => upgrade(other),
                };
                upgraded.insert(key, field);
            }
            Value::Object(upgraded)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(upgrade).collect()),
        other => other,
    }
}

pub fn journal(folder: &Path) -> Res<Option<Value>> {
    let Some(name) = formerly("file", "journal.json") else { return Ok(None) };
    match std::fs::read_to_string(folder.join(name)) {
        Ok(text) => convert(&text, &Catalog::load()?).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(e)),
    }
}

pub fn convert(text: &str, catalog: &Catalog) -> Res<Value> {
    let old: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let mut journal = upgrade(old);
    let Some(records) = journal.get_mut("records").and_then(Value::as_array_mut) else { return Ok(journal) };
    for record in records.iter_mut().filter(|r| text_of(r, "kind") == "setting") {
        let raws: Vec<String> = list(record, "previous").iter().map(|p| text_of(p, "raw")).collect();
        let same = |raw: &String, op: &str| equal(raw, op);
        let setting = catalog
            .settings
            .iter()
            .filter(|s| !raws.is_empty() && raws.iter().all(|r| s.ops.iter().any(|op| same(r, &op.raw))))
            .min_by_key(|s| s.ops.len());
        if let Some(s) = setting {
            record["id"] = json!(s.id);
            record["name"] = json!(s.name);
            record["group"] = json!(s.group);
        }
    }
    Ok(journal)
}

pub fn preference(key: &Key, name: &str) -> Option<String> {
    let old = key.s(formerly("preference", name)?)?;
    Some(renamed("choice", &old).map(String::from).unwrap_or(old))
}

pub fn move_lists(root: &Key, base: &str) {
    for (_, old, new) in names().filter(|n| n.0 == "list") {
        let Some(source) = root.look(&format!("{base}\\{old}")) else { continue };
        let Ok(target) = root.make(&format!("{base}\\{new}")) else { continue };
        let copied = source.names().iter().all(|name| match source.value(name).ok().flatten() {
            Some(value) => target.write(name, &value).is_ok(),
            None => true,
        });
        drop(source);
        if copied {
            let _ = root.delete_branch(&format!("{base}\\{old}"));
        }
    }
}

pub fn store_preferences(key: &Key, values: &[(&str, &str)]) {
    for (name, value) in values {
        let _ = key.write(name, &RegValue::string(SZ, value));
        if let Some(old) = formerly("preference", name) {
            let _ = key.delete_value(old);
        }
    }
}
