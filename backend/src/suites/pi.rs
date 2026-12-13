//! The fixed pi-suite factory owns codemode only when a Suite is selected.
use serde::Serialize;
use serde_json::Value;
use super::Codemode;

pub(super) fn add_builtins(args: &mut Vec<String>) {
    // --no-extensions disables builtins too. Keep MCP and tool search in both modes.
    args.extend(["--extension", "builtin:mcp", "--extension", "builtin:tool-search"].map(str::to_owned));
}

pub(super) fn default_args() -> Vec<String> {
    let mut args = Vec::with_capacity(6);
    add_builtins(&mut args);
    args.extend(["--extension".into(), "builtin:codemode".into()]);
    args
}

pub(super) fn config(codemode: &Codemode, mcp: Option<&Value>) -> serde_json::Result<String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Config<'a> {
        version: u8,
        codemode: &'a Codemode,
        mcp_servers: &'a Value,
    }
    let empty = Value::Object(Default::default());
    let mcp_servers = mcp.map_or(&empty, |document| &document["mcpServers"]);
    serde_json::to_string(&Config { version: 1, codemode, mcp_servers })
}
