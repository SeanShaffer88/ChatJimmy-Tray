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

    let resp = agent()
        .post(endpoint)
        .set("Content-Type", "application/json")
        .set(
            "Accept",
            "application/json, text/event-stream, text/plain;q=0.9",
        )
        .send_json(&payload)
        .map_err(|e| format!("Request failed: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("Failed reading response body: {e}"))?;

    let reply = normalize_response_body(&body);
    if reply.is_empty() {
        return Err("Empty response returned by chatjimmy.ai.".to_string());
    }
    Ok(reply)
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
}
