//! Две операции над JSON-состоянием: слияние (RFC 7396) и diff.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Глубокое слияние по RFC 7396 (JSON Merge Patch): объекты сливаются рекурсивно,
/// массивы и скаляры заменяются целиком, `null` удаляет ключ.
pub fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let map = target.as_object_mut().expect("target is an object");
    for (key, value) in patch {
        if value.is_null() {
            map.shift_remove(key);
        } else {
            merge(map.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

/// Дополняет `target` отсутствующими ключами из `defaults`, ничего не перезаписывая.
pub fn fill_missing(target: &mut Value, defaults: &Value) {
    let (Value::Object(target), Value::Object(defaults)) = (target, defaults) else {
        return;
    };
    for (key, value) in defaults {
        match target.get_mut(key) {
            Some(existing) => fill_missing(existing, value),
            None => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    /// JSON Pointer (RFC 6901), например `/plan/cells/api`.
    pub path: String,
    pub op: Op,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Add,
    Remove,
    Replace,
}

pub fn diff(from: &Value, to: &Value) -> Vec<Change> {
    let mut out = Vec::new();
    walk(from, to, &mut String::new(), &mut out);
    out
}

fn walk(from: &Value, to: &Value, path: &mut String, out: &mut Vec<Change>) {
    match (from, to) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, old) in a {
                match b.get(key) {
                    Some(new) => at(path, key, |p| walk(old, new, p, out)),
                    None => at(path, key, |p| {
                        out.push(change(p, Op::Remove, Some(old), None))
                    }),
                }
            }
            for (key, new) in b.iter().filter(|(key, _)| !a.contains_key(*key)) {
                at(path, key, |p| out.push(change(p, Op::Add, None, Some(new))));
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (old, new)) in a.iter().zip(b).enumerate() {
                at(path, &i.to_string(), |p| walk(old, new, p, out));
            }
        }
        _ if from != to => out.push(change(path, Op::Replace, Some(from), Some(to))),
        _ => {}
    }
}

fn at(path: &mut String, key: &str, f: impl FnOnce(&mut String)) {
    let len = path.len();
    path.push('/');
    path.push_str(&key.replace('~', "~0").replace('/', "~1"));
    f(path);
    path.truncate(len);
}

fn change(path: &str, op: Op, from: Option<&Value>, to: Option<&Value>) -> Change {
    Change {
        path: path.to_owned(),
        op,
        from: from.cloned(),
        to: to.cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_is_deep_and_null_removes() {
        let mut state = json!({"a": {"x": 1, "y": 2}, "list": [1, 2], "keep": true});
        merge(&mut state, &json!({"a": {"y": null, "z": {"q": 3}}, "list": [9]}));
        assert_eq!(state, json!({"a": {"x": 1, "z": {"q": 3}}, "list": [9], "keep": true}));
    }

    #[test]
    fn fill_missing_never_overwrites() {
        let mut state = json!({"mood": 5, "plan": {"a": "done"}});
        fill_missing(&mut state, &json!({"mood": 1, "note": "", "plan": {"a": "todo", "b": "todo"}}));
        assert_eq!(state, json!({"mood": 5, "plan": {"a": "done", "b": "todo"}, "note": ""}));
    }

    #[test]
    fn diff_reports_pointer_paths() {
        let changes = diff(
            &json!({"a": 1, "gone": true, "k/e": {"y": 1}, "arr": [1, 2]}),
            &json!({"a": 2, "k/e": {"y": 1, "z": 0}, "arr": [1, 3]}),
        );
        let brief: Vec<_> = changes.iter().map(|c| (c.path.as_str(), c.op)).collect();
        assert_eq!(
            brief,
            [("/a", Op::Replace), ("/gone", Op::Remove), ("/k~1e/z", Op::Add), ("/arr/1", Op::Replace)]
        );
        assert!(diff(&json!({"a": [1]}), &json!({"a": [1]})).is_empty());
    }
}
