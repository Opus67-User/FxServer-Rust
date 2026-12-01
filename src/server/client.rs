use axum::{
    body::to_bytes,
    extract::Request,
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

const MAX_REQUEST_BYTES: usize = 100 * 1024;
const SESSION_UNAVAILABLE: &str =
    "FxServer-Rust detected your FiveM client, but game sessions are not available yet.";

pub(super) async fn handle(request: Request) -> Response {
    if request.method() != Method::POST {
        return (StatusCode::METHOD_NOT_ALLOWED, "/client is POST only").into_response();
    }
    let Ok(body) = to_bytes(request.into_body(), MAX_REQUEST_BYTES).await else {
        return json!({ "error": "POST data too big" })
            .to_string()
            .into_response();
    };

    let mut fields = std::collections::BTreeMap::new();
    for (name, value) in form_urlencoded::parse(&body) {
        fields.entry(name).or_insert(value);
    }

    let (value, line_ending) = match fields.get("method").map(|value| value.as_ref()) {
        Some("initConnect") => {
            let error = if !["name", "guid", "protocol"]
                .iter()
                .all(|field| fields.contains_key(*field))
            {
                "fields missing".to_owned()
            } else if protocol(&fields["protocol"]) < 12 {
                concat!(
                    "Client/server version mismatch. Restart your game client to update. ",
                    "If that did not help, this server is using too new a version for the current game client."
                )
                .to_owned()
            } else {
                match fields.get("gameName").map(|value| value.as_ref()) {
                    None | Some("" | "gta5") => SESSION_UNAVAILABLE.to_owned(),
                    Some(game) => format!("Client/Server game mismatch: {game}/gta5"),
                }
            };
            (json!({ "error": error }), "\r\n")
        }
        Some("getEndpoints") if fields.contains_key("token") => (Value::Bool(false), "\r\n"),
        Some("getEndpoints") => (json!({ "error": "fields missing" }), "\r\n"),
        None => (json!({ "error": "missing method" }), ""),
        Some(_) => (json!({ "error": "invalid method" }), ""),
    };
    format!("{value}{line_ending}").into_response()
}

fn protocol(value: &str) -> i32 {
    let value = value.trim_start_matches(|character: char| character.is_ascii_whitespace());
    let (sign, digits) = match value.as_bytes().first() {
        Some(b'-') => (-1, &value.as_bytes()[1..]),
        Some(b'+') => (1, &value.as_bytes()[1..]),
        _ => (1, value.as_bytes()),
    };
    digits
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .fold(0_i32, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(i32::from(digit - b'0'))
        })
        .saturating_mul(sign)
}
