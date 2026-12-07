//! One request to the agent through wasi:http. Starting it returns at once, while Pumpkin's runtime carries it on
//! its own threads, and `poll` looks at it without ever blocking, so the plugin never waits.

use std::time::Duration;

use wasip2::http::outgoing_handler;
use wasip2::http::types::{
    Fields, FutureIncomingResponse, IncomingBody, Method, OutgoingBody, OutgoingRequest, RequestOptions, Scheme,
};
use wasip2::io::poll::Pollable;
use wasip2::io::streams::{InputStream, StreamError};

/// wasi:http waits 600 s by default for each step, so every request gets its own limits.
const CONNECT: Duration = Duration::from_secs(1);
const BETWEEN_BYTES: Duration = Duration::from_secs(5);

pub(crate) struct Request {
    // Fields drop in this order, and wasi:http traps when a resource goes before a pollable or stream of its own.
    ready: Pollable,
    response: FutureIncomingResponse,
    stream: Option<InputStream>,
    body: Option<IncomingBody>,
    status: u16,
    read: Vec<u8>,
}

impl Request {
    /// Starts a GET, or with `json` a POST of it, to `path` at `authority`, with the instance's token. The answer
    /// must begin within `first_byte`.
    pub(crate) fn start(
        authority: &str,
        path: &str,
        token: &str,
        json: Option<&[u8]>,
        first_byte: Duration,
    ) -> Result<Request, String> {
        let headers = Fields::new();
        let header = |name: &str, value: &[u8]| headers.append(name, value).map_err(|e| format!("{e:?}"));
        header("authorization", format!("Bearer {token}").as_bytes())?;
        if let Some(json) = json {
            header("content-type", b"application/json")?;
            header("content-length", json.len().to_string().as_bytes())?;
        }
        let request = OutgoingRequest::new(headers);
        let invalid = |what: &str| format!("invalid {what}");
        request.set_method(if json.is_some() { &Method::Post } else { &Method::Get }).map_err(|()| invalid("method"))?;
        request.set_scheme(Some(&Scheme::Http)).map_err(|()| invalid("scheme"))?;
        request.set_authority(Some(authority)).map_err(|()| invalid("address"))?;
        request.set_path_with_query(Some(path)).map_err(|()| invalid("path"))?;
        let options = RequestOptions::new();
        let nanos = |d: Duration| Some(d.as_nanos() as u64);
        options.set_connect_timeout(nanos(CONNECT)).map_err(|()| invalid("timeout"))?;
        options.set_first_byte_timeout(nanos(first_byte)).map_err(|()| invalid("timeout"))?;
        options.set_between_bytes_timeout(nanos(BETWEEN_BYTES)).map_err(|()| invalid("timeout"))?;
        let body = match json {
            Some(json) => {
                let body = request.body().map_err(|()| invalid("body"))?;
                write(&body, json)?;
                Some(body)
            }
            None => None,
        };
        let response = outgoing_handler::handle(request, Some(options)).map_err(|e| format!("{e:?}"))?;
        if let Some(body) = body {
            OutgoingBody::finish(body, None).map_err(|e| format!("{e:?}"))?;
        }
        Ok(Request { ready: response.subscribe(), response, stream: None, body: None, status: 0, read: Vec::new() })
    }

    /// The answer's status and body once it is complete, the error if the request failed, or None while it runs.
    pub(crate) fn poll(&mut self) -> Option<Result<(u16, Vec<u8>), String>> {
        if self.stream.is_none() {
            if !self.ready.ready() {
                return None;
            }
            let response = match self.response.get()? {
                Ok(Ok(response)) => response,
                Ok(Err(code)) => return Some(Err(format!("{code:?}"))),
                Err(()) => return Some(Err("the answer was taken twice".into())),
            };
            self.status = response.status();
            let Ok(body) = response.consume() else { return Some(Err("the answer has no body".into())) };
            let Ok(stream) = body.stream() else { return Some(Err("the answer's body has no stream".into())) };
            self.stream = Some(stream);
            self.body = Some(body);
        }
        let stream = self.stream.as_ref()?;
        loop {
            match stream.read(64 << 10) {
                Ok(bytes) if bytes.is_empty() => return None, // more comes later
                Ok(bytes) => self.read.extend_from_slice(&bytes),
                Err(StreamError::Closed) => return Some(Ok((self.status, std::mem::take(&mut self.read)))),
                Err(StreamError::LastOperationFailed(error)) => return Some(Err(error.to_debug_string())),
            }
        }
    }
}

/// Writes the whole body at once: a status is small, and wasi:http takes up to a MiB in one write.
fn write(body: &OutgoingBody, data: &[u8]) -> Result<(), String> {
    let stream = body.write().map_err(|()| "the request's body has no stream".to_string())?;
    let room = stream.check_write().map_err(|e| format!("{e:?}"))?;
    if room < data.len() as u64 {
        return Err(format!("the request's body takes {room} bytes, not {}", data.len()));
    }
    stream.write(data).map_err(|e| format!("{e:?}"))?;
    stream.flush().map_err(|e| format!("{e:?}"))
}
