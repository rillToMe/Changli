//! Adapter gateway AI OpenAI-compatible (xKiro).
//!
//! Versi Node memakai **tiga** klien terpisah (Groq chat, Mistral vision,
//! Cerebras summarize) — masing-masing dengan copy-paste rotasi key dan
//! quirk field sendiri. Di sini ketiganya digantikan **satu** implementasi
//! generik yang menembak `POST {base_url}/chat/completions`.
//!
//! Karena xKiro mengekspos katalog model yang sama lewat wire format OpenAI,
//! chat, vision, dan summarize cukup dibedakan oleh nilai `model` — bukan
//! oleh klien berbeda. Ini juga menghapus seluruh kelas bug cooldown
//! per-provider (mis. typo `cooldownutils` di `mistralClient.js`).

use std::sync::Arc;

use async_trait::async_trait;
use changli_app::key_rotation::{should_rotate, KeyRotator};
use changli_app::ports::ai::{ChatProvider, VisionProvider};
use changli_domain::{AiResponse, ChatMessage, TokenUsage, VisionRequest};
use serde::Deserialize;
use serde_json::json;

/// Batas output default (meniru `max_tokens: 500` di Groq Node).
pub const DEFAULT_MAX_TOKENS: u32 = 500;
/// Temperature default (meniru Node).
pub const DEFAULT_TEMPERATURE: f32 = 0.7;

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<UsageBody>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    #[serde(default)]
    message: ChoiceMessage,
}

#[derive(Debug, Deserialize, Default)]
struct ChoiceMessage {
    #[serde(default)]
    content: String,
}

#[derive(Debug, Deserialize, Default)]
struct UsageBody {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

impl UsageBody {
    fn into_usage(self) -> TokenUsage {
        TokenUsage {
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            total_tokens: self.total_tokens,
        }
        .normalized()
    }
}

/// Provider generik OpenAI-compatible (chat **dan** vision).
pub struct OpenAiCompat {
    name: &'static str,
    base_url: String,
    model: String,
    rotator: Arc<KeyRotator>,
    http: reqwest::Client,
    temperature: f32,
    max_tokens: u32,
}

impl OpenAiCompat {
    pub fn new(
        name: &'static str,
        base_url: impl Into<String>,
        model: impl Into<String>,
        rotator: Arc<KeyRotator>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            name,
            base_url: base_url.into(),
            model: model.into(),
            rotator,
            http,
            temperature: DEFAULT_TEMPERATURE,
            max_tokens: DEFAULT_MAX_TOKENS,
        }
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }

    /// Kirim satu request ke gateway dengan rotasi key + retry.
    async fn send(&self, body: serde_json::Value) -> anyhow::Result<AiResponse> {
        let attempts = self.rotator.len();
        if attempts == 0 {
            anyhow::bail!("{}: tidak ada API key yang dikonfigurasi", self.name);
        }

        for _ in 0..attempts {
            let now = chrono::Utc::now().timestamp_millis();
            let Some(key) = self.rotator.next_available(now) else {
                anyhow::bail!("{}: semua key sedang cooldown", self.name);
            };

            let resp = self
                .http
                .post(self.endpoint())
                .bearer_auth(&key)
                .json(&body)
                .send()
                .await?;

            let status = resp.status();
            if status.is_success() {
                let parsed: ChatCompletionResponse = resp.json().await?;
                let text = parsed
                    .choices
                    .into_iter()
                    .next()
                    .map(|c| c.message.content)
                    .unwrap_or_default();
                return Ok(AiResponse {
                    text,
                    usage: parsed.usage.unwrap_or_default().into_usage(),
                });
            }

            if should_rotate(status.as_u16()) {
                tracing::warn!(
                    provider = self.name,
                    status = status.as_u16(),
                    "key rate-limited/invalid, cooling down 60s"
                );
                self.rotator
                    .cooldown(&key, chrono::Utc::now().timestamp_millis());
                continue;
            }

            let err_body = resp.text().await.unwrap_or_default();
            anyhow::bail!("{}: HTTP {} — {}", self.name, status.as_u16(), err_body);
        }

        anyhow::bail!("{}: semua key exhausted", self.name)
    }

    fn text_body(&self, messages: &[ChatMessage]) -> serde_json::Value {
        let msgs: Vec<_> = messages
            .iter()
            .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
            .collect();

        json!({
            "model": self.model,
            "messages": msgs,
            "temperature": self.temperature,
            "max_tokens": self.max_tokens,
        })
    }

    fn vision_body(&self, req: &VisionRequest) -> serde_json::Value {
        let prompt = if req.prompt.trim().is_empty() {
            "Deskripsikan gambar ini."
        } else {
            req.prompt.as_str()
        };

        json!({
            "model": self.model,
            "messages": [{
                "role": "user",
                "content": [
                    {
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:{};base64,{}", req.mime_type, req.base64_image)
                        }
                    },
                    { "type": "text", "text": prompt }
                ]
            }],
            "max_tokens": self.max_tokens,
        })
    }
}

#[async_trait]
impl ChatProvider for OpenAiCompat {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn chat(&self, messages: &[ChatMessage]) -> anyhow::Result<AiResponse> {
        self.send(self.text_body(messages)).await
    }
}

#[async_trait]
impl VisionProvider for OpenAiCompat {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn analyze_image(&self, request: &VisionRequest) -> anyhow::Result<AiResponse> {
        self.send(self.vision_body(request)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use changli_domain::ChatRole;

    fn provider(model: &str) -> OpenAiCompat {
        OpenAiCompat::new(
            "test",
            "https://api.xkiro.com/v1",
            model,
            Arc::new(KeyRotator::new(["k".to_string()])),
            reqwest::Client::new(),
        )
    }

    #[test]
    fn text_body_uses_openai_shape() {
        let p = provider("qwen/qwen3.7-flash:free");
        let body = p.text_body(&[ChatMessage::user("hai")]);
        assert_eq!(body["model"], "qwen/qwen3.7-flash:free");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "hai");
        assert_eq!(body["max_tokens"], DEFAULT_MAX_TOKENS);
    }

    #[test]
    fn vision_body_builds_data_uri_and_text() {
        let p = provider("qwen/qwen3-vl-plus:free");
        let body = p.vision_body(&VisionRequest {
            prompt: "apa ini?".to_string(),
            base64_image: "AAA".to_string(),
            mime_type: "image/jpeg".to_string(),
        });
        assert_eq!(body["messages"][0]["content"][0]["type"], "image_url");
        assert_eq!(
            body["messages"][0]["content"][0]["image_url"]["url"],
            "data:image/jpeg;base64,AAA"
        );
        assert_eq!(body["messages"][0]["content"][1]["type"], "text");
        assert_eq!(body["messages"][0]["content"][1]["text"], "apa ini?");
    }

    #[test]
    fn vision_body_defaults_empty_prompt() {
        let p = provider("m");
        let body = p.vision_body(&VisionRequest {
            prompt: "   ".to_string(),
            base64_image: "A".to_string(),
            mime_type: "image/png".to_string(),
        });
        assert_eq!(
            body["messages"][0]["content"][1]["text"],
            "Deskripsikan gambar ini."
        );
    }

    #[test]
    fn role_serializes_lowercase() {
        let p = provider("m");
        let body = p.text_body(&[ChatMessage::system("s"), ChatMessage::assistant("a")]);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["role"], "assistant");
        let _ = ChatRole::User;
    }
}
