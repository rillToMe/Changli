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
use changli_app::key_rotation::{KeyRotator, should_rotate};
use changli_app::ports::ai::{ChatProvider, VisionProvider, WebCall, WebDecision};
use changli_domain::{AiResponse, ChatMessage, TokenUsage, VisionRequest};
use serde::Deserialize;
use serde_json::json;

/// Batas output default (meniru `max_tokens: 500` di Groq Node).
pub const DEFAULT_MAX_TOKENS: u32 = 500;
/// Temperature default (meniru Node).
pub const DEFAULT_TEMPERATURE: f32 = 0.7;
const WEB_SEARCH: &str = "web_search";

#[derive(Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<Choice>,
    usage: Option<TokenUsage>,
}

#[derive(Deserialize)]
struct Choice {
    message: ChoiceMessage,
}

#[derive(Deserialize)]
struct ChoiceMessage {
    content: Option<String>,
    tool_calls: Option<Vec<ToolCall>>,
}

#[derive(Deserialize)]
struct ToolCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: Function,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebArguments {
    query: String,
}

impl ChatCompletionResponse {
    fn decision(self, offered: bool) -> anyhow::Result<WebDecision> {
        let Some(Choice { message }) = self.choices.into_iter().next() else {
            anyhow::bail!("Gateway tidak mengembalikan pilihan jawaban");
        };
        let usage = self.usage.unwrap_or_default().normalized();
        let calls = message.tool_calls.unwrap_or_default();
        if calls.is_empty() {
            let text = message.content.unwrap_or_default();
            anyhow::ensure!(!text.trim().is_empty(), "Jawaban gateway kosong");
            return Ok(WebDecision::Answer(AiResponse { text, usage }));
        }
        // Jangan jalankan panggilan tambahan atau mengirimkan argumen mentah ke log.
        anyhow::ensure!(
            offered && calls.len() == 1,
            "Jumlah panggilan tool tidak valid"
        );
        let call = &calls[0];
        anyhow::ensure!(
            call.kind == "function"
                && call.function.name == WEB_SEARCH
                && !call.id.is_empty()
                && call.id.len() <= 256
                && !call.id.chars().any(|c| c.is_control() || c.is_whitespace()),
            "Panggilan tool tidak valid"
        );
        let arguments = call.function.arguments.trim();
        anyhow::ensure!(
            arguments.starts_with('{'),
            "Argumen web_search harus berupa objek"
        );
        let args: WebArguments = serde_json::from_str(arguments)
            .map_err(|_| anyhow::anyhow!("Argumen web_search tidak valid"))?;
        anyhow::ensure!(!args.query.trim().is_empty(), "Kueri web_search kosong");
        Ok(WebDecision::Search {
            call: WebCall {
                id: call.id.clone(),
                query: args.query,
            },
            usage,
        })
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
    async fn send(&self, body: serde_json::Value) -> anyhow::Result<WebDecision> {
        let offered = body.get("tools").is_some();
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
                .await
                .map_err(|_| anyhow::anyhow!("{}: koneksi gateway gagal", self.name))?;

            let status = resp.status();
            if status.is_success() {
                let parsed: ChatCompletionResponse = resp
                    .json()
                    .await
                    .map_err(|_| anyhow::anyhow!("{}: respons gateway tidak valid", self.name))?;
                return parsed.decision(offered);
            }

            if offered && matches!(status.as_u16(), 400 | 422 | 501) {
                return Ok(WebDecision::Unsupported);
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

            anyhow::bail!("{}: HTTP {}", self.name, status.as_u16());
        }

        anyhow::bail!("{}: semua key exhausted", self.name)
    }

    async fn send_answer(&self, body: serde_json::Value) -> anyhow::Result<AiResponse> {
        match self.send(body).await? {
            WebDecision::Answer(reply) => Ok(reply),
            _ => anyhow::bail!("Gateway tidak memberikan jawaban teks"),
        }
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

    fn web_body(&self, messages: &[ChatMessage]) -> serde_json::Value {
        let mut body = self.text_body(messages);
        body["tool_choice"] = json!("auto");
        body["tools"] = json!([{
            "type": "function",
            "function": {
                "name": WEB_SEARCH,
                "description": "Cari informasi publik dengan Brave sekali bila pengguna meminta pencarian atau jawaban perlu verifikasi terkini. Jawab langsung untuk obrolan biasa dan pertanyaan tentang kemampuanmu.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Salin potongan teks persis dari pertanyaan pengguna saat ini. Jangan sertakan metadata, riwayat, kutipan, atau data pribadi."
                        }
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }
            }
        }]);
        body
    }

    fn web_answer_body(
        &self,
        messages: &[ChatMessage],
        call: &WebCall,
        results: &str,
    ) -> serde_json::Value {
        // Tanpa tools pada putaran kedua, sehingga jawaban harus berupa teks.
        let mut body = self.text_body(messages);
        let history = body["messages"]
            .as_array_mut()
            .expect("text_body berisi daftar pesan");
        history.push(json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{
                "id": call.id,
                "type": "function",
                "function": {
                    "name": WEB_SEARCH,
                    "arguments": json!({"query": call.query}).to_string()
                }
            }]
        }));
        history.push(json!({"role": "tool", "tool_call_id": call.id, "content": results}));
        body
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
                "role": "system",
                "content": req.system_prompt,
            }, {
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
        self.send_answer(self.text_body(messages)).await
    }

    async fn chat_with_web(&self, messages: &[ChatMessage]) -> anyhow::Result<WebDecision> {
        self.send(self.web_body(messages)).await
    }

    async fn answer_with_web(
        &self,
        messages: &[ChatMessage],
        call: &WebCall,
        results: &str,
    ) -> anyhow::Result<AiResponse> {
        self.send_answer(self.web_answer_body(messages, call, results))
            .await
    }
}

#[async_trait]
impl VisionProvider for OpenAiCompat {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn analyze_image(&self, request: &VisionRequest) -> anyhow::Result<AiResponse> {
        self.send_answer(self.vision_body(request)).await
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
        assert!(body.get("tools").is_none());
    }

    fn tool_call() -> serde_json::Value {
        json!({
            "id": "call_42", "type": "function",
            "function": {"name": "web_search", "arguments": r#"{"query":"cuaca Bali"}"#}
        })
    }

    fn completion(message: serde_json::Value) -> ChatCompletionResponse {
        serde_json::from_value(json!({
            "choices": [{"message": message}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 4}
        }))
        .unwrap()
    }

    #[test]
    fn offers_one_optional_search_and_accepts_a_direct_answer() {
        let body = provider("m").web_body(&[ChatMessage::user("hai")]);
        assert_eq!(body["tool_choice"], "auto");
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "function");
        let function = &tools[0]["function"];
        assert_eq!(function["name"], "web_search");
        assert_eq!(function["parameters"]["required"], json!(["query"]));
        assert_eq!(function["parameters"]["additionalProperties"], false);
        let reply = completion(json!({"content":"Hai!", "tool_calls":null}));
        let WebDecision::Answer(answer) = reply.decision(true).unwrap() else {
            panic!()
        };
        assert_eq!(answer.text, "Hai!");
        assert_eq!(answer.usage.total_tokens, 16);
    }

    #[test]
    fn null_content_tool_call_is_paired_with_its_result_and_no_more_tools() {
        let reply = completion(json!({"content":null, "tool_calls":[tool_call()]}));
        let WebDecision::Search { call, usage } = reply.decision(true).unwrap() else {
            panic!()
        };
        assert_eq!(call.query, "cuaca Bali");
        assert_eq!(usage.total_tokens, 16);
        let input = [
            ChatMessage::system("instruksi"),
            ChatMessage::user("cuaca Bali"),
        ];
        let results = r#"{"hasil_web":[{"judul":"Ramalan"}]}"#;
        let body = provider("m").web_answer_body(&input, &call, results);
        assert!(body.get("tools").is_none());
        let msgs = &body["messages"];
        assert_eq!(msgs[1]["content"], "cuaca Bali");
        assert_eq!(msgs[2]["role"], "assistant");
        assert_eq!(msgs[2]["tool_calls"], json!([tool_call()]));
        assert_eq!(
            msgs[3],
            json!({"role":"tool", "tool_call_id":"call_42", "content":results})
        );
    }

    #[test]
    fn rejects_unknown_malformed_or_additional_calls_without_echoing_arguments() {
        let mut unknown = tool_call();
        unknown["function"]["name"] = json!("other");
        let mut missing_id = tool_call();
        missing_id["id"] = json!("");
        for calls in [
            json!([unknown]),
            json!([missing_id]),
            json!([tool_call(), tool_call()]),
        ] {
            assert!(
                completion(json!({"tool_calls":calls}))
                    .decision(true)
                    .is_err()
            );
        }
        for args in [
            "secret",
            r#"["secret"]"#,
            r#"{"query":"secret","extra":1}"#,
            r#"{"query":" "}"#,
        ] {
            let mut call = tool_call();
            call["function"]["arguments"] = json!(args);
            let error = completion(json!({"tool_calls":[call]}))
                .decision(true)
                .err()
                .unwrap();
            assert!(!error.to_string().contains("secret"));
        }
        assert!(
            completion(json!({"tool_calls":[tool_call()]}))
                .decision(false)
                .is_err()
        );
    }

    #[tokio::test]
    async fn rejected_tool_offer_can_fall_back_without_exposing_the_gateway_error() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut p = provider("m");
        p.base_url = format!("http://{}", listener.local_addr().unwrap());
        p.http = reqwest::Client::builder().no_proxy().build().unwrap();
        let server = std::thread::spawn(move || {
            for status in [400, 422, 501, 400] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let mut size = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(len) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = len.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; size]).unwrap();
                write!(stream, "HTTP/1.1 {status} Error\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret").unwrap();
            }
        });
        let input = [ChatMessage::user("hai")];
        for _ in 0..3 {
            assert!(matches!(
                p.chat_with_web(&input).await.unwrap(),
                WebDecision::Unsupported
            ));
        }
        let error = p.chat(&input).await.unwrap_err();
        assert!(!error.to_string().contains("secret"));
        server.join().unwrap();
    }

    #[test]
    fn vision_body_builds_data_uri_and_text() {
        let p = provider("qwen/qwen3-vl-plus:free");
        let body = p.vision_body(&VisionRequest {
            system_prompt: "Aturan Changli".into(),
            prompt: "apa ini?".to_string(),
            base64_image: "AAA".to_string(),
            mime_type: "image/jpeg".to_string(),
        });
        assert_eq!(
            body["messages"][0],
            json!({"role":"system", "content":"Aturan Changli"})
        );
        assert_eq!(body["messages"][1]["role"], "user");
        assert_eq!(body["messages"][1]["content"][0]["type"], "image_url");
        assert_eq!(
            body["messages"][1]["content"][0]["image_url"]["url"],
            "data:image/jpeg;base64,AAA"
        );
        assert_eq!(body["messages"][1]["content"][1]["type"], "text");
        assert_eq!(body["messages"][1]["content"][1]["text"], "apa ini?");
    }

    #[test]
    fn vision_body_defaults_empty_prompt() {
        let p = provider("m");
        let body = p.vision_body(&VisionRequest {
            system_prompt: "Aturan Changli".into(),
            prompt: "   ".to_string(),
            base64_image: "A".to_string(),
            mime_type: "image/png".to_string(),
        });
        assert_eq!(
            body["messages"][1]["content"][1]["text"],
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
