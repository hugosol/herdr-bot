use super::{DefinitionRevision, JsonObject};
use crate::scheduler::object_array;
use serde::{Deserialize, Deserializer, Serialize, de::{Error, IntoDeserializer, MapAccess, Visitor}};
use std::collections::{BTreeMap, btree_map::Entry};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkflowMap {
    pub(crate) title: String,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    pub(crate) group: Option<String>,
    pub(crate) description: String,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    pub(crate) default_manager_task_id: Option<String>,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    pub(crate) default_dock: Option<String>,
    #[serde(deserialize_with = "object_array")]
    pub(crate) variables: Vec<MapVariable>,
    #[serde(default, deserialize_with = "public_inputs")]
    pub(crate) inputs: BTreeMap<String, MapInput>,
    #[serde(default, deserialize_with = "bindings")]
    pub(crate) outputs: BTreeMap<String, String>,
    #[serde(deserialize_with = "named_map")]
    pub(crate) nodes: BTreeMap<String, JsonObject<MapNode>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapVariable {
    #[serde(deserialize_with = "name")]
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) description: String,
    #[serde(default, deserialize_with = "variable_default", skip_serializing_if = "Option::is_none")]
    pub(crate) default: Option<VariableDefault>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields, expecting = "a file default {path, dock_id?} or a text default {text}")]
pub(crate) enum VariableDefault {
    File {
        path: String,
        #[serde(default, deserialize_with = "present_value", skip_serializing_if = "Option::is_none")]
        dock_id: Option<String>,
    },
    Text { text: String },
}

fn variable_default<'de, D: Deserializer<'de>>(d: D) -> Result<Option<VariableDefault>, D::Error> {
    JsonObject::deserialize(d).map(|JsonObject(value)| Some(value))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapInput {
    #[serde(deserialize_with = "name")]
    pub(crate) variable: String,
    #[serde(deserialize_with = "string_enum")]
    pub(crate) mode: InputMode,
    pub(crate) required: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum InputMode { File, Text }

#[derive(Deserialize, Serialize)]
#[serde(untagged, expecting = "a Dock ID or a dynamic Dock object")]
pub(crate) enum NodeDock {
    Fixed(String),
    Dynamic(JsonObject<DynamicDock>),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DynamicDock {
    #[serde(rename = "type", deserialize_with = "string_enum")]
    kind: DynamicDockType,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    input_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DynamicDockType { Dynamic }

impl NodeDock {
    pub(crate) fn fixed(&self) -> Option<&str> {
        match self { Self::Fixed(id) => Some(id), Self::Dynamic(_) => None }
    }

    pub(crate) fn input_id(&self) -> Option<&str> {
        match self { Self::Fixed(_) => None, Self::Dynamic(dock) => dock.0.input_id.as_deref() }
    }
}

fn default_auto_approved() -> bool { true }

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNode {
    pub(crate) title: String,
    pub(crate) bot_id: String,
    #[serde(default, deserialize_with = "present_value", skip_serializing_if = "Option::is_none")]
    pub(crate) manager_task_id: Option<String>,
    pub(crate) input_message: String,
    #[serde(default, deserialize_with = "present_value", skip_serializing_if = "Option::is_none")]
    pub(crate) skill_args: Option<String>,
    #[serde(default, deserialize_with = "bindings")]
    pub(crate) inputs: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "bindings")]
    pub(crate) outputs: BTreeMap<String, String>,
    #[serde(default = "default_auto_approved")]
    pub(crate) auto_approved: bool,
    #[serde(default)]
    pub(crate) auto_close: bool,
    #[serde(default)]
    pub(crate) end_node: bool,
    pub(crate) dock: NodeDock,
    pub(crate) blocked_by: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapRulesEdit {
    #[serde(deserialize_with = "object_array")]
    pub(super) variables: Vec<MapVariable>,
    #[serde(default, deserialize_with = "public_inputs")]
    pub(super) inputs: BTreeMap<String, MapInput>,
    #[serde(default, deserialize_with = "bindings")]
    pub(super) outputs: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    pub(super) default_manager_task_id: Option<String>,
    #[serde(default, deserialize_with = "optional_name", skip_serializing_if = "Option::is_none")]
    pub(super) default_dock: Option<String>,
    pub(super) revision: DefinitionRevision,
}

pub(super) fn parse_object<'de, T: Deserialize<'de>>(source: &'de str) -> Result<JsonObject<T>, String> {
    let mut d = serde_json::Deserializer::from_str(source);
    let value = serde_path_to_error::deserialize(&mut d).map_err(|error| error.to_string())?;
    d.end().map_err(|error| error.to_string())?;
    Ok(value)
}

// A missing optional field is valid. Deserializing a present field as T rejects null.
fn present_value<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

// Serde's unit enums also accept {"variant": null}, which is not a string.
fn string_enum<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(d)?.into_deserializer())
}

pub(super) fn valid_name(value: &str) -> bool {
    !value.is_empty() && value.trim() == value
}

fn name<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if !valid_name(&value) {
        return Err(D::Error::custom(format!("名称不能为空或包含首尾空白：{value:?}")));
    }
    Ok(value)
}

fn optional_name<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    name(d).map(Some)
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Name(#[serde(deserialize_with = "name")] String);

fn bindings<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    named_values(d, |Name(value)| value)
}

fn public_inputs<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, MapInput>, D::Error> {
    named_values(d, |JsonObject(value)| value)
}

pub(crate) fn named_map<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<BTreeMap<String, T>, D::Error> {
    named_values(d, std::convert::identity)
}

// Deserialize each entry directly. Collecting into Value or BTreeMap first loses duplicate keys.
fn named_values<'de, D: Deserializer<'de>, V: Deserialize<'de>, T>(
    d: D, unpack: fn(V) -> T,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct NamedValues<V, T>(fn(V) -> T);
    impl<'de, V: Deserialize<'de>, T> Visitor<'de> for NamedValues<V, T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a JSON object with unique names")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut entries: M) -> Result<Self::Value, M::Error> {
            let mut values = BTreeMap::new();
            while let Some(Name(key)) = entries.next_key()? {
                match values.entry(key) {
                    Entry::Occupied(entry) => return Err(M::Error::custom(format!("重复的 JSON 键：{}", entry.key()))),
                    Entry::Vacant(entry) => { entry.insert((self.0)(entries.next_value()?)); }
                }
            }
            Ok(values)
        }
    }
    d.deserialize_map(NamedValues(unpack))
}
