//! Optional Level 2 OpenAI-compatible LLM post-processor for dictation cleanup.
//!
//! Receives the Level 1 cleaned text and sends a single low-temperature
//! `POST {base_url}/chat/completions` request via `crate::net::agent` with a
//! hard timeout (`timeout_ms`). On any network error, HTTP failure, timeout,
//! cancellation, or empty response, logs a warning (never logging transcript
//! text) and silently falls back to the Level 1 text.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::app_settings::LlmCleanupSettings;
use crate::dictation::processor::ProcessingObservation;

/// Profile name recorded in `ProcessingObservation` when Level 2 runs.
pub(crate) const PROFILE: &str = "Clean up what I say (LLM)";

const TEMPERATURE: f32 = 0.15;

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    temperature: f32,
    messages: [ChatMessage<'a>; 2],
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

/// Runs Level 2 LLM cleanup over `level1_text` using the currently applied
/// `LlmCleanupSettings`. Returns `None` when Level 2 is disabled or when
/// `level1_text` is shorter than `min_words` so short dictations paste
/// immediately after Level 1.
pub(crate) fn stage(
    level1_text: &str,
    cancelled: &AtomicBool,
) -> Option<(String, ProcessingObservation)> {
    let settings = crate::app_settings::llm_cleanup_settings();
    if !settings.enabled {
        return None;
    }
    if settings.min_words > 0
        && level1_text.split_whitespace().count() < settings.min_words as usize
    {
        return None;
    }
    Some(run_with_settings(level1_text, &settings, cancelled))
}

/// Runs Level 2 LLM cleanup with explicit `settings`. Always returns a usable
/// string — either the LLM output or `level1_text` on any fallback.
pub(crate) fn run_with_settings(
    level1_text: &str,
    settings: &LlmCleanupSettings,
    cancelled: &AtomicBool,
) -> (String, ProcessingObservation) {
    let started = Instant::now();
    let model_label = (!settings.model.trim().is_empty()).then(|| settings.model.trim().to_owned());

    if cancelled.load(Ordering::Acquire) {
        return fallback(level1_text, started, model_label, "dictation was cancelled");
    }
    if level1_text.trim().is_empty() {
        return fallback(level1_text, started, model_label, "empty input");
    }

    let base_url = settings.base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        tracing::warn!("LLM cleanup skipped: base_url is empty; falling back to Level 1");
        return fallback(level1_text, started, model_label, "base_url is empty");
    }
    let model = settings.model.trim();
    if model.is_empty() {
        tracing::warn!("LLM cleanup skipped: model is empty; falling back to Level 1");
        return fallback(level1_text, started, model_label, "model is empty");
    }

    let endpoint = if base_url.ends_with("/chat/completions") {
        base_url.to_owned()
    } else {
        format!("{base_url}/chat/completions")
    };
    let timeout = Duration::from_millis(settings.timeout_ms.max(100));

    match send_chat_completion(&endpoint, model, settings, level1_text, timeout) {
        Ok(cleaned) => {
            if cancelled.load(Ordering::Acquire) {
                return fallback(level1_text, started, model_label, "dictation was cancelled");
            }
            let trimmed = cleaned.trim();
            if trimmed.is_empty() {
                tracing::warn!(
                    host = %crate::net::host(&endpoint),
                    model,
                    "LLM cleanup returned empty content; falling back to Level 1"
                );
                return fallback(
                    level1_text,
                    started,
                    model_label,
                    "LLM returned empty response",
                );
            }
            let latency_ms = started.elapsed().as_millis() as u64;
            tracing::info!(
                host = %crate::net::host(&endpoint),
                model,
                latency_ms,
                "LLM cleanup completed"
            );
            (
                trimmed.to_owned(),
                ProcessingObservation {
                    profile: PROFILE.into(),
                    latency_ms,
                    model: model_label,
                    fallback: None,
                },
            )
        }
        Err(reason) => {
            tracing::warn!(
                host = %crate::net::host(&endpoint),
                model,
                %reason,
                "LLM cleanup failed; falling back to Level 1"
            );
            fallback(level1_text, started, model_label, reason)
        }
    }
}

fn fallback(
    level1_text: &str,
    started: Instant,
    model: Option<String>,
    reason: impl Into<String>,
) -> (String, ProcessingObservation) {
    (
        level1_text.to_owned(),
        ProcessingObservation {
            profile: PROFILE.into(),
            latency_ms: started.elapsed().as_millis() as u64,
            model,
            fallback: Some(reason.into()),
        },
    )
}

fn send_chat_completion(
    endpoint: &str,
    model: &str,
    settings: &LlmCleanupSettings,
    user_text: &str,
    timeout: Duration,
) -> Result<String, String> {
    let payload = ChatRequest {
        model,
        temperature: TEMPERATURE,
        messages: [
            ChatMessage {
                role: "system",
                content: settings.effective_system_prompt(),
            },
            ChatMessage {
                role: "user",
                content: user_text,
            },
        ],
    };
    let body = serde_json::to_string(&payload)
        .map_err(|err| format!("failed to serialize request: {err}"))?;

    let agent = crate::net::agent(endpoint, |cfg| {
        cfg.timeout_global(Some(timeout))
            .timeout_connect(Some(timeout))
    });

    let mut req = agent
        .post(endpoint)
        .header("Content-Type", "application/json");
    if let Some(api_key) = settings.resolved_api_key() {
        req = req.header("Authorization", &format!("Bearer {api_key}"));
    }

    let mut response = req
        .send(body.as_str())
        .map_err(|err| crate::net::reason(&err))?;

    let raw = response
        .body_mut()
        .read_to_string()
        .map_err(|err| format!("failed to read response body: {err}"))?;

    let parsed: ChatResponse =
        serde_json::from_str(&raw).map_err(|err| format!("invalid chat completion JSON: {err}"))?;

    parsed
        .choices
        .into_iter()
        .next()
        .and_then(|choice| choice.message.content)
        .ok_or_else(|| "response contained no choices".to_owned())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Spawns a one-shot local HTTP mock server and returns its `http://127.0.0.1:<port>/v1` URL.
    fn spawn_mock_server(
        delay: Duration,
        status_line: &'static str,
        response_body: String,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut received = Vec::new();
            let mut buf = [0u8; 4096];
            let mut expected_total: Option<usize> = None;
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        received.extend_from_slice(&buf[..n]);
                        if expected_total.is_none()
                            && let Some(pos) = received.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            let headers = String::from_utf8_lossy(&received[..pos]);
                            let content_len = headers
                                .lines()
                                .find_map(|line| {
                                    let (k, v) = line.split_once(':')?;
                                    k.trim()
                                        .eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            expected_total = Some(pos + 4 + content_len);
                        }
                        if expected_total.is_some_and(|total| received.len() >= total) {
                            break;
                        }
                    }
                }
            }
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            let reply = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                response_body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
            String::from_utf8_lossy(&received).into_owned()
        });
        (format!("http://{addr}/v1"), handle)
    }

    fn settings_for(base_url: String, timeout_ms: u64) -> LlmCleanupSettings {
        LlmCleanupSettings {
            enabled: true,
            mode: crate::app_settings::LlmCleanupMode::Concise,
            min_words: 0,
            base_url,
            api_key: Some("test-key-123".into()),
            model: "gemini-2.5-flash-lite".into(),
            timeout_ms,
            system_prompt: None,
        }
    }

    #[test]
    fn successful_llm_cleanup_returns_polished_text_and_sends_auth_header() {
        let body = serde_json::json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Мы встречаемся завтра в 15:00, напиши на ivan@gmail.com."
                }
            }]
        })
        .to_string();
        let (base_url, handle) = spawn_mock_server(Duration::ZERO, "HTTP/1.1 200 OK", body);
        let cfg = settings_for(base_url, 3000);
        let cancelled = AtomicBool::new(false);

        let (text, obs) = run_with_settings(
            "Мы встречаемся завтра в 15 напиши на ivan@gmail.com",
            &cfg,
            &cancelled,
        );

        let raw_req = handle.join().expect("server thread");
        assert!(raw_req.starts_with("POST /v1/chat/completions HTTP/1.1"));
        assert!(
            raw_req.contains("Authorization: Bearer test-key-123")
                || raw_req.contains("authorization: Bearer test-key-123")
        );
        assert_eq!(
            text,
            "Мы встречаемся завтра в 15:00, напиши на ivan@gmail.com."
        );
        assert_eq!(obs.profile, PROFILE);
        assert_eq!(obs.model.as_deref(), Some("gemini-2.5-flash-lite"));
        assert_eq!(obs.fallback, None);
    }

    #[test]
    fn timeout_falls_back_to_level1_text() {
        let body = serde_json::json!({
            "choices": [{ "message": { "content": "Слишком поздно" } }]
        })
        .to_string();
        let (base_url, _handle) =
            spawn_mock_server(Duration::from_millis(600), "HTTP/1.1 200 OK", body);
        let cfg = settings_for(base_url, 150);
        let cancelled = AtomicBool::new(false);

        let level1 = "Я купил 25 яблок и пошёл домой.";
        let (text, obs) = run_with_settings(level1, &cfg, &cancelled);

        assert_eq!(text, level1);
        assert!(
            obs.fallback.is_some(),
            "expected fallback reason on timeout"
        );
    }

    #[test]
    fn server_error_falls_back_to_level1_text() {
        let (base_url, handle) = spawn_mock_server(
            Duration::ZERO,
            "HTTP/1.1 500 Internal Server Error",
            r#"{"error":"upstream overloaded"}"#.to_owned(),
        );
        let cfg = settings_for(base_url, 3000);
        let cancelled = AtomicBool::new(false);

        let level1 = "Открой github.com/anomalyco/hex";
        let (text, obs) = run_with_settings(level1, &cfg, &cancelled);
        let _ = handle.join();

        assert_eq!(text, level1);
        assert!(
            obs.fallback.as_deref().is_some_and(|r| r.contains("500")),
            "expected HTTP 500 fallback, got {:?}",
            obs.fallback
        );
    }

    #[test]
    fn empty_llm_content_falls_back_to_level1_text() {
        let body = serde_json::json!({
            "choices": [{ "message": { "content": "   " } }]
        })
        .to_string();
        let (base_url, handle) = spawn_mock_server(Duration::ZERO, "HTTP/1.1 200 OK", body);
        let cfg = settings_for(base_url, 3000);
        let cancelled = AtomicBool::new(false);

        let level1 = "Текст после первого уровня.";
        let (text, obs) = run_with_settings(level1, &cfg, &cancelled);
        let _ = handle.join();

        assert_eq!(text, level1);
        assert!(obs.fallback.is_some());
    }
}
