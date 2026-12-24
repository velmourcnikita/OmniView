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
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

pub const DEFAULT_PORT: u16 = 8787;

const HEALTHCORE_HTML: &str = include_str!("../../web/healthcore.html");
const HEALTHCORE_JS: &str = include_str!("../../web/healthcore.js");
const HEALTHCORE_CSS: &str = include_str!("../../web/healthcore.css");
const STYLES_CSS: &str = include_str!("../../web/styles.css");
const FONT_REGULAR: &[u8] = include_bytes!("../../assets/fonts/AppRegular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../assets/fonts/AppBold.ttf");

static SIMULATED: AtomicBool = AtomicBool::new(false);

/// Marks `--simulate-school` telemetry so the dashboard can label demo data.
pub fn set_simulated(enabled: bool) {
    SIMULATED.store(enabled, Ordering::Relaxed);
}

fn with_header(
    response: Response<Cursor<Vec<u8>>>,
    name: &'static [u8],
    value: &'static [u8],
) -> Response<Cursor<Vec<u8>>> {
    response.with_header(Header::from_bytes(name, value).expect("valid header"))
}

fn json_response(status: u16, body: &Value) -> Response<Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    with_header(
        Response::from_data(bytes).with_status_code(StatusCode(status)),
        b"Content-Type",
        b"application/json; charset=utf-8",
    )
}

fn static_response(content_type: &'static [u8], body: &[u8]) -> Response<Cursor<Vec<u8>>> {
    with_header(
        with_header(
            Response::from_data(body.to_vec()),
            b"Content-Type",
            content_type,
        ),
        b"Cache-Control",
        b"no-cache",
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
        // The teacher console reads only this read-only status endpoint via CORS.
        (Method::Get, "/api/health") => match (db.summary(), db.freed_totals()) {
            (Ok((total, online, average_health)), Ok((freed_temp_mb, freed_ram_mb))) => {
                let response = json_response(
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
                        freed_temp_mb,
                        freed_ram_mb,
                        simulated: SIMULATED.load(Ordering::Relaxed),
                    })
                    .unwrap_or_else(|_| json!({"ok": true})),
                );
                with_header(response, b"Access-Control-Allow-Origin", b"*")
            }
            (Err(e), _) | (_, Err(e)) => error_response(500, &e),
        },
        (Method::Get, "/api/events") => match db.events(50) {
            Ok(events) => json_response(200, &json!({"ok": true, "events": events})),
            Err(e) => error_response(500, &e),
        },
        (Method::Post, p) if p.starts_with("/api/rooms/") && p.ends_with("/optimize") => {
            handle_room_optimize(db, p)
        }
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
        (Method::Get, "/") | (Method::Get, "/healthcore") => {
            static_response(b"text/html; charset=utf-8", HEALTHCORE_HTML.as_bytes())
        }
        (Method::Get, "/healthcore.css") => {
            static_response(b"text/css; charset=utf-8", HEALTHCORE_CSS.as_bytes())
        }
        (Method::Get, "/styles.css") => {
            static_response(b"text/css; charset=utf-8", STYLES_CSS.as_bytes())
        }
        (Method::Get, "/healthcore.js") => {
            static_response(b"text/javascript; charset=utf-8", HEALTHCORE_JS.as_bytes())
        }
        (Method::Get, "/AppRegular.ttf") => static_response(b"font/ttf", FONT_REGULAR),
        (Method::Get, "/AppBold.ttf") => static_response(b"font/ttf", FONT_BOLD),
        _ => error_response(404, "not found"),
    }
}

/// Queues CleanTemp + OptimizeMemory for every computer in the given room.
fn handle_room_optimize(db: &Db, path: &str) -> Response<Cursor<Vec<u8>>> {
    let raw_room = &path["/api/rooms/".len()..path.len() - "/optimize".len()];
    let room = percent_decode(raw_room, false).trim().to_string();
    if room.is_empty() {
        return error_response(400, "empty room name");
    }
    let target = format!("room:{room}");
    let mut queued = 0;
    for command in [
        OptimizationCommand::CleanTemp,
        OptimizationCommand::OptimizeMemory,
    ] {
        match db.enqueue_command(&target, &command) {
            Ok(count) => queued = count,
            Err(e) => return error_response(500, &e),
        }
        let message = format!(
            "Кабинет {room}: команда {} поставлена в очередь",
            command_name(&command)
        );
        if let Err(e) = db.record_event(&target, "command", &message) {
            return error_response(500, &e);
        }
    }
    json_response(
        200,
        &json!({"ok": true, "room": room, "target": target, "queued": queued, "commands": ["CleanTemp", "OptimizeMemory"]}),
    )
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
            let label = match db.hostname(&target) {
                Ok(Some(host)) => host,
                _ => target.clone(),
            };
            let message = format!(
                "{label}: команда {} поставлена в очередь",
                command_name(&command)
            );
            let _ = db.record_event(&target, "command", &message);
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

fn http_raw_call(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String, String), String> {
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
    let content_type = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("Content-Type") {
                Some(value.trim().to_string())
            } else {
                None
            }
        })
        .unwrap_or_default();
    Ok((status, body.to_string(), content_type))
}

fn http_call(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, Value), String> {
    let (status, text, _) = http_raw_call(port, method, path, body)?;
    let json: Value = serde_json::from_str(&text).map_err(|e| format!("{e}: {text}"))?;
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
        for (path, mime, marker) in [
            ("/", "text/html; charset=utf-8", "HealthCore"),
            ("/healthcore", "text/html; charset=utf-8", "HealthCore"),
            ("/styles.css", "text/css; charset=utf-8", "--bg"),
            ("/healthcore.css", "text/css; charset=utf-8", "--bg:#0B0D10"),
            (
                "/healthcore.js",
                "text/javascript; charset=utf-8",
                "/api/events",
            ),
        ] {
            let (status, body, content_type) = http_raw_call(port, "GET", path, None)?;
            if status != 200 || !content_type.starts_with(mime) || !body.contains(marker) {
                return Err(format!(
                    "unexpected static response for {path}: {status} {content_type}"
                ));
            }
        }
        let (status, events) = http_call(port, "GET", "/api/events", None)?;
        if status != 200 || events["ok"] != true || !events["events"].is_array() {
            return Err(format!(
                "unexpected /api/events response: {status} {events}"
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
            "cpu_freq_mhz": 3200,
            "uptime_secs": 86_400,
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
            || ack["node"]["cpu_freq_mhz"] != 3200
            || ack["node"]["uptime_secs"] != 86_400
        {
            return Err(format!("health score / telemetry mismatch: {ack}"));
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
        db.record_event_amount("healthcore-selftest", "clean_temp", "очищено 420 МБ", 420)?;
        db.record_event_amount(
            "healthcore-selftest",
            "optimize_memory",
            "освобождено 680 МБ",
            680,
        )?;
        let (status, room) = http_call(port, "POST", "/api/rooms/101/optimize", None)?;
        if status != 200 || room["ok"] != true || room["queued"] != 1 {
            return Err(format!(
                "unexpected room optimize response: {status} {room}"
            ));
        }
        let (status, totals) = http_call(port, "GET", "/api/health", None)?;
        if status != 200 || totals["freed_temp_mb"] != 420 || totals["freed_ram_mb"] != 680 {
            return Err(format!("freed totals mismatch: {status} {totals}"));
        }
        let (status, recent) = http_call(port, "GET", "/api/events", None)?;
        if status != 200 || recent["events"].as_array().map_or(true, |e| e.len() < 4) {
            return Err(format!(
                "unexpected /api/events response: {status} {recent}"
            ));
        }
        let reopened = Db::open(&path)?;
        let stored = reopened.nodes(Some("101"))?;
        if stored.len() != 1
            || stored[0].id != "healthcore-selftest"
            || stored[0].health_score != expected_score
            || stored[0].status != HealthStatus::Ok
            || stored[0].cpu_freq_mhz != 3200
            || stored[0].uptime_secs != 86_400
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
            "embedded_assets": true,
            "room_optimize": true,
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
        assert_eq!(report["embedded_assets"], true);
        assert_eq!(report["room_optimize"], true);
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
