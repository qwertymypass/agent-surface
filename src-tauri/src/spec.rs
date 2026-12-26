//! Проверка `spec` до открытия окна: агент получает точный путь к ошибке,
//! а не пустое окно у пользователя.

use serde_json::{json, Value};

/// Тип компонента, обязательные поля, поле с дочерними узлами.
const COMPONENTS: &[(&str, &[&str], Option<&str>)] = &[
    ("stack", &["children"], Some("children")),
    ("grid", &["children"], Some("children")),
    ("card", &["children"], Some("children")),
    ("section", &["children"], Some("children")),
    ("tabs", &["tabs"], None),
    ("divider", &[], None),
    // `text` | `bind`: значение задано прямо в spec или берётся из state.
    ("text", &["text|bind"], None),
    ("markdown", &["text|bind"], None),
    ("badge", &["text|bind"], None),
    ("metric", &["label", "value|bind"], None),
    ("chart", &["series|bind"], None),
    ("checklist", &["bind", "items"], None),
    ("matrix", &["bind", "rows", "columns"], None),
    ("rating", &["bind"], None),
    ("slider", &["bind"], None),
    ("select", &["bind", "options"], None),
    ("input", &["bind"], None),
    ("textarea", &["bind"], None),
    ("canvas", &["bind"], None),
    ("button", &["label", "action"], None),
];

/// Приводит spec к каноничному виду и проверяет его.
pub fn normalize(spec: Value) -> Result<Value, String> {
    // Некоторые харнессы сериализуют вложенные объекты в строку.
    let spec = match spec {
        Value::String(text) => serde_json::from_str(&text)
            .map_err(|e| format!("spec: ожидается объект, а строка не парсится как JSON: {e}"))?,
        other => other,
    };
    match spec.get("kind").and_then(Value::as_str) {
        Some("html") => match spec.get("html").and_then(Value::as_str) {
            Some(html) if !html.trim().is_empty() => Ok(json!({"kind": "html", "html": html})),
            _ => Err("spec.html: нужна непустая строка с HTML".into()),
        },
        Some("schema") => {
            let root = match spec.get("root") {
                Some(Value::Array(children)) => json!({"type": "stack", "children": children}),
                Some(root) => root.clone(),
                None => return Err("spec.root: обязателен узел или массив узлов".into()),
            };
            check(&root, "spec.root")?;
            Ok(json!({"kind": "schema", "root": root}))
        }
        _ => Err("spec.kind: ожидается \"schema\" или \"html\"".into()),
    }
}

fn check(node: &Value, path: &str) -> Result<(), String> {
    let kind = node
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{path}.type: обязательная строка"))?;
    let (_, required, children) = COMPONENTS
        .iter()
        .find(|(name, ..)| *name == kind)
        .ok_or_else(|| {
            let known: Vec<_> = COMPONENTS.iter().map(|c| c.0).collect();
            format!("{path}.type: неизвестный компонент \"{kind}\"; доступны: {}", known.join(", "))
        })?;

    for field in *required {
        if !field.split('|').any(|f| node.get(f).is_some_and(|v| !v.is_null())) {
            return Err(format!("{path} ({kind}): обязательное поле {}", field.replace('|', " или ")));
        }
    }
    if let Some(bind) = node.get("bind") {
        let ok = bind.as_str().is_some_and(|b| b.split('.').all(|part| !part.is_empty()));
        if !ok {
            return Err(format!("{path}.bind: непустая строка-ключ в state, можно с точками: \"plan.mood\""));
        }
    }
    for field in ["rows", "columns", "items"] {
        // У grid `columns` это число, у остальных это список {id, label}.
        if required.contains(&field) {
            for (i, item) in list(node, field, path)?.iter().enumerate() {
                if item.get("id").and_then(Value::as_str).is_none_or(str::is_empty) {
                    return Err(format!("{path}.{field}[{i}].id: обязательная непустая строка"));
                }
            }
        }
    }
    if kind == "select" {
        list(node, "options", path)?;
    }
    if kind == "chart" && node.get("series").is_some() {
        for (i, series) in list(node, "series", path)?.iter().enumerate() {
            if !series.get("data").is_some_and(Value::is_array) {
                return Err(format!("{path}.series[{i}].data: обязательный массив чисел"));
            }
        }
    }
    if kind == "tabs" {
        for (i, tab) in list(node, "tabs", path)?.iter().enumerate() {
            let tab_path = format!("{path}.tabs[{i}]");
            if tab.get("label").and_then(Value::as_str).is_none() {
                return Err(format!("{tab_path}.label: обязательная строка"));
            }
            check_all(tab, "children", &tab_path)?;
        }
    }
    match children {
        Some(field) => check_all(node, field, path),
        None => Ok(()),
    }
}

fn check_all(node: &Value, field: &str, path: &str) -> Result<(), String> {
    for (i, child) in list(node, field, path)?.iter().enumerate() {
        check(child, &format!("{path}.{field}[{i}]"))?;
    }
    Ok(())
}

fn list<'a>(node: &'a Value, field: &str, path: &str) -> Result<&'a Vec<Value>, String> {
    node.get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{path}.{field}: ожидается массив"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_root_array_and_stringified_spec() {
        let spec = json!({"kind": "schema", "root": [{"type": "text", "text": "hi"}]});
        let expected = json!({"kind": "schema", "root": {"type": "stack", "children": [{"type": "text", "text": "hi"}]}});
        assert_eq!(normalize(spec.clone()).unwrap(), expected);
        assert_eq!(normalize(Value::String(spec.to_string())).unwrap(), expected);
    }

    #[test]
    fn errors_point_at_the_node() {
        let bad = |root: Value| normalize(json!({"kind": "schema", "root": root})).unwrap_err();
        assert!(bad(json!([{"type": "card", "children": [{"type": "rating"}]}]))
            .starts_with("spec.root.children[0].children[0] (rating)"));
        assert!(bad(json!({"type": "carousel"})).contains("неизвестный компонент"));
        assert!(bad(json!({"type": "input", "bind": "a..b"})).contains(".bind"));
        assert!(bad(json!({"type": "matrix", "bind": "m", "rows": [{"label": "x"}], "columns": []}))
            .contains("rows[0].id"));
        assert!(normalize(json!({"kind": "html", "html": " "})).is_err());
    }
}
