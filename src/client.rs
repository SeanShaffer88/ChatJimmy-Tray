use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatOptions {
    selected_model: String,
    system_prompt: String,
    top_k: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatRequest<'a> {
    messages: &'a [ChatMessage],
    chat_options: ChatOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<()>,
}

/// Shared HTTP agent (v0.2.0): built once — connection/TLS pooling is
/// reused across sends instead of paying a fresh Agent (and TLS pool)
/// per request.
static AGENT: OnceLock<ureq::Agent> = OnceLock::new();

fn agent() -> &'static ureq::Agent {
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(45))
            .timeout_write(Duration::from_secs(15))
            .build()
    })
}

pub fn strip_stats_block(raw: &str) -> String {
    let cleaned = match raw.find("<|stats|>") {
        Some(idx) => &raw[..idx],
        None => raw,
    };
    cleaned.trim().to_string()
}

pub fn normalize_response_body(raw: &str) -> String {
    let without_stats = match raw.find("<|stats|>") {
        Some(idx) => &raw[..idx],
        None => raw,
    };

    let mut sse_acc = String::new();
    let mut saw_sse_data = false;

    for line in without_stats.lines() {
        let trimmed = line.trim();
        if let Some(data) = trimmed.strip_prefix("data:") {
            let payload = data.trim();
            if payload.is_empty() || payload == "[DONE]" {
                continue;
            }
            saw_sse_data = true;
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) {
                if let Some(token) = val
                    .get("content")
                    .or_else(|| val.get("text"))
                    .or_else(|| val.get("response"))
                    .and_then(|v| v.as_str())
                {
                    sse_acc.push_str(token);
                    continue;
                }
                if let Some(delta) = val
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("delta"))
                    .and_then(|d| d.get("content"))
                    .and_then(|v| v.as_str())
                {
                    sse_acc.push_str(delta);
                    continue;
                }
            }
            sse_acc.push_str(payload);
        }
    }

    if saw_sse_data && !sse_acc.trim().is_empty() {
        strip_stats_block(&sse_acc)
    } else {
        without_stats.trim().to_string()
    }
}

/// Total attempts for one send (v0.2.2 redundancy): 1 initial try +
/// 2 retries, only for transient failures — a chat send is a stateless
/// request, so retrying it cannot duplicate a stored side effect.
pub const MAX_ATTEMPTS: u32 = 3;

/// Whether an HTTP status is worth retrying: rate limiting and server
/// errors are transient; other 4xx are the request's own fault and a
/// retry would fail identically.
pub fn is_transient_status(code: u16) -> bool {
    code == 429 || (500..600).contains(&code)
}

/// Backoff before retry `attempt` (1-based): 400 ms, then 1.2 s, plus
/// a small deterministic jitter derived from the attempt so repeated
/// runs do not retry in lockstep. No RNG dependency needed.
pub fn backoff_delay(attempt: u32) -> Duration {
    let base = match attempt {
        0 | 1 => 400,
        _ => 1200,
    };
    Duration::from_millis(base + u64::from(attempt % 3) * 37)
}

/// One send attempt. The bool flags a transient failure (retryable).
fn send_once(payload: &ChatRequest<'_>, endpoint: &str) -> Result<String, (String, bool)> {
    let resp = agent()
        .post(endpoint)
        .set("Content-Type", "application/json")
        .set(
            "Accept",
            "application/json, text/event-stream, text/plain;q=0.9",
        )
        .send_json(payload)
        .map_err(|e| {
            let transient = match &e {
                ureq::Error::Status(code, _) => is_transient_status(*code),
                // Transport errors (connect/timeout/DNS hiccup) are
                // exactly what a retry exists for.
                ureq::Error::Transport(_) => true,
            };
            (format!("Request failed: {e}"), transient)
        })?;

    let body = resp
        .into_string()
        .map_err(|e| (format!("Failed reading response body: {e}"), true))?;

    let reply = normalize_response_body(&body);
    if reply.is_empty() {
        // An empty 200 body is a server hiccup, not an answer.
        return Err(("Empty response returned by chatjimmy.ai.".to_string(), true));
    }
    Ok(reply)
}

pub fn send_chat(
    endpoint: &str,
    model: &str,
    system_prompt: &str,
    top_k: u32,
    messages: &[ChatMessage],
) -> Result<String, String> {
    if messages.is_empty() {
        return Err("Cannot send an empty message list.".to_string());
    }

    let payload = ChatRequest {
        messages,
        chat_options: ChatOptions {
            selected_model: model.to_string(),
            system_prompt: system_prompt.to_string(),
            top_k,
        },
        attachment: None,
    };

    let mut attempt = 0;
    loop {
        attempt += 1;
        match send_once(&payload, endpoint) {
            Ok(reply) => return Ok(reply),
            Err((msg, transient)) => {
                if !transient || attempt >= MAX_ATTEMPTS {
                    return Err(msg);
                }
                crate::log::warn(&format!(
                    "send attempt {attempt}/{MAX_ATTEMPTS} failed transiently; retrying: {msg}"
                ));
                std::thread::sleep(backoff_delay(attempt));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_stats_suffix() {
        let raw = "Hello from Jimmy! <|stats|>{\"tokens\":12,\"ttft\":0.18}";
        assert_eq!(strip_stats_block(raw), "Hello from Jimmy!");
    }

    #[test]
    fn handles_sse_stream_chunks() {
        let raw = "data: {\"content\":\"Rust \"}\ndata: {\"content\":\"rocks\"}\ndata: [DONE]\n<|stats|>{}";
        assert_eq!(normalize_response_body(raw), "Rust rocks");
    }

    #[test]
    fn plain_text_passthrough() {
        assert_eq!(normalize_response_body("  hello  "), "hello");
    }

    #[test]
    fn retry_classification() {
        assert!(is_transient_status(429));
        assert!(is_transient_status(500));
        assert!(is_transient_status(503));
        assert!(!is_transient_status(400));
        assert!(!is_transient_status(401));
        assert!(!is_transient_status(404));
        assert!(!is_transient_status(200));
    }

    #[test]
    fn backoff_grows_and_is_bounded() {
        assert!(backoff_delay(1) >= Duration::from_millis(400));
        assert!(backoff_delay(2) > backoff_delay(1));
        assert!(backoff_delay(2) < Duration::from_secs(2));
    }
}
