//! The controlled launch's direct receiver, independent of the terminal CLI.
use super::{TestServer, read_json_lines};
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, AeadCore, OsRng, Payload},
};
use axum::{Router, body::Bytes, extract::State, routing::post};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn start(root: &Path) -> TestServer {
    let app = Router::new().route("/input", post(receive)).with_state(root.to_owned());
    let server = TestServer::bind_app_on(([127, 0, 0, 1], 0).into(), app, None);
    fs::write(root.join("input_port.txt"), server.addr().port().to_string()).unwrap();
    server
}

fn append(path: PathBuf, value: Value) {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(format!("{value}\n").as_bytes())
        .unwrap();
}

async fn receive(State(root): State<PathBuf>, body: Bytes) -> Vec<u8> {
    let (nonce, ciphertext) = body.split_at(12);
    let (cipher, request, target) = read_json_lines(&root.join("agent-registrations.jsonl"))
        .iter()
        .rev()
        .find_map(|row| {
            let cipher = Aes256Gcm::new(&Sha256::digest(row["token"].as_str()?.as_bytes()));
            let plain = cipher.decrypt(nonce.into(), Payload { msg: ciphertext, aad: b"connect-argo/input/v1" }).ok()?;
            let message: Value = serde_json::from_slice(&plain).unwrap();
            assert_eq!(message["agentId"], row["agentId"]);
            assert_eq!(message["sessionId"], row["sessionId"]);
            Some((cipher, message, row["target"].clone()))
        })
        .expect("input must authenticate to the current registration");
    let input = &request["input"];
    let text = input.as_str().or_else(|| input["instructions"].as_str()).unwrap();
    let mut call = request.clone();
    call["kind"] = json!("connect_input");
    call["target"] = target.clone();
    append(root.join("calls.jsonl"), call);
    let settings: Value = serde_json::from_slice(&fs::read(root.join("behavior.json")).unwrap()).unwrap();
    if let Some(ms) = settings["prompt_delay_ms"].as_u64() {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
    let gate = &settings["prompt_gate"];
    if let Some(file) = gate["wait_for_file"].as_str()
        && text.contains(gate["match"].as_str().unwrap_or(""))
    {
        let limit = Duration::from_millis(gate["timeout_ms"].as_u64().unwrap_or(30_000));
        assert!(super::wait_until(limit, || root.join(file).exists()).await, "input gate expired");
    }
    let result = if settings["fail_prompt"] == true {
        json!({"status":"rejected", "reason":"controlled refusal"})
    } else {
        if settings["consume_named_files"] == true {
            let mut files = serde_json::Map::new();
            let section =
                text.split_once("[Named file inputs]\n").unwrap().1.split_once("[/Named file inputs]").unwrap().0;
            for line in section.lines() {
                let (id, path) = line.split_once(": ").unwrap();
                files.insert(id.into(), Value::String(fs::read_to_string(path).unwrap()));
            }
            append(root.join("consumed.jsonl"), json!({"target":target,"files":files}));
        }
        append(root.join("submitted.jsonl"), json!({"target":target,"text":input}));
        if let Some(ms) = settings["prompt_response_delay_ms"].as_u64() {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        if settings["prompt_fault"] == "disconnect" {
            return Vec::new();
        }
        json!({"status":"submitted"})
    };
    let iv = Aes256Gcm::generate_nonce(&mut OsRng);
    let aad = [b"connect-argo/result/v1".as_slice(), nonce].concat();
    let reply = cipher.encrypt(&iv, Payload { msg: result.to_string().as_bytes(), aad: &aad }).unwrap();
    [iv.as_slice(), &reply].concat()
}
