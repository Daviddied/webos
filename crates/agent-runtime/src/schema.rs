//! Validation JSON Schema — sous-ensemble v1 (§5.9.1) :
//! `type` (`object`,`string`,`integer`,`boolean`,`array`), `required`,
//! `properties`, `additionalProperties:false`, `enum`, `minLength`,
//! `maxLength`, `minimum`, `maximum`, `items`, `maxProperties`.
//! Tout autre mot-clé est **ignoré**. Aucune dépendance externe.

use serde_json::Value;

/// Valide `value` contre `schema`. En cas d'échec, retourne un message
/// lisible qui nomme le champ fautif (utilisé comme `TOOL_BAD_ARGS.message`).
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    validate_at(schema, value, "$")
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "integer"
            } else {
                "number"
            }
        }
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn matches_type(expected: &str, v: &Value) -> bool {
    match expected {
        "object" => v.is_object(),
        "string" => v.is_string(),
        "integer" => {
            v.is_i64()
                || v.is_u64()
                || v.as_f64()
                    .is_some_and(|f| f.fract() == 0.0 && f.is_finite() && v.is_number())
        }
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "null" => v.is_null(),
        _ => true, // type inconnu → ignoré (mot-clé non supporté)
    }
}

fn validate_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let Some(obj) = schema.as_object() else {
        return Ok(()); // schéma non-objet : rien à valider
    };
    if let Some(t) = obj.get("type").and_then(Value::as_str) {
        if !matches_type(t, value) {
            return Err(format!(
                "{path}: type attendu {t}, reçu {}",
                type_name(value)
            ));
        }
    }
    if let Some(list) = obj.get("enum").and_then(Value::as_array) {
        if !list.iter().any(|e| e == value) {
            let allowed: Vec<String> = list.iter().map(|e| e.to_string()).collect();
            return Err(format!("{path}: valeur hors enum [{}]", allowed.join(", ")));
        }
    }
    match value {
        Value::String(s) => {
            let len = s.chars().count();
            if let Some(min) = obj.get("minLength").and_then(Value::as_u64) {
                if len < min as usize {
                    return Err(format!("{path}: longueur {len} < minLength {min}"));
                }
            }
            if let Some(max) = obj.get("maxLength").and_then(Value::as_u64) {
                if len > max as usize {
                    return Err(format!("{path}: longueur {len} > maxLength {max}"));
                }
            }
        }
        Value::Number(n) => {
            let Some(f) = n.as_f64() else { return Ok(()) };
            if let Some(min) = obj.get("minimum").and_then(Value::as_f64) {
                if f < min {
                    return Err(format!("{path}: {f} < minimum {min}"));
                }
            }
            if let Some(max) = obj.get("maximum").and_then(Value::as_f64) {
                if f > max {
                    return Err(format!("{path}: {f} > maximum {max}"));
                }
            }
        }
        Value::Array(items) => {
            if let Some(item_schema) = obj.get("items") {
                for (i, item) in items.iter().enumerate() {
                    validate_at(item_schema, item, &format!("{path}[{i}]"))?;
                }
            }
        }
        Value::Object(map) => {
            if let Some(required) = obj.get("required").and_then(Value::as_array) {
                for r in required.iter().filter_map(Value::as_str) {
                    if !map.contains_key(r) {
                        return Err(format!("{path}: champ requis manquant « {r} »"));
                    }
                }
            }
            if let Some(max_props) = obj.get("maxProperties").and_then(Value::as_u64) {
                if map.len() as u64 > max_props {
                    return Err(format!(
                        "{path}: {} propriétés > maxProperties {max_props}",
                        map.len()
                    ));
                }
            }
            let props = obj.get("properties").and_then(Value::as_object);
            if obj.get("additionalProperties").and_then(Value::as_bool) == Some(false) {
                if let Some(props) = props {
                    for k in map.keys() {
                        if !props.contains_key(k) {
                            return Err(format!(
                                "{path}: propriété inconnue « {k} » (additionalProperties:false)"
                            ));
                        }
                    }
                }
            }
            if let Some(props) = props {
                for (k, v) in map {
                    if let Some(sub) = props.get(k) {
                        validate_at(sub, v, &format!("{path}.{k}"))?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path", "content"],
            "properties": {
                "path": { "type": "string", "maxLength": 256 },
                "content": { "type": "string", "maxLength": 65536 },
                "mode": { "type": "string", "enum": ["overwrite", "create", "append"] }
            }
        })
    }

    #[test]
    fn accepts_valid_object() {
        assert!(validate(&schema(), &json!({ "path": "/a.md", "content": "x" })).is_ok());
        assert!(validate(
            &schema(),
            &json!({ "path": "/a.md", "content": "x", "mode": "create" })
        )
        .is_ok());
    }

    #[test]
    fn rejects_missing_required_and_names_field() {
        let e = validate(&schema(), &json!({ "path": "/a.md" })).unwrap_err();
        assert!(e.contains("content"), "message = {e}");
    }

    #[test]
    fn rejects_additional_property() {
        let e = validate(
            &schema(),
            &json!({ "path": "/a.md", "content": "x", "evil": 1 }),
        )
        .unwrap_err();
        assert!(e.contains("evil"), "message = {e}");
    }

    #[test]
    fn rejects_wrong_type_enum_bounds() {
        assert!(validate(&schema(), &json!({ "path": 1, "content": "x" })).is_err());
        assert!(validate(
            &schema(),
            &json!({ "path": "/a", "content": "x", "mode": "w" })
        )
        .is_err());
        let e = validate(
            &schema(),
            &json!({ "path": "x".repeat(300), "content": "x" }),
        )
        .unwrap_err();
        assert!(e.contains("maxLength"), "message = {e}");
    }

    #[test]
    fn integer_arrays_and_minimum() {
        let s = json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "depth": { "type": "integer", "minimum": 1, "maximum": 3 },
                "tags": { "type": "array", "items": { "type": "string", "minLength": 2 } },
                "args": { "type": "object", "maxProperties": 0 }
            }
        });
        assert!(validate(&s, &json!({ "depth": 2, "tags": ["ab"], "args": {} })).is_ok());
        assert!(validate(&s, &json!({ "depth": 4 })).is_err());
        assert!(validate(&s, &json!({ "depth": 0 })).is_err());
        assert!(validate(&s, &json!({ "depth": 1.5 })).is_err());
        assert!(validate(&s, &json!({ "depth": 2, "tags": ["a"] })).is_err());
        assert!(validate(&s, &json!({ "depth": 2, "tags": [3] })).is_err());
        assert!(validate(&s, &json!({ "args": { "x": 1 } })).is_err());
    }

    #[test]
    fn empty_object_schema() {
        let s = json!({ "type": "object", "additionalProperties": false, "properties": {} });
        assert!(validate(&s, &json!({})).is_ok());
        assert!(validate(&s, &json!({ "x": 1 })).is_err());
    }
}
