//! Retired fields belong only to launch snapshots and history records. Never
//! walk arbitrary user parameters looking for keys or touch deployment defaults.
use std::{collections::HashSet, fmt};
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde_json::{Value, value::RawValue};

pub(crate) fn remove_placement(value: &mut Value) -> bool {
    let Some(fields) = value.as_object_mut() else { return false; };
    let before = fields.len();
    fields.retain(|key, _| !matches!(key.as_str(),
        "workspaceTarget" | "workspace" | "workspaceId" | "workspaceName" | "originalWorkspaceId" | "originalWorkspaceName" |
        "space" | "spaceId" | "spaceName" | "originalSpaceId" | "originalSpaceName" |
        "tab" | "tabId" | "originalTabId" | "pane" | "paneId" | "originalPaneId"));
    fields.len() != before
}

// Value silently takes the last occurrence. Check the original bytes before
// publishing a changed document, so a duplicate can never become executable.
pub(crate) fn check_keys(raw: &RawValue) -> serde_json::Result<()> {
    match raw.get().as_bytes()[0] {
        b'{' => serde_json::Deserializer::from_str(raw.get()).deserialize_map(UniqueKeys),
        b'[' => {
            for member in serde_json::from_str::<Vec<&RawValue>>(raw.get())? { check_keys(member)?; }
            Ok(())
        }
        _ => Ok(()),
    }
}

struct UniqueKeys;
impl<'de> Visitor<'de> for UniqueKeys {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("unique object fields") }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut keys = HashSet::new();
        while let Some((key, value)) = map.next_entry::<String, &'de RawValue>()? {
            if !keys.insert(key) { return Err(M::Error::custom("duplicate JSON field")); }
            check_keys(value).map_err(M::Error::custom)?;
        }
        Ok(())
    }
}
