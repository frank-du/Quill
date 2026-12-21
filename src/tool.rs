use crate::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool_call_id: String,
    pub name: String,
    pub arguments: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ToolDescriptor {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolDescriptor {
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }

    pub fn strings(
        name: impl Into<String>,
        description: impl Into<String>,
        fields: BTreeMap<String, String>,
    ) -> Self {
        let required: Vec<_> = fields.keys().cloned().collect();
        let properties: Map<_, _> = fields
            .into_iter()
            .map(|(key, description)| {
                (
                    key,
                    json!({"type":"string", "description":description, "minLength":1, "x-quill-nonblank":true}),
                )
            })
            .collect();
        Self::new(
            name,
            description,
            json!({"type":"object", "properties":properties, "required": required, "additionalProperties": false}),
        )
    }

    pub fn accepts_arguments(&self, arguments: &Map<String, Value>) -> bool {
        self.parameters.get("type").and_then(Value::as_str) == Some("object")
            && valid_value(&Value::Object(arguments.clone()), &self.parameters)
    }
}

fn valid_value(value: &Value, schema: &Value) -> bool {
    let Some(fields) = schema.as_object() else {
        return false;
    };
    let type_matches = match fields.get("type") {
        None => true,
        Some(kind) => match kind.as_str() {
            Some("object") => value.is_object(),
            Some("array") => value.is_array(),
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("number") => value.is_number(),
            Some("integer") => value.as_number().is_some_and(|n| {
                n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0)
            }),
            Some("null") => value.is_null(),
            _ => false,
        },
    };
    if !type_matches {
        return false;
    }
    if let Some(allowed) = fields.get("enum") {
        if !allowed
            .as_array()
            .is_some_and(|options| options.iter().any(|option| json_equal(option, value)))
        {
            return false;
        }
    }
    if let Some(object) = value.as_object() {
        if !valid_object(object, fields) {
            return false;
        }
    }
    if let (Some(items), Some(values)) = (fields.get("items"), value.as_array()) {
        if !values.iter().all(|item| valid_value(item, items)) {
            return false;
        }
    }
    if let Some(number) = value.as_f64() {
        if fields
            .get("minimum")
            .is_some_and(|v| v.as_f64().is_none_or(|min| number < min))
            || fields
                .get("maximum")
                .is_some_and(|v| v.as_f64().is_none_or(|max| number > max))
        {
            return false;
        }
    }
    if let Some(text) = value.as_str() {
        if fields.get("minLength").is_some_and(|v| {
            v.as_u64()
                .is_none_or(|min| (text.chars().count() as u64) < min)
        }) {
            return false;
        }
        if fields.get("x-quill-nonblank") == Some(&Value::Bool(true)) && text.trim().is_empty() {
            return false;
        }
    }
    true
}

fn valid_object(object: &Map<String, Value>, schema: &Map<String, Value>) -> bool {
    if let Some(required) = schema.get("required") {
        let Some(required) = required.as_array() else {
            return false;
        };
        if required
            .iter()
            .any(|key| key.as_str().is_none_or(|key| !object.contains_key(key)))
        {
            return false;
        }
    }
    let properties = match schema.get("properties") {
        Some(properties) => match properties.as_object() {
            Some(properties) => Some(properties),
            None => return false,
        },
        None => None,
    };
    for (name, value) in object {
        if let Some(field) = properties.and_then(|properties| properties.get(name)) {
            if !valid_value(value, field) {
                return false;
            }
        } else {
            match schema.get("additionalProperties") {
                None | Some(Value::Bool(true)) => {}
                Some(field @ Value::Object(_)) if valid_value(value, field) => {}
                _ => return false,
            }
        }
    }
    true
}

fn json_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) if a.is_f64() || b.is_f64() => {
            a.as_f64() == b.as_f64()
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|value| json_equal(v, value)))
        }
        _ => left == right,
    }
}

#[derive(Default)]
pub(crate) struct ToolRegistry {
    tools: BTreeMap<String, ToolDescriptor>,
}

impl ToolRegistry {
    pub fn new(tools: Vec<ToolDescriptor>) -> Result<Self, Error> {
        let mut registry = Self::default();
        for tool in tools {
            if tool.name.trim().is_empty()
                || tool.parameters.get("type").and_then(Value::as_str) != Some("object")
                || registry.tools.contains_key(&tool.name)
            {
                return Err(Error::new(
                    ErrorKind::InvalidTool,
                    "Tools require unique nonempty names and an object parameter schema",
                ));
            }
            registry.tools.insert(tool.name.clone(), tool);
        }
        Ok(registry)
    }

    pub fn allowed(&self, names: &[String]) -> Vec<ToolDescriptor> {
        let mut descriptors = Vec::new();
        for name in names {
            if descriptors
                .iter()
                .any(|tool: &ToolDescriptor| tool.name == *name)
            {
                continue;
            }
            if let Some(tool) = self.tools.get(name) {
                descriptors.push(tool.clone());
            }
        }
        descriptors
    }
}
