//! Локальный прокси между Zed (edit predictions, провайдер
//! `open_ai_compatible_api`) и FIM Completion API DeepSeek.
//!
//! Zed форматирует промпт под выбранный `prompt_format`. Рекомендуемый формат —
//! `sweep`: в нём Zed добавляет в промпт контекст последних действий (недавние
//! правки), поэтому предсказания точнее, а `prompt`/`suffix` приходят отдельными
//! полями, как их и ждёт DeepSeek.
//!
//! Для `deepseek_coder` Zed присылает промпт с FIM-разметкой
//! `<｜fim▁begin｜>prefix<｜fim▁hole｜>suffix<｜fim▁end｜>`. Этот сервер
//! распаковывает такую разметку обратно в `prompt`/`suffix`, отправляет их в
//! `https://api.deepseek.com/beta/completions` и возвращает ответ Zed в
//! формате OpenAI text completion.

use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header},
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";
const DEFAULT_MODEL: &str = "deepseek-flash";
const DEFAULT_BASE_URL: &str = "https://api.deepseek.com/beta";

// Маркеры FIM-формата DeepSeek, которые расставляет Zed при
// `"prompt_format": "deepseek_coder"`.
const FIM_BEGIN: &str = "<｜fim▁begin｜>";
const FIM_HOLE: &str = "<｜fim▁hole｜>";
const FIM_END: &str = "<｜fim▁end｜>";

/// Маркеры других поддерживаемых Zed FIM-форматов. Если они встретились,
/// значит в настройках Zed выбран формат, несовместимый с прокси, и промпт
/// нельзя корректно разобрать.
const OTHER_FIM_MARKERS: &[&str] = &[
    "<fim_prefix>",
    "<|fim_prefix|>",
    "[SUFFIX]",
    "<PRE>",
    "<|code_prefix|>",
];

#[derive(Clone)]
struct Config {
    api_key: Arc<str>,
    base_url: String,
    model: String,
}

#[derive(Clone)]
struct AppState {
    config: Arc<Config>,
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct CompletionRequest {
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    suffix: Option<String>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    stream: Option<bool>,
    #[serde(default)]
    stop: Option<Vec<String>>,
    #[serde(default)]
    model: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let log_filter = match env::var("ZDP_LOG") {
        Ok(value) if !value.trim().is_empty() => {
            EnvFilter::try_new(&value).with_context(|| format!("некорректный ZDP_LOG: {value}"))?
        }
        _ => EnvFilter::new("zed_ds_prediction=info"),
    };

    tracing_subscriber::fmt()
        .with_env_filter(log_filter)
        .with_target(false)
        .with_writer(std::io::stderr)
        .compact()
        .init();

    let api_key = env::var("DEEPSEEK_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .context("не задана переменная окружения DEEPSEEK_API_KEY")?;

    let bind_addr = env::var("ZDP_BIND_ADDR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BIND_ADDR.to_owned());

    let base_url = env::var("ZDP_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());

    let model = env::var("ZDP_MODEL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned());

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .context("не удалось создать HTTP-клиент")?;

    let state = AppState {
        config: Arc::new(Config {
            api_key: api_key.into(),
            base_url,
            model,
        }),
        http,
    };

    let app = Router::new()
        .route("/v1/completions", post(completions))
        .route("/completions", post(completions))
        .route("/", get(health))
        .route("/health", get(health))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .with_context(|| format!("не удалось занять {bind_addr}"))?;

    info!(
        addr = %bind_addr,
        model = %state.config.model,
        upstream = %state.config.base_url,
        "zed deepseek proxy запущен"
    );

    axum::serve(listener, app)
        .await
        .context("сервер остановлен с ошибкой")?;
    Ok(())
}

async fn health() -> &'static str {
    "ok"
}

async fn completions(State(state): State<AppState>, body: Bytes) -> Response {
    match handle_completion(&state, &body).await {
        Ok(response) => response,
        Err(error) => {
            error!("{error:#}");
            error_response(StatusCode::BAD_GATEWAY, &format!("{error:#}"))
        }
    }
}

async fn handle_completion(state: &AppState, body: &[u8]) -> Result<Response> {
    let request: CompletionRequest = serde_json::from_slice(body)
        .context("не удалось разобрать тело запроса как OpenAI completion")?;

    let prompt_kind = if request.prompt.contains(FIM_BEGIN) {
        "deepseek_fim"
    } else if request.prompt.contains("<|file_sep|>") {
        "sweep"
    } else {
        "plain"
    };

    let (prefix, suffix) = split_prompt(&request.prompt, request.suffix.as_deref());
    let (prefix_len, suffix_len) = (prefix.len(), suffix.len());

    let mut upstream_body = json!({
        "model": state.config.model.clone(),
        "prompt": prefix,
    });

    if !suffix.is_empty() {
        upstream_body["suffix"] = Value::String(suffix);
    }
    if let Some(max_tokens) = request.max_tokens {
        upstream_body["max_tokens"] = json!(max_tokens);
    }
    if let Some(temperature) = request.temperature {
        upstream_body["temperature"] = json!(temperature);
    }
    if request.stream == Some(true) {
        upstream_body["stream"] = json!(true);
    }
    // Zed присылает стоп-токены под выбранный prompt_format: для
    // deepseek_coder это FIM-маркеры, для sweep — <|file_sep|> и </s>.
    // Уважаем их; FIM_END добавляем как страховку.
    let mut stop_tokens = request.stop.unwrap_or_default();
    if !stop_tokens.iter().any(|token| token == FIM_END) {
        stop_tokens.push(FIM_END.to_owned());
    }
    upstream_body["stop"] = json!(stop_tokens);

    let url = format!(
        "{}/completions",
        state.config.base_url.trim_end_matches('/')
    );
    let started = Instant::now();

    let upstream_response = state
        .http
        .post(&url)
        .bearer_auth(state.config.api_key.as_ref())
        .json(&upstream_body)
        .send()
        .await
        .with_context(|| format!("не удалось отправить запрос в DeepSeek ({url})"))?;

    let status = upstream_response.status();
    debug!(
        incoming_model = %request.model.as_deref().unwrap_or("-"),
        prompt_kind = prompt_kind,
        prompt_bytes = request.prompt.len(),
        prefix_bytes = prefix_len,
        suffix_bytes = suffix_len,
        stop_tokens = ?upstream_body["stop"],
        upstream_status = status.as_u16(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "запрос проксирован"
    );

    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY));

    if let Some(content_type) = upstream_response.headers().get(header::CONTENT_TYPE) {
        builder = builder.header(header::CONTENT_TYPE, content_type.clone());
    }

    builder
        .body(Body::from_stream(upstream_response.bytes_stream()))
        .context("не удалось собрать ответ")
}

/// Возвращает `(prefix, suffix)`, извлекая их из FIM-промпта DeepSeek.
/// Если промпт не размечен, отдаёт его целиком как prefix.
fn split_prompt(prompt: &str, explicit_suffix: Option<&str>) -> (String, String) {
    if let Some((prefix, suffix)) = parse_deepseek_fim(prompt) {
        return (prefix, suffix);
    }

    if let Some(suffix) = explicit_suffix {
        return (prompt.to_owned(), suffix.to_owned());
    }

    for marker in OTHER_FIM_MARKERS {
        if prompt.contains(*marker) {
            warn!(
                marker = %marker,
                "в промпте найден маркер другого FIM-формата; укажите в Zed \
                 \"prompt_format\": \"sweep\" (или \"deepseek_coder\")"
            );
            break;
        }
    }

    (prompt.to_owned(), String::new())
}

fn parse_deepseek_fim(prompt: &str) -> Option<(String, String)> {
    let begin = prompt.find(FIM_BEGIN)?;
    let prefix_start = begin + FIM_BEGIN.len();

    let hole = prefix_start + prompt[prefix_start..].find(FIM_HOLE)?;
    let suffix_start = hole + FIM_HOLE.len();
    let suffix_end = prompt[suffix_start..]
        .find(FIM_END)
        .map(|offset| suffix_start + offset)
        .unwrap_or(prompt.len());

    Some((
        prompt[prefix_start..hole].to_owned(),
        prompt[suffix_start..suffix_end].to_owned(),
    ))
}

fn error_response(status: StatusCode, message: &str) -> Response {
    let body = json!({
        "error": {
            "message": message,
            "type": "proxy_error",
        }
    });

    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("статический ответ всегда собирается")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_deepseek_fim_prompt() {
        let prompt = format!("{FIM_BEGIN}let x = 1;{FIM_HOLE}let y = 2;{FIM_END}");
        let (prefix, suffix) = split_prompt(&prompt, None);

        assert_eq!(prefix, "let x = 1;");
        assert_eq!(suffix, "let y = 2;");
    }

    #[test]
    fn parses_prompt_without_end_marker() {
        let prompt = format!("{FIM_BEGIN}fn main() {{{FIM_HOLE}}}");
        let (prefix, suffix) = split_prompt(&prompt, None);

        assert_eq!(prefix, "fn main() {");
        assert_eq!(suffix, "}");
    }

    #[test]
    fn passes_through_plain_prompt() {
        let (prefix, suffix) = split_prompt("hello", None);

        assert_eq!(prefix, "hello");
        assert_eq!(suffix, "");
    }

    #[test]
    fn uses_explicit_suffix_when_prompt_is_not_fim() {
        let (prefix, suffix) = split_prompt("hello", Some(" world"));

        assert_eq!(prefix, "hello");
        assert_eq!(suffix, " world");
    }
}
