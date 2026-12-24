//! Controlled connect-argo peer. Capture *all* requests, including probes or
//! redirects, and authenticate independently of the production sender.
use crate::common::{AgentCredentials, TestServer};
use aes_gcm::{Aes256Gcm, KeyInit, aead::{Aead, AeadCore, OsRng, Payload}};
use axum::{Router, body::Bytes, http::{HeaderMap, Method, Uri}};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

pub struct Receiver {
    server: TestServer,
    requests: mpsc::UnboundedReceiver<Request>,
}

pub struct Request {
    pub headers: HeaderMap,
    pub body: Bytes,
    reply: oneshot::Sender<Vec<u8>>,
}

impl Receiver {
    pub async fn start() -> Self {
        let (tx, requests) = mpsc::unbounded_channel();
        let app = Router::new().fallback(move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let tx = tx.clone();
            async move {
                let (reply, wait) = oneshot::channel();
                tx.send(Request { headers, body, reply }).unwrap();
                assert_eq!(method, Method::POST);
                assert_eq!(uri, "/input");
                wait.await.unwrap_or_default()
            }
        });
        Self { server: TestServer::start_app(app).await, requests }
    }

    pub fn port(&self) -> u16 { self.server.addr().port() }

    pub async fn next(&mut self) -> Request {
        tokio::time::timeout(std::time::Duration::from_secs(3), self.requests.recv()).await
            .expect("expected a direct request to the selected registration").unwrap()
    }

    pub fn assert_empty(&self) { assert!(self.requests.is_empty(), "unexpected additional input or probe"); }
}

impl Request {
    pub fn accept(self, agent: &AgentCredentials) -> Value {
        self.respond(agent, br#"{"status":"submitted"}"#)
    }

    pub fn respond(self, agent: &AgentCredentials, result: &[u8]) -> Value {
        assert_eq!(self.headers["content-type"], "application/octet-stream");
        assert!(!self.headers.contains_key("authorization"));
        let cipher = Aes256Gcm::new(&Sha256::digest(agent.token.as_bytes()));
        let (nonce, ciphertext) = self.body.split_at(12);
        let plain = cipher.decrypt(nonce.into(), Payload { msg: ciphertext, aad: b"connect-argo/input/v1" })
            .expect("wrong registration or authentication");
        let response_nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let aad = [b"connect-argo/result/v1".as_slice(), nonce].concat();
        let result = cipher.encrypt(&response_nonce, Payload { msg: result, aad: &aad }).unwrap();
        self.reply.send([response_nonce.as_slice(), &result].concat()).unwrap();
        serde_json::from_slice(&plain).unwrap()
    }
}
