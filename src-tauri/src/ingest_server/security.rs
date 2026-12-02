use crate::models::{Action, ProbeType, Task};
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;

pub fn generate_random_ingest_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub(super) fn is_allowed_host(host_header: &str) -> bool {
    let trimmed = host_header.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return false;
    }
    if matches!(trimmed.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1") {
        return true;
    }
    if let Some(port) = trimmed.strip_prefix("[::1]:") {
        return !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
    }
    if let Some((host, port)) = trimmed.rsplit_once(':') {
        return matches!(host, "127.0.0.1" | "localhost")
            && !port.is_empty()
            && port.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

pub(super) fn is_allowed_origin(origin_header: &str) -> bool {
    let trimmed = origin_header.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    if let Some(rest) = low
        .strip_prefix("chrome-extension://")
        .or_else(|| low.strip_prefix("moz-extension://"))
        .or_else(|| low.strip_prefix("edge-extension://"))
    {
        return !rest.is_empty() && !rest.contains('/');
    }
    if low == "http://tauri.localhost" || low == "https://tauri.localhost" {
        return true;
    }
    if let Some(after) = low.strip_prefix("http://") {
        let host_port = after.trim_end_matches('/');
        if !host_port.contains('/') {
            return is_allowed_host(host_port);
        }
    }
    false
}

pub(super) fn check_auth(headers: &HeaderMap, expected_token: &str) -> bool {
    let expected = expected_token.trim();
    if expected.is_empty() {
        return true;
    }
    headers
        .get("x-capsule-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        == Some(expected)
}

pub(super) fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "ok": false, "error": "invalid X-Capsule-Token" })),
    )
        .into_response()
}

pub(super) async fn security_and_cors_middleware(
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if let Some(host_val) = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()) {
        if !is_allowed_host(host_val) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "ok": false, "error": "forbidden host" })),
            )
                .into_response();
        }
    }

    let allowed_origin = match req.headers().get(header::ORIGIN) {
        Some(origin_raw) => {
            let Ok(origin_str) = origin_raw.to_str() else {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "ok": false, "error": "forbidden origin" })),
                )
                    .into_response();
            };
            if !is_allowed_origin(origin_str) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "ok": false, "error": "forbidden origin" })),
                )
                    .into_response();
            }
            header::HeaderValue::from_str(origin_str.trim()).ok()
        }
        None => None,
    };

    let mut resp = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };

    if let Some(origin_hv) = allowed_origin {
        let h = resp.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_hv);
        h.insert(header::VARY, header::HeaderValue::from_static("Origin"));
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            header::HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            header::HeaderValue::from_static("Content-Type, X-Capsule-Token"),
        );
    }
    resp
}

pub(super) fn has_high_risk_action_or_probe(task: &Task) -> bool {
    if task
        .condition
        .as_ref()
        .is_some_and(|c| c.probe_type == ProbeType::Shell)
    {
        return true;
    }
    task.actions.iter().any(|act| match act {
        Action::Launch { .. } => true,
        Action::Open { target } => {
            let low = target.trim().trim_matches('"').to_ascii_lowercase();
            let is_web = low.starts_with("http://") || low.starts_with("https://");
            if is_web {
                return false;
            }
            const RISKY_EXTS: &[&str] = &[".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".msi", ".wsf"];
            const RISKY_BINS: &[&str] = &[
                "cmd.exe",
                "powershell.exe",
                "pwsh.exe",
                "wscript.exe",
                "cscript.exe",
                "mshta.exe",
                "cmd",
                "powershell",
                "pwsh",
            ];
            RISKY_EXTS.iter().any(|ext| low.ends_with(ext))
                || RISKY_BINS.iter().any(|bin| {
                    low == *bin || low.ends_with(&format!("\\{bin}")) || low.ends_with(&format!("/{bin}"))
                })
        }
        Action::Notify { .. } => false,
    })
}
