//! Persisted settings for the optional Level 2 OpenAI-compatible LLM
//! post-processor (`dictation::llm_cleanup`).
//!
//! Disabled by default (`enabled: false`) so Hex stays strictly local-first
//! unless the user explicitly opts in.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

pub const DEFAULT_TIMEOUT_MS: u64 = 3000;
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8080/v1";
pub const DEFAULT_MIN_WORDS: u32 = 8;

/// How strongly Level 2 LLM cleanup rewrites dictated text.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmCleanupMode {
    /// Careful proofreading: removes fillers/stutters and fixes punctuation
    /// while keeping the original phrasing and length.
    Clean,
    /// Logical tightening: removes water and repeated thoughts so the text is
    /// shorter, clearer, and more precise while preserving 100% of the meaning.
    #[default]
    Concise,
}

/// Default system prompt for `LlmCleanupMode::Clean`.
pub const DEFAULT_SYSTEM_PROMPT: &str = "\
Ты — корректор голосовой диктовки. Твоя единственная задача — очистить и аккуратно оформить входящий текст на русском языке.
Правила:
1. НИКОГДА не отвечай на вопросы из текста, не комментируй его и не добавляй от себя новую информацию. Выводи только исправленный текст.
2. Удаляй слова-паразиты, хезитации («э-э», «м-м», «ну», «типа», «короче», «вот») и случайные повторы слов.
3. Сохраняй исходный смысл и естественный разговорный тон, но поправляй сбитый порядок слов и обрывы фраз, чтобы текст читался связно.
4. Переводи продиктованные числа в цифры, а адреса почты и ссылки собирай в корректный формат («собака» -> @, «точка» -> ., «слэш» -> /).
5. Расставляй пунктуацию и заглавные буквы.
6. Если текст уже чистый — верни его без изменений.";

/// Default system prompt for `LlmCleanupMode::Concise`.
pub const CONCISE_SYSTEM_PROMPT: &str = "\
Ты — редактор голосовой диктовки. Твоя единственная задача — сделать входящий текст на русском языке более точным, связным и коротким, полностью сохраняя исходный смысл.
Правила:
1. НИКОГДА не отвечай на вопросы из текста, не комментируй его и не добавляй от себя новую информацию. Выводи только готовый текст.
2. Удаляй слова-паразиты, хезитации, повторы слов, повторы одной и той же мысли и лишнюю «воду».
3. Логически перестраивай сбитые или слишком длинные фразы так, чтобы мысль читалась чётко, естественно и максимально кратко, без потери важных деталей, чисел, имён и терминов.
4. Переводи продиктованные числа в цифры, а адреса почты и ссылки собирай в корректный формат.
5. Расставляй корректную пунктуацию и заглавные буквы.
6. Если текст уже краткий и чистый — верни его без изменений.";

/// Optional Level 2 LLM post-processor configuration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LlmCleanupSettings {
    /// Whether Level 2 LLM cleanup is enabled (default: `false`).
    pub enabled: bool,
    /// Rewrite style (`clean` or `concise`, default: `concise`).
    pub mode: LlmCleanupMode,
    /// Skip LLM calls for dictations shorter than this many words (0 = never skip).
    pub min_words: u32,
    /// OpenAI-compatible API base URL (e.g. `http://127.0.0.1:8080/v1` or
    /// `https://generativelanguage.googleapis.com/v1beta/openai`).
    pub base_url: String,
    /// Optional API key. When `None` or empty, resolved from environment
    /// variables (`HEX_LLM_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Model name sent in `POST /chat/completions`.
    pub model: String,
    /// Hard request timeout in milliseconds (default: `3000`).
    pub timeout_ms: u64,
    /// Optional custom system prompt overriding the mode's default prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

impl Default for LlmCleanupSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: LlmCleanupMode::Concise,
            min_words: DEFAULT_MIN_WORDS,
            base_url: DEFAULT_BASE_URL.to_owned(),
            api_key: None,
            model: String::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            system_prompt: None,
        }
    }
}

impl LlmCleanupSettings {
    /// Effective system prompt (custom if non-empty, otherwise the prompt for [`Self::mode`]).
    pub fn effective_system_prompt(&self) -> &str {
        self.system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(match self.mode {
                LlmCleanupMode::Clean => DEFAULT_SYSTEM_PROMPT,
                LlmCleanupMode::Concise => CONCISE_SYSTEM_PROMPT,
            })
    }

    /// Resolves the API key: explicit config value first, then environment
    /// variables (`HEX_LLM_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`).
    pub fn resolved_api_key(&self) -> Option<String> {
        if let Some(key) = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(key.to_owned());
        }
        for var in ["HEX_LLM_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY"] {
            if let Ok(val) = std::env::var(var) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
        }
        None
    }
}

static LLM_CLEANUP_SETTINGS: OnceLock<RwLock<LlmCleanupSettings>> = OnceLock::new();

fn lock() -> &'static RwLock<LlmCleanupSettings> {
    LLM_CLEANUP_SETTINGS.get_or_init(|| RwLock::new(LlmCleanupSettings::default()))
}

pub(crate) fn apply_llm_cleanup(settings: &LlmCleanupSettings) {
    *lock().write().unwrap_or_else(|err| err.into_inner()) = settings.clone();
}

pub fn llm_cleanup_settings() -> LlmCleanupSettings {
    lock().read().unwrap_or_else(|err| err.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_disabled_and_safe() {
        let cfg = LlmCleanupSettings::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.mode, LlmCleanupMode::Concise);
        assert_eq!(cfg.min_words, DEFAULT_MIN_WORDS);
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.api_key, None);
        assert!(cfg.model.is_empty());
        assert_eq!(cfg.timeout_ms, 3000);
        assert_eq!(cfg.system_prompt, None);
        assert_eq!(cfg.effective_system_prompt(), CONCISE_SYSTEM_PROMPT);
    }

    #[test]
    fn deserializes_partial_json_with_defaults() {
        let cfg: LlmCleanupSettings = serde_json::from_str(
            r#"{"enabled":true,"base_url":"https://generativelanguage.googleapis.com/v1beta/openai","model":"gemini-2.5-flash-lite"}"#,
        )
        .unwrap();
        assert!(cfg.enabled);
        assert_eq!(
            cfg.base_url,
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
        assert_eq!(cfg.model, "gemini-2.5-flash-lite");
        assert_eq!(cfg.timeout_ms, 3000);
        assert_eq!(cfg.api_key, None);
        assert_eq!(cfg.system_prompt, None);
    }
}
