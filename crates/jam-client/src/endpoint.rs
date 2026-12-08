use anyhow::Result;
use jam_core::{Message, Request, call_at, input, remote, socket};
use std::path::PathBuf;

pub fn of(id: &str) -> &str {
    id.split_once('|').map_or("", |(endpoint, _)| endpoint)
}

pub fn path(endpoint: &str) -> Result<PathBuf> {
    if endpoint.is_empty() {
        Ok(socket())
    } else {
        remote::local_socket(endpoint)
    }
}

pub fn call(endpoint: &str, request: Request) -> Result<Message> {
    let socket = path(endpoint)?;
    let request = unscoped(endpoint, request)?;
    let result = match request {
        Request::Key { .. }
        | Request::Send { .. }
        | Request::Paste { .. }
        | Request::Submit { .. }
        | Request::Mouse { .. } => input::send(&socket, request)?,
        _ => call_at(&socket, request)?,
    };
    scoped(endpoint, result)
}

pub fn unscoped(endpoint: &str, request: Request) -> Result<Request> {
    if endpoint.is_empty() {
        return Ok(request);
    }
    let mut value = serde_json::to_value(request)?;
    remote::scope(&mut value, endpoint, false)?;
    Ok(serde_json::from_value(value)?)
}

pub fn scoped(endpoint: &str, reply: Message) -> Result<Message> {
    if endpoint.is_empty() {
        return Ok(reply);
    }
    if let Message::State(state) = &reply {
        remote::previews::retain(endpoint, state);
    }
    let mut value = serde_json::to_value(reply)?;
    remote::scope(&mut value, endpoint, true)?;
    Ok(serde_json::from_value(value)?)
}
