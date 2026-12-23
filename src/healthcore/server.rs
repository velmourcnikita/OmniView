use crate::healthcore::{
    db::{normalize_target, Db},
    protocol::{
        now, CommandResponse, HealthResponse, HealthStatus, NodeState, NodesResponse,
        OptimizationCommand, TelemetryPayload, TelemetryResponse, ONLINE_WINDOW_SECS,
    },
};
use serde_json::{json, Value};
use std::{
    io::{Cursor, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

pub const DEFAULT_PORT: u16 = 8787;

fn json_response(status: u16, body: &Value) -> Response<Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    Response::from_data(bytes)
        .with_status_code(StatusCode(status))
        .with_header(
            Header::from_bytes(
                &b"Content-Type"[..],
                &b"application/json; charset=utf-8"[..],
            )
            .expect("valid header"),
        )
}

fn error_response(status: u16, message: &str) -> Response<Cursor<Vec<u8>>> {
    json_response(status, &json!({"ok": false, "error": message}))
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            match (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                (Some(hi), Some(lo)) => {
                    out.push((hi << 4) | lo);
                    i += 3;
                }
                _ => {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let query = query?;
    query.split('&').find_map(|part| {
        let (name, value) = part.split_once('=')?;
        if percent_decode(name, true) == key {
            Some(percent_decode(value, true))
        } else {
            None
        }
    })
}

fn read_body(request: &mut Request) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    request
        .as_reader()
        .take(1024 * 1024)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    Ok(body)
}

/// Handles one REST request against the shared SQLite state.
pub fn handle_request(db: &Db, request: &mut Request) -> Response<Cursor<Vec<u8>>> {
    let url = request.url().to_string();
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (url.as_str(), None),
    };
    match (request.method(), path) {
        (Method::Get, "/api/health") => match db.summary() {
            Ok((total, online, average_health)) => json_response(
                200,
                &serde_json::to_value(HealthResponse {
                    ok: true,
                    service: "omniview-healthcore".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                    arch: std::env::consts::ARCH.into(),
                    nodes_total: total,
                    nodes_online: online,
                    average_health,
                    online_window_secs: ONLINE_WINDOW_SECS,
                })
                .unwrap_or_else(|_| json!({"ok": true})),
            ),
            Err(e) => error_response(500, &e),
        },
        (Method::Post, "/api/telemetry") => handle_telemetry(db, request),
        (Method::Get, "/api/nodes") => {
            let room = query_param(query, "room");
            let room = room.as_deref().map(str::trim).filter(|r| !r.is_empty());
            match db.nodes(room) {
                Ok(nodes) => json_response(
                    200,
                    &serde_json::to_value(NodesResponse { ok: true, nodes })
                        .unwrap_or_else(|_| json!({"ok": true})),
                ),
                Err(e) => error_response(500, &e),
            }
        }
        (Method::Post, p) if p.starts_with("/api/nodes/") && p.ends_with("/command") => {
            handle_command(db, request, p, query)
        }
        _ => error_response(404, "not found"),
    }
}

fn handle_telemetry(db: &Db, request: &mut Request) -> Response<Cursor<Vec<u8>>> {
    let body = match read_body(request) {
        Ok(body) => body,
        Err(e) => return error_response(400, &e),
    };
    let payload: TelemetryPayload = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(e) => return error_response(400, &format!("invalid telemetry JSON: {e}")),
    };
    if let Err(e) = payload.validate() {
        return error_response(400, &e);
    }
    let state = NodeState::from_telemetry(&payload, now());
    let previous = match db.node_status(&state.id) {
        Ok(status) => status,
        Err(e) => return error_response(500, &e),
    };
    if let Err(e) = db.upsert_node(&state) {
        return error_response(500, &e);
    }
    match previous {
        None => {
            let _ = db.record_event(&state.id, "node_online", "first telemetry received");
        }
        Some(old) if old != state.status => {
            let _ = db.record_event(
                &state.id,
                "status_change",
                &format!("{} -> {}", old, state.status),
            );
        }
        _ => {}
    }
    match db.take_commands(&state.id, &state.room) {
        Ok(queued) => {
            let commands = queued.into_iter().map(|q| q.command).collect();
            json_response(
                200,
                &serde_json::to_value(TelemetryResponse {
                    ok: true,
                    node: state,
                    commands,
                })
                .unwrap_or_else(|_| json!({"ok": true})),
            )
        }
        Err(e) => error_response(500, &e),
    }
}

fn handle_command(
    db: &Db,
    request: &mut Request,
    path: &str,
    query: Option<&str>,
) -> Response<Cursor<Vec<u8>>> {
    let raw_target = &path["/api/nodes/".len()..path.len() - "/command".len()];
    let mut target = percent_decode(raw_target, false);
    if target == "room" {
        match query_param(query, "room") {
            Some(room) if !room.trim().is_empty() => target = format!("room:{}", room.trim()),
            _ => return error_response(400, "room query parameter is required"),
        }
    }
    if target.trim().is_empty() {
        return error_response(400, "empty command target");
    }
    let body = match read_body(request) {
        Ok(body) => body,
        Err(e) => return error_response(400, &e),
    };
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(e) => return error_response(400, &format!("invalid command JSON: {e}")),
    };
    let command_value = value.get("command").unwrap_or(&value);
    let command = match OptimizationCommand::from_json(command_value) {
        Ok(command) => command,
        Err(e) => return error_response(400, &e),
    };
    let target = normalize_target(&target);
    match db.enqueue_command(&target, &command) {
        Ok(queued) => {
            let _ = db.record_event(&target, "command", &command_name(&command));
            json_response(
                200,
                &serde_json::to_value(CommandResponse {
                    ok: true,
                    target,
                    queued,
                })
                .unwrap_or_else(|_| json!({"ok": true})),
            )
        }
        Err(e) if e.starts_with("unknown node:") => error_response(404, &e),
        Err(e) => error_response(500, &e),
    }
}

fn command_name(command: &OptimizationCommand) -> &'static str {
    match command {
        OptimizationCommand::CleanTemp => "CleanTemp",
        OptimizationCommand::OptimizeMemory => "OptimizeMemory",
        OptimizationCommand::SetQualityProfile { .. } => "SetQualityProfile",
    }
}

pub fn bind(host: &str, port: u16) -> Result<Server, String> {
    Server::http((host, port)).map_err(|e| e.to_string())
}

pub fn serve_bound(server: &Server, db: Arc<Db>) {
    for mut request in server.incoming_requests() {
        let response = handle_request(&db, &mut request);
        let _ = request.respond(response);
    }
}

/// Single-threaded HTTP loop: enough for a school LAN with minimal footprint.
pub fn serve(db: Arc<Db>, port: u16) -> Result<(), String> {
    let server = bind("0.0.0.0", port)?;
    serve_bound(&server, db);
    Ok(())
}

fn http_call(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, Value), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let payload = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&response);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP response")?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or("missing HTTP status")?;
    let json: Value = serde_json::from_str(body).map_err(|e| format!("{e}: {body}"))?;
    Ok((status, json))
}

/// Boots a temporary server + SQLite file, exercises the API over real HTTP,
/// verifies the health score and persistence, then cleans up.
pub fn self_test() -> Result<Value, String> {
    let stamp = now();
    let path = std::env::temp_dir().join(format!(
        "omniview-healthcore-selftest-{}-{stamp}.db",
        std::process::id()
    ));
    let db = Arc::new(Db::open(&path)?);
    let server = Arc::new(bind("127.0.0.1", 0)?);
    let port = server
        .server_addr()
        .to_ip()
        .ok_or("failed to resolve test port")?
        .port();
    let server_thread = {
        let server = Arc::clone(&server);
        let db = Arc::clone(&db);
        std::thread::spawn(move || serve_bound(&server, db))
    };
    let result = (|| -> Result<Value, String> {
        let (status, health) = http_call(port, "GET", "/api/health", None)?;
        if status != 200 || health["ok"] != true || health["nodes_total"] != 0 {
            return Err(format!(
                "unexpected /api/health response: {status} {health}"
            ));
        }
        let (status, queued) = http_call(
            port,
            "POST",
            "/api/nodes/room:101/command",
            Some(&json!({"command": "CleanTemp"}).to_string()),
        )?;
        if status != 200 || queued["ok"] != true {
            return Err(format!("unexpected command response: {status} {queued}"));
        }
        let payload = json!({
            "node_id": "healthcore-selftest",
            "hostname": "SELFTEST-PC",
            "room": "101",
            "arch": std::env::consts::ARCH,
            "os_version": "Windows",
            "cpu_usage": 20.0,
            "ram_total_mb": 8192,
            "ram_used_mb": 4096,
            "disk_free_gb": 100.0
        });
        let expected_score = crate::healthcore::protocol::health_score(20.0, 8192, 4096, 100.0);
        let (status, ack) = http_call(port, "POST", "/api/telemetry", Some(&payload.to_string()))?;
        if status != 200 || ack["ok"] != true {
            return Err(format!("unexpected telemetry response: {status} {ack}"));
        }
        if ack["node"]["health_score"] != expected_score
            || ack["node"]["status"] != HealthStatus::Ok.as_str()
        {
            return Err(format!("health score mismatch: {ack}"));
        }
        if ack["commands"].as_array().map_or(true, |c| c.is_empty()) {
            return Err(format!("queued room command was not delivered: {ack}"));
        }
        let (status, nodes) = http_call(port, "GET", "/api/nodes?room=101", None)?;
        if status != 200 || nodes["nodes"].as_array().map_or(true, |n| n.len() != 1) {
            return Err(format!("unexpected /api/nodes response: {status} {nodes}"));
        }
        let (status, summary) = http_call(port, "GET", "/api/health", None)?;
        if status != 200
            || summary["nodes_total"] != 1
            || summary["nodes_online"] != 1
            || summary["average_health"] != expected_score
        {
            return Err(format!("unexpected summary: {status} {summary}"));
        }
        let reopened = Db::open(&path)?;
        let stored = reopened.nodes(Some("101"))?;
        if stored.len() != 1
            || stored[0].id != "healthcore-selftest"
            || stored[0].health_score != expected_score
            || stored[0].status != HealthStatus::Ok
        {
            return Err(format!("SQLite persistence check failed: {stored:?}"));
        }
        let local = crate::healthcore::metrics::local_snapshot("healthcore-local", "")?;
        Ok(json!({
            "ok": true,
            "service": "omniview-healthcore",
            "port": port,
            "health_score": expected_score,
            "status": "ok",
            "commands_delivered": ack["commands"].as_array().unwrap().len(),
            "db_persisted": true,
            "local_metrics_ok": local.validate().is_ok()
        }))
    })();
    server.unblock();
    let _ = server_thread.join();
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes() {
        let report = self_test().unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["health_score"], 92);
        assert_eq!(report["db_persisted"], true);
    }

    #[test]
    fn percent_decoding_handles_rooms() {
        assert_eq!(
            query_param(Some("room=%D0%9A%D0%B0%D0%B1+101"), "room"),
            Some("Каб 101".into())
        );
        assert_eq!(percent_decode("room%3A101", false), "room:101");
    }
}
