//! A client for the Minecraft Server Management Protocol: JSON-RPC 2.0 over a WebSocket on
//! loopback, with a secret the agent creates at every start. Minecraft has had it since 1.21.9,
//! so Paper, Folia and Fabric have it, and Pumpkin has it too. It offers a fixed set of actions
//! and no free console command.
//!
//! The agent connects for each call and closes again: on loopback that is cheap, and it keeps
//! the agent free of connections to keep alive.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, client};

/// A secret of 40 letters and digits, as the protocol requires.
pub fn new_secret() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 40];
    getrandom::fill(&mut bytes).expect("the system's random source");
    bytes.iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect()
}

/// One call. `params` is the JSON-RPC params value: an array of the method's arguments.
pub fn call(port: u16, secret: &str, method: &str, params: Value, timeout: Duration) -> Result<Value> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&addr, timeout).context("the management interface does not answer")?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut request = format!("ws://127.0.0.1:{port}/").into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {secret}").parse()?);
    let (mut ws, _) =
        client(request, stream).map_err(|e| anyhow!("the management interface refused the connection: {e}"))?;
    let params = if params.is_null() { json!([]) } else { params };
    let msg = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    ws.send(Message::Text(msg.to_string().into()))?;
    loop {
        match ws.read()? {
            Message::Text(text) => {
                let v: Value = serde_json::from_str(&text)?;
                if v.get("id") != Some(&json!(1)) {
                    continue; // a notification
                }
                let _ = ws.close(None);
                if let Some(err) = v.get("error") {
                    bail!(
                        "{method}: {}",
                        err.get("message").and_then(Value::as_str).unwrap_or("refused")
                    );
                }
                return Ok(v.get("result").cloned().unwrap_or(Value::Null));
            }
            Message::Close(_) => bail!("the management interface closed the connection"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_are_forty_letters_and_digits() {
        let s = super::new_secret();
        assert_eq!(s.len(), 40);
        assert!(s.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(s, super::new_secret());
    }
}
