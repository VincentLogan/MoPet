use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

use serde::Deserialize;

use crate::{
    adapters::AdapterEvent,
    config::AGENTS,
    state::{now_ms, Task},
};

const DEFAULT_PORT: u16 = 47821;
const MAX_BODY: usize = 16 * 1024;
const MAX_HEADERS: usize = 8 * 1024;

pub fn start(mut receive: impl FnMut(AdapterEvent) + Send + 'static) -> io::Result<SocketAddr> {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, DEFAULT_PORT)) {
        Ok(listener) => listener,
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        }
        Err(error) => return Err(error),
    };
    let address = listener.local_addr()?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let time = Some(Duration::from_millis(700));
            if stream
                .set_read_timeout(time)
                .and_then(|_| stream.set_write_timeout(time))
                .is_ok()
            {
                let result = handle(&mut stream, address, &mut receive);
                let (status, body) = result.unwrap_or_else(|status| (status, "{\"ok\":false}"));
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        }
    });
    Ok(address)
}

fn handle(
    stream: &mut TcpStream,
    address: SocketAddr,
    receive: &mut impl FnMut(AdapterEvent),
) -> Result<(&'static str, &'static str), &'static str> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let (offset, body_len) = loop {
        let n = stream.read(&mut chunk).map_err(|_| "400 Bad Request")?;
        if n == 0 {
            return Err("400 Bad Request");
        }
        buffer.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        let status = request.parse(&buffer).map_err(|_| "400 Bad Request")?;
        let offset = match status {
            httparse::Status::Complete(offset) if offset <= MAX_HEADERS => offset,
            httparse::Status::Partial if buffer.len() < MAX_HEADERS => continue,
            _ => return Err("431 Request Header Fields Too Large"),
        };
        let mut length = None;
        let mut json = false;
        for header in request.headers {
            if header.name.eq_ignore_ascii_case("host")
                && header.value != address.to_string().as_bytes()
                && header.value != format!("localhost:{}", address.port()).as_bytes()
            {
                return Err("403 Forbidden");
            }
            if header.name.eq_ignore_ascii_case("origin") {
                return Err("403 Forbidden");
            }
            if header.name.eq_ignore_ascii_case("transfer-encoding") {
                return Err("400 Bad Request");
            }
            if header.name.eq_ignore_ascii_case("content-length") {
                if length.is_some() {
                    return Err("400 Bad Request");
                }
                length = Some(
                    std::str::from_utf8(header.value)
                        .ok()
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .ok_or("400 Bad Request")?,
                );
            }
            if header.name.eq_ignore_ascii_case("content-type") {
                json = header
                    .value
                    .split(|&byte| byte == b';')
                    .next()
                    .is_some_and(|value| value.eq_ignore_ascii_case(b"application/json"));
            }
        }
        match (request.method, request.path) {
            (Some("GET"), Some("/health")) => {
                return Ok((
                    "200 OK",
                    concat!(
                        "{\"ok\":true,\"version\":\"",
                        env!("CARGO_PKG_VERSION"),
                        "\"}"
                    ),
                ))
            }
            (Some("POST"), Some("/event")) if json => (),
            (Some("POST"), Some("/event")) => return Err("415 Unsupported Media Type"),
            _ => return Err("404 Not Found"),
        }
        let length = length.ok_or("411 Length Required")?;
        if length > MAX_BODY {
            return Err("413 Content Too Large");
        }
        break (offset, length);
    };
    let mut body = buffer[offset..].to_vec();
    body.truncate(body_len);
    let start = body.len();
    body.resize(body_len, 0);
    stream
        .read_exact(&mut body[start..])
        .map_err(|_| "400 Bad Request")?;
    receive(parse_event(&body, now_ms())?);
    Ok(("202 Accepted", "{\"ok\":true}"))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Upsert {
        task: Box<Task>,
    },
    Remove {
        #[serde(rename = "taskId")]
        task_id: String,
    },
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
}

fn parse_event(body: &[u8], now: u64) -> Result<AdapterEvent, &'static str> {
    let bad = "400 Bad Request";
    match serde_json::from_slice::<Request>(body).map_err(|_| bad)? {
        Request::Upsert { mut task } => {
            if !valid_id(&task.task_id)
                || !AGENTS.contains(&task.agent_id.as_str())
                || !matches!(task.source.as_str(), "desktop" | "cli" | "http")
                || task.started_at == 0
                || task.started_at > task.updated_at
                || task.updated_at > now + 60_000
                || task.duration_sec > 7 * 24 * 3600
                || task.context_pct.is_some_and(|value| value > 100)
                || task.title.trim().is_empty()
                || task.title.len() > 256
                || task.project_name.len() > 256
            {
                return Err(bad);
            }
            if let Some(hint) = task.window_hint.as_mut() {
                if hint.pid == Some(0)
                    || hint.title.as_ref().is_some_and(|title| title.len() > 256)
                    || hint
                        .workspace_path
                        .as_ref()
                        .is_some_and(|path| path.len() > 1024)
                {
                    return Err(bad);
                }
                hint.terminal_mux = None;
            }
            task.task_id = format!("http:{}", task.task_id);
            Ok(AdapterEvent::Upsert(task))
        }
        Request::Remove { task_id } if valid_id(&task_id) => {
            Ok(AdapterEvent::Remove(format!("http:{task_id}")))
        }
        Request::Remove { .. } => Err(bad),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, skins::SkinLibrary, state::TaskManager};

    #[test]
    fn accepts_valid_updates_and_scopes_removals() {
        let body = br#"{"type":"upsert","task":{"taskId":"codex:abc","agentId":"codex","source":"cli","state":"work","title":"compile","projectName":"MoPet","startedAt":1000,"updatedAt":2000,"durationSec":1}}"#;
        let mut runtime = TaskManager::default();
        let AdapterEvent::Upsert(task) = parse_event(body, 2000).unwrap() else {
            panic!("expected upsert")
        };
        assert!(runtime.apply(*task, &Config::default(), &SkinLibrary::default()));
        assert!(runtime.get("http:codex:abc").is_some());
        let AdapterEvent::Remove(id) =
            parse_event(br#"{"type":"remove","taskId":"codex:abc"}"#, 2000).unwrap()
        else {
            panic!("expected removal")
        };
        assert!(runtime.remove(&id));
        assert!(parse_event(br#"{"type":"remove","taskId":"../abc!"}"#, 2000).is_err());
        assert!(parse_event(b"not json", 2000).is_err());
    }
}
