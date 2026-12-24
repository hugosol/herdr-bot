use super::*;
use serde_json::json;

fn parse(source: &str) -> WorkflowMap {
    parse_map(source).unwrap_or_else(|error| panic!("{}", error.message))
}

fn invalid(source: &str) {
    let Err(error) = parse_map(source) else { panic!("accepted invalid definition: {source}") };
    assert_eq!(error.code, "map-structure-invalid", "{source}");
    assert!(error.message.contains("line ") && error.message.contains("column "), "{}", error.message);
}

#[test]
fn duplicate_keys_are_not_overwritten_even_when_escaped_or_nested() {
    for fields in [
        r#""variables":[],"variables":[],"nodes":{}"#,
        r#""variables":[],"nodes":{},"outputs":{"a":"x","\u0061":"y"}"#,
        r#""variables":[{"id":"x","default":{"text":"first","text":"last"}}],"nodes":{}"#,
        r#""variables":[],"inputs":{"x":{"variable":"v","mode":"text","required":true,"required":false}},"nodes":{}"#,
    ] {
        invalid(&format!(r#"{{"title":"M","description":"",{fields}}}"#));
    }
    let node = r#"{"title":"N","bot_id":"b","dock":"d","input_message":"","blocked_by":[]}"#;
    invalid(&format!(r#"{{"title":"M","description":"","variables":[],"nodes":{{"n":{node},"n":{node}}}}}"#));
    let draft = r#"{"title":"N","bot_id":"b","dock":"d","input_message":"","blocked_by":[],"inputs":{"x":"v","x":"w"}}"#;
    assert!(parse_object::<MapNode>(draft).is_err());
}

#[test]
fn definitions_require_named_objects_and_distinguish_omission_from_null() {
    let base = json!({"title":"M", "description":"", "variables":[], "nodes":{}});
    let mut missing = base.clone();
    missing.as_object_mut().unwrap().remove("variables");
    invalid(&missing.to_string());
    for (field, value) in [
        ("group", json!(null)), ("default_dock", json!(null)),
        ("map_input_rule", json!({})), ("map_output_rule", json!({})),
        ("variables", json!([["x", "description"]])),
        ("variables", json!([{"id":"x "}])),
        ("variables", json!([{"id":"x","default":null}])),
        ("variables", json!([{"id":"x","default":{"path":"a","dock_id":null}}])),
        ("variables", json!([{"id":"x","default":{"path":"a","text":""}}])),
        ("inputs", json!(null)), ("outputs", json!([])),
        ("inputs", json!({"in":["x","file",true]})),
        ("inputs", json!({"in":{"variable":"x","mode":"file"}})),
        ("inputs", json!({"in":{"variable":"x","mode":{"file":null},"required":true}})),
        ("inputs", json!({"in":{"variable":"x","mode":"json","required":true}})),
        ("outputs", json!({"":"x"})), ("outputs", json!({"out":" x"})),
    ] {
        let mut source = base.clone();
        source[field] = value;
        invalid(&source.to_string());
    }
    let node = json!({"title":"N","bot_id":"b","input_message":"","dock":"d","blocked_by":[]});
    for (field, value) in [
        ("input", json!("old")), ("input_rule", json!([])), ("output_rule", json!([])),
        ("input_message", json!(null)), ("skill_args", json!(null)), ("manager_task_id", json!(null)),
        ("inputs", json!({" bad":"x"})), ("outputs", json!({"out":null})),
        ("dock", json!({"type":"dynamic","input_id":null})),
    ] {
        let mut source = base.clone();
        source["nodes"]["n"] = node.clone();
        source["nodes"]["n"][field] = value;
        invalid(&source.to_string());
    }
}

#[test]
fn incomplete_maps_preserve_metadata_bindings_and_text_when_edited() {
    let source = json!({
        "title":"M", "description":"说明", "group":"team", "default_dock":"work", "default_manager_task_id":"manager",
        "variables":[{"id":"doc","description":"文件","default":{"path":"../bad","dock_id":"other"}},
                     {"id":"doc","default":{"text":""}}],
        "inputs":{"source":{"variable":"doc","mode":"text","required":true}},
        "outputs":{"result":"doc","Result":"unknown"},
        "nodes":{"edit":{"title":"N","bot_id":"missing","input_message":"  保留原文\n", "blocked_by":["edit","missing"],
                         "dock":{"type":"dynamic","input_id":"future"},"inputs":{"draft":"doc"}}}
    });
    let map = parse(&source.to_string());
    let mut saved = serde_json::to_value(map).unwrap();
    assert_eq!(saved["nodes"]["edit"]["outputs"], json!({}));
    let mut expected = source;
    for field in ["outputs", "auto_approved", "auto_close", "end_node"] {
        saved["nodes"]["edit"].as_object_mut().unwrap().remove(field);
    }
    assert_eq!(saved, expected);
    expected.as_object_mut().unwrap().remove("inputs");
    expected.as_object_mut().unwrap().remove("outputs");
    let map = parse(&expected.to_string());
    assert!(map.inputs.is_empty() && map.outputs.is_empty());
}

#[test]
fn deletion_protects_consumers_but_allows_removing_a_competing_producer() {
    let source = json!({"title":"M", "description":"", "variables":[{"id":"doc"}], "nodes":{
        "produce":{"title":"Producer","bot_id":"b","input_message":"","dock":"d","blocked_by":[],"outputs":{"file":"doc"}},
        "use":{"title":"Consumer","bot_id":"b","input_message":"","dock":"d","blocked_by":["missing"],"inputs":{"local":"doc"}}
    }});
    let mut map = parse(&source.to_string());
    let denied = |map: &WorkflowMap| assert!(matches!(deletable_node(map, "produce"), Err(error) if error.code == "node-referenced"));
    denied(&map);
    map.nodes.get_mut("use").unwrap().0.inputs.clear();
    map.outputs.insert("public".into(), "doc".into());
    denied(&map);
    map.inputs.insert("source".into(), MapInput { variable: "doc".into(), mode: InputMode::File, required: true });
    assert!(deletable_node(&map, "produce").is_ok());
    map.nodes.get_mut("use").unwrap().0.blocked_by.push("produce".into());
    denied(&map);
}
