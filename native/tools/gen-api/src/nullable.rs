//! Request fields the contract marks nullable and doesn't require: a server reads a missing one
//! as "leave it alone" and `null` as "clear it", so they generate as `Option<Option<T>>`.
//! Schemas a response also carries are left alone (both mean the same there, rule 4).

use std::collections::BTreeSet;

use serde_json::Value;

/// `(schema, field)` pairs that need the two `Option`s. `spec` is the loaded document, so bodies
/// progenitor doesn't get (multipart) aren't counted.
pub fn request_fields(spec: &Value) -> BTreeSet<(String, String)> {
    let mut requests = BTreeSet::new();
    let mut responses = BTreeSet::new();
    let paths = spec.get("paths").and_then(Value::as_object);
    for path_item in paths.into_iter().flat_map(|paths| paths.values()) {
        let operations = path_item
            .as_object()
            .into_iter()
            .flat_map(|item| item.values());
        for operation in operations {
            if let Some(body) = operation.get("requestBody") {
                reach(spec, body, &mut requests);
            }
            if let Some(replies) = operation.get("responses") {
                reach(spec, replies, &mut responses);
            }
        }
    }

    let mut fields = BTreeSet::new();
    for name in requests.difference(&responses) {
        let Some(schema) = spec.pointer(&format!("/components/schemas/{name}")) else {
            continue;
        };
        let required = schema.get("required").and_then(Value::as_array);
        let properties = schema.get("properties").and_then(Value::as_object);
        for (field, property) in properties.into_iter().flatten() {
            let nullable = property.get("nullable").and_then(Value::as_bool) == Some(true);
            let is_required =
                required.is_some_and(|all| all.iter().any(|entry| entry.as_str() == Some(field)));
            if nullable && !is_required {
                fields.insert((name.clone(), field.clone()));
            }
        }
    }
    fields
}

/// Every schema `value` refers to, directly or through another.
fn reach(spec: &Value, value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(name) = map
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/components/schemas/"))
                && found.insert(name.to_owned())
                && let Some(schema) = spec.pointer(&format!("/components/schemas/{name}"))
            {
                reach(spec, schema, found);
            }
            for child in map.values() {
                reach(spec, child, found);
            }
        }
        Value::Array(items) => {
            for child in items {
                reach(spec, child, found);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::request_fields;

    #[test]
    fn only_nullable_optional_fields_of_request_only_schemas() {
        let body = |name: &str| {
            json!({ "content": { "application/json": {
                "schema": { "$ref": format!("#/components/schemas/{name}") } } } })
        };
        let text = json!({ "type": "string" });
        let nullable = json!({ "type": "string", "nullable": true });
        let spec = json!({
            "paths": { "/a": { "patch": {
                "requestBody": body("Patch"),
                "responses": { "200": body("Both") },
            }, "post": { "requestBody": body("Both"), "responses": {} } } },
            "components": { "schemas": {
                "Patch": {
                    "required": ["needed"],
                    "properties": {
                        "needed": nullable, "plain": text, "clear": nullable,
                        "inner": { "allOf": [{ "$ref": "#/components/schemas/Inner" }] },
                    },
                },
                "Inner": { "properties": { "deep": nullable } },
                "Both": { "properties": { "clear": nullable } },
            } },
        });
        let found: Vec<(String, String)> = request_fields(&spec).into_iter().collect();
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(found, [pair("Inner", "deep"), pair("Patch", "clear")]);
    }
}
