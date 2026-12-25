//! A client for the Minecraft Server Management Protocol: JSON-RPC 2.0 over a WebSocket on
//! loopback, with a secret the agent creates at every start. Minecraft has had it since 1.21.9,
//! so Paper, Folia and Fabric have it, and Pumpkin has it too. It offers a fixed set of actions
//! and no free console command.
//!
//! For an action the agent connects, calls and closes again: on loopback that is cheap. Only the watch
//! on a world's tick rate, in `ticks.rs`, keeps a connection open.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket, client};

/// A secret of 40 letters and digits, as the protocol requires.
pub fn new_secret() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 40];
    getrandom::fill(&mut bytes).expect("the system's random source");
    bytes.iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect()
}

pub type Connection = WebSocket<TcpStream>;

/// Opens the management interface of the server on this node that listens on `port`. Every read and write
/// on the connection gives up after `timeout`.
pub fn open(port: u16, secret: &str, timeout: Duration) -> Result<Connection> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&addr, timeout).context("the management interface does not answer")?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut request = format!("ws://127.0.0.1:{port}/").into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {secret}").parse()?);
    let (ws, _) =
        client(request, stream).map_err(|e| anyhow!("the management interface refused the connection: {e}"))?;
    Ok(ws)
}

/// Sends one request. `params` is the JSON-RPC params value: an array of the method's arguments.
pub fn ask(ws: &mut Connection, id: u64, method: &str, params: Value) -> Result<()> {
    let params = if params.is_null() { json!([]) } else { params };
    let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    ws.send(Message::Text(msg.to_string().into()))?;
    Ok(())
}

/// Waits for the answer to the request `id`. None means that it has not come within the connection's
/// timeout, and that the wait can go on with another call.
pub fn answer(ws: &mut Connection, id: u64) -> Result<Option<Value>> {
    loop {
        let text = match ws.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => bail!("the management interface closed the connection"),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let v: Value = serde_json::from_str(&text)?;
        if v.get("id") != Some(&json!(id)) {
            continue; // a notification
        }
        if let Some(err) = v.get("error") {
            bail!("{}", err.get("message").and_then(Value::as_str).unwrap_or("refused"));
        }
        return Ok(Some(v.get("result").cloned().unwrap_or(Value::Null)));
    }
}

/// One call on a connection of its own, which is closed again.
pub fn call(port: u16, secret: &str, method: &str, params: Value, timeout: Duration) -> Result<Value> {
    let mut ws = open(port, secret, timeout)?;
    ask(&mut ws, 1, method, params)?;
    let result = answer(&mut ws, 1).with_context(|| method.to_string())?;
    let _ = ws.close(None);
    result.with_context(|| format!("{method}: no answer within {} seconds", timeout.as_secs()))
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
