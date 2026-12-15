//! Direct connect-bot input. The port is routing information, not proof of
//! ownership: only the current registration can read the input or acknowledge it.
use std::{net::{Ipv4Addr, SocketAddrV4}, time::Duration};

use aes_gcm::{Aes256Gcm, AeadInPlace, KeyInit, aead::{Aead, OsRng, Payload, rand_core::RngCore}};
use axum::{body::{Body, to_bytes}, http::{Request, StatusCode}};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;

use super::{AgentStamp, Inner, SessionRow, SessionsState};

const REQUEST_LIMIT: usize = 8 * 1024 * 1024;
const RESPONSE_LIMIT: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
pub enum Recipient<'a> {
    Chat(&'a str),
    /// Business admission only. Callers remain responsible for role authorization.
    Business(&'a str),
    Session { agent_type: &'a str, session_id: &'a str },
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    Unavailable,
    Rejected,
    Unknown,
}

// Cap the serialized body, including JSON escapes, before allocating beyond
// the receiver budget. The nonce is already present; reserve room for the tag.
struct Envelope(Vec<u8>);

impl std::io::Write for Envelope {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > REQUEST_LIMIT - 16 - self.0.len() {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

#[derive(Clone, Copy)]
enum Destination<'a> {
    Current(Recipient<'a>),
    Launch(AgentStamp),
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Input<'a> {
    Text(&'a str),
    Skill { name: &'a str, args: &'a str, instructions: &'a str },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Message<'a> {
    chat_id: &'a str,
    agent_type: &'a str,
    session_id: &'a str,
    input: Input<'a>,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub(crate) enum Receipt {
    Submitted,
    Rejected { reason: String },
    Unknown,
}

impl SessionsState {
    fn recipient<'a>(&self, inner: &'a Inner, destination: Destination<'_>) -> Option<&'a SessionRow> {
        // Select before checking availability: a retained business admission
        // or an ambiguous group must never fall through to another session.
        let row = match destination {
            Destination::Launch(stamp) => inner.rows.get(&stamp.generation).filter(|row| row.stamp == stamp),
            Destination::Current(recipient) => match recipient {
                Recipient::Chat(id) => inner.target_row(id),
                Recipient::Business(id) => inner.business_row(id),
                Recipient::Session { agent_type, session_id } => inner.rows.values().find(|row| row.is_native(agent_type, session_id)),
            },
        }?;
        self.policy.is_online(row.last_seen, self.now()).then_some(row)
    }

    /// Success means that the receiver invoked native input, not that a model
    /// answered. Unknown outcomes must not be replayed.
    pub async fn send_input(&self, recipient: Recipient<'_>, text: &str) -> Result<(), InputError> {
        self.send_input_if(recipient, text, || true).await
    }

    /// Commit role authorization only after connecting and rechecking the exact registration.
    pub(crate) async fn send_input_if(&self, recipient: Recipient<'_>, text: &str, authorize: impl FnOnce() -> bool) -> Result<(), InputError> {
        match self.send(Destination::Current(recipient), Input::Text(text), authorize).await? {
            Receipt::Submitted => Ok(()),
            Receipt::Rejected { .. } => Err(InputError::Rejected),
            Receipt::Unknown => Err(InputError::Unknown),
        }
    }

    pub(crate) async fn send_current(&self, recipient: Recipient<'_>, input: Input<'_>) -> Result<Receipt, InputError> {
        self.send(Destination::Current(recipient), input, || true).await
    }

    pub(crate) async fn send_initial(&self, stamp: AgentStamp, input: Input<'_>) -> Result<Receipt, InputError> {
        self.send(Destination::Launch(stamp), input, || true).await
    }

    async fn send(&self, destination: Destination<'_>, input: Input<'_>, authorize: impl FnOnce() -> bool) -> Result<Receipt, InputError> {
        tokio::time::timeout(TIMEOUT, self.deliver(destination, input, authorize)).await.unwrap_or(Err(InputError::Unknown))
    }

    async fn deliver(&self, destination: Destination<'_>, input: Input<'_>, authorize: impl FnOnce() -> bool) -> Result<Receipt, InputError> {
        use InputError::*;
        let (address, stamp, key, chat_id, agent_type, session_id) = {
            let inner = self.inner.lock().await;
            let row = self.recipient(&inner, destination).ok_or(Unavailable)?;
            let port = row.input_port.ok_or(Unavailable)?;
            (SocketAddrV4::new(Ipv4Addr::LOCALHOST, port.get()), row.stamp, Sha256::digest(&row.token),
                row.chat_id.clone(), row.agent_type.clone(), row.session_id.clone())
        };
        let cipher = Aes256Gcm::new(&key);
        let mut nonce = [0; 12];
        OsRng.try_fill_bytes(&mut nonce).map_err(|_| Rejected)?;
        let mut envelope = Envelope(nonce.to_vec());
        serde_json::to_writer(&mut envelope, &Message { chat_id: &chat_id, agent_type: &agent_type, session_id: &session_id, input })
            .map_err(|_| Rejected)?;
        let Envelope(mut body) = envelope;
        let tag = cipher.encrypt_in_place_detached((&nonce).into(), b"connect-bot/input/v1", &mut body[12..])
            .map_err(|_| Rejected)?;
        body.extend_from_slice(&tag);
        let request = Request::post("/input").header("host", address.to_string())
            .header("content-type", "application/octet-stream").header("connection", "close")
            .body(Body::from(body)).map_err(|_| Rejected)?;

        // No pool, proxy, DNS lookup, redirects or retries. Drive this one
        // connection in the caller's future so timeout also closes the socket.
        let socket = TcpStream::connect(address).await.map_err(|_| Unavailable)?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(socket)).await.map_err(|_| Unavailable)?;
        let pending = {
            let inner = self.inner.lock().await;
            if self.recipient(&inner, destination).is_none_or(|row| row.stamp != stamp) || !authorize() {
                return Err(Unavailable);
            }
            sender.send_request(request)
        };
        let receive = async {
            let response = pending.await.map_err(|_| Unknown)?;
            if response.status() != StatusCode::OK { return Err(Unknown); }
            to_bytes(Body::new(response.into_body()), RESPONSE_LIMIT).await.map_err(|_| Unknown)
        };
        tokio::pin!(receive);
        let bytes = tokio::select! {
            result = &mut receive => result,
            _ = connection => receive.await,
        }?;
        let (iv, ciphertext) = bytes.split_at_checked(12).ok_or(Unknown)?;
        let aad = [b"connect-bot/result/v1".as_slice(), &nonce].concat();
        let plain = cipher.decrypt(iv.into(), Payload { msg: ciphertext, aad: &aad }).map_err(|_| Unknown)?;
        let mut receipt = serde_json::from_slice(&plain).map_err(|_| Unknown)?;
        if let Receipt::Rejected { reason } = &mut receipt {
            let inner = self.inner.lock().await;
            let row = inner.rows.get(&stamp.generation);
            if reason.trim().is_empty() || row.is_none_or(|row| reason.contains(&row.token)) {
                *reason = "接收端拒绝调用原生输入接口".into();
            }
        }
        Ok(receipt)
    }
}
