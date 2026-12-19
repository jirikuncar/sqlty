use std::fmt;
use std::io::{self, BufRead, Write};

use crossbeam_channel::Receiver;
use lsp_server::{ErrorCode, Notification, Request, RequestId, ResponseError};
use lsp_types::notification::{DidChangeTextDocument, DidOpenTextDocument, Notification as _};
use lsp_types::{DidChangeTextDocumentParams, DidOpenTextDocumentParams};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Serialize;
use serde_json::Value;

pub(crate) enum Incoming {
    Request(Request),
    Notification(Notification),
    Opened(DidOpenTextDocumentParams),
    Changed(DidChangeTextDocumentParams),
    Response,
}

enum Params {
    Value(Value),
    Opened(DidOpenTextDocumentParams),
    Changed(DidChangeTextDocumentParams),
}

struct Envelope {
    id: Option<RequestId>,
    method: Option<String>,
    params: Params,
}

impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(EnvelopeVisitor)
    }
}

#[derive(serde::Deserialize)]
struct Loose {
    id: Option<RequestId>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

impl From<Loose> for Incoming {
    fn from(loose: Loose) -> Self {
        Envelope {
            id: loose.id,
            method: loose.method,
            params: Params::Value(loose.params),
        }
        .into()
    }
}

struct EnvelopeVisitor;

impl<'de> Visitor<'de> for EnvelopeVisitor {
    type Value = Envelope;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON-RPC message")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Envelope, A::Error> {
        let mut envelope = Envelope {
            id: None,
            method: None,
            params: Params::Value(Value::Null),
        };
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "id" => envelope.id = Some(map.next_value()?),
                "method" => envelope.method = Some(map.next_value()?),
                "params" => {
                    envelope.params = match envelope.method.as_deref() {
                        Some(DidOpenTextDocument::METHOD) => Params::Opened(map.next_value()?),
                        Some(DidChangeTextDocument::METHOD) => Params::Changed(map.next_value()?),
                        _ => Params::Value(map.next_value()?),
                    }
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(envelope)
    }
}

impl From<Envelope> for Incoming {
    fn from(envelope: Envelope) -> Self {
        let Some(method) = envelope.method else {
            return Incoming::Response;
        };
        match (envelope.id, envelope.params) {
            (_, Params::Opened(params)) => Incoming::Opened(params),
            (_, Params::Changed(params)) => Incoming::Changed(params),
            (Some(id), Params::Value(params)) => Incoming::Request(Request { id, method, params }),
            (None, Params::Value(params)) => {
                Incoming::Notification(Notification { method, params })
            }
        }
    }
}

pub(crate) fn read(input: &mut impl BufRead) -> io::Result<Option<Incoming>> {
    let Some(body) = frame(input)? else {
        return Ok(None);
    };
    let incoming = match jiter::serde::from_slice::<Envelope>(&body) {
        Ok(envelope) => envelope.into(),
        Err(_) => serde_json::from_slice::<Loose>(&body)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
            .into(),
    };
    Ok(Some(incoming))
}

fn frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let invalid = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    let mut length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let header = line
            .strip_suffix("\r\n")
            .ok_or_else(|| invalid(format!("malformed header: {line:?}")))?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header
            .split_once(": ")
            .ok_or_else(|| invalid(format!("malformed header: {header:?}")))?;
        if name.eq_ignore_ascii_case("Content-Length") {
            length = Some(
                value
                    .parse::<usize>()
                    .map_err(|error| invalid(error.to_string()))?,
            );
        }
    }
    let length = length.ok_or_else(|| invalid("no Content-Length".to_string()))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

const JSONRPC: &str = "2.0";

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Outgoing<P, R> {
    Response {
        jsonrpc: &'static str,
        id: RequestId,
        result: R,
    },
    Error {
        jsonrpc: &'static str,
        id: RequestId,
        error: ResponseError,
    },
    Request {
        jsonrpc: &'static str,
        id: RequestId,
        method: &'static str,
    },
    Notification {
        jsonrpc: &'static str,
        method: &'static str,
        params: P,
    },
}

impl<R> Outgoing<(), R> {
    pub(crate) fn response(id: RequestId, result: R) -> Self {
        Outgoing::Response {
            jsonrpc: JSONRPC,
            id,
            result,
        }
    }
}

impl Outgoing<(), ()> {
    pub(crate) fn error(id: RequestId, code: ErrorCode, message: String) -> Self {
        let error = ResponseError {
            code: code as i32,
            message,
            data: None,
        };
        Outgoing::Error {
            jsonrpc: JSONRPC,
            id,
            error,
        }
    }

    pub(crate) fn request(id: RequestId, method: &'static str) -> Self {
        Outgoing::Request {
            jsonrpc: JSONRPC,
            id,
            method,
        }
    }
}

impl<P> Outgoing<P, ()> {
    pub(crate) fn notification(method: &'static str, params: P) -> Self {
        Outgoing::Notification {
            jsonrpc: JSONRPC,
            method,
            params,
        }
    }
}

pub(crate) fn write(mut output: impl Write, bodies: &Receiver<Vec<u8>>) -> io::Result<()> {
    bodies.iter().try_for_each(|body| {
        write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
        output.write_all(&body)?;
        output.flush()
    })
}
