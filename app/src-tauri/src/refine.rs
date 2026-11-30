use crate::dictionary::{self, Term};
use crate::settings::Settings;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::time::Duration;

/// The refine request's messages. The system prompt is the refine prompt plus, for a dictionary of up to 30 terms,
/// the whole glossary: the same text for every dictation. A larger dictionary sends only the terms the text
/// mentions, at the head of the user message, and the system prompt keeps just the rule. Prompt caching needs a
/// shared prefix of about 1024 tokens (gpt-5.4-mini on OpenRouter, 2026-11-30: with a ~1925-token prefix, 1792 tokens
/// were cached from the second call and the call cost 60–74% less); the default refine prompt with up to 30 terms
/// stays below that, so for now the fixed prefix rarely pays off, it only keeps the door open.
fn messages(raw: &str, settings: &Settings, dict: &[Term]) -> Value {
    let base = non_empty_or(&settings.refine_prompt, crate::config::REFINE_PROMPT);
    let g = dictionary::text_glossary(dict, raw);
    let system = match g.system {
        Some(extra) => format!("{}

{}", base, extra),
        None => base.to_string(),
    };
    let user = match g.user {
        Some(block) => format!("{}

{}", block, raw),
        None => raw.to_string(),
    };
    json!([
        { "role": "system", "content": system },
        { "role": "user", "content": user },
    ])
}

/// The request body. DeepSeek's own API thinks before answering by default (about 110 tokens, ~1.5 s instead of
/// ~0.7 s for a dictation, and it rewrote more: `max tokens` became `max_tokens`), so thinking is turned off there.
fn payload(raw: &str, settings: &Settings, dict: &[Term]) -> Value {
    let model = non_empty_or(&settings.refine_model, crate::config::REFINE_MODEL);
    let mut p = json!({
        "model": model,
        "messages": messages(raw, settings, dict),
        "temperature": 0.2,
        "stream": false,
    });
    if endpoint(settings).contains("api.deepseek.com") {
        p["thinking"] = json!({ "type": "disabled" });
    }
    p
}

pub async fn refine(raw: &str, settings: &Settings, dict: &[Term]) -> Result<String> {
    let api_key = refine_api_key(settings)?;
    let endpoint = endpoint(settings);
    let payload = payload(raw, settings, dict);

    let resp = crate::net::client(settings)?
        .post(&endpoint)
        .timeout(Duration::from_secs(30))
        .bearer_auth(&api_key)
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "refine request failed status={} body={}",
            status,
            body.chars().take(400).collect::<String>()
        ));
    }
    let data: Value = serde_json::from_str(&body)
        .map_err(|e| anyhow!("invalid refine response: {}; body={}", e, body.chars().take(400).collect::<String>()))?;
    let text = data
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if data.get("choices").and_then(|c| c.get(0)).and_then(|c| c.get("finish_reason")).and_then(Value::as_str)
        == Some("length")
    {
        // the caller falls back to the raw transcript, which is complete
        return Err(anyhow!("refine output hit the token limit"));
    }
    if text.is_empty() {
        return Err(anyhow!("empty refine result"));
    }
    Ok(strip_wrapping_fences(&text))
}

pub fn endpoint(settings: &Settings) -> String {
    let base = non_empty_or(&settings.refine_base_url, crate::config::REFINE_BASE_URL);
    format!("{}/chat/completions", base.trim_end_matches('/'))
}

fn refine_api_key(settings: &Settings) -> Result<String> {
    let key = settings.refine_api_key.trim();
    if !key.is_empty() {
        return Ok(key.to_string());
    }
    for var in ["DEEPSEEK_API_KEY", "AIHUBMIX_API_KEY", "OPENAI_API_KEY"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.trim();
            if !v.is_empty() {
                return Ok(v.to_string());
            }
        }
    }
    Err(anyhow!("refine API key is empty (set settings.refine_api_key or DEEPSEEK_API_KEY)"))
}

pub fn has_credential(settings: &Settings) -> bool {
    if !settings.refine_api_key.trim().is_empty() {
        return true;
    }
    for var in ["DEEPSEEK_API_KEY", "AIHUBMIX_API_KEY", "OPENAI_API_KEY"] {
        if std::env::var(var).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            return true;
        }
    }
    false
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let value = value.trim();
    if value.is_empty() {
        fallback
    } else {
        value
    }
}

/// Some models occasionally wrap output in ```...``` even when told not to.
/// Strip a single outer code fence if it spans the whole output.
fn strip_wrapping_fences(text: &str) -> String {
    let trimmed = text.trim();
    if !trimmed.starts_with("```") {
        return trimmed.to_string();
    }
    let after_open = match trimmed.find('\n') {
        Some(i) => &trimmed[i + 1..],
        None => return trimmed.to_string(),
    };
    let Some(end) = after_open.rfind("```") else {
        return trimmed.to_string();
    };
    after_open[..end].trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_dictionary_extends_the_system_prompt_and_leaves_the_text_alone() {
        let mut s = Settings::default();
        s.refine_prompt = "校对。".into();
        let d = crate::dictionary::parse("SQLite = circle light");
        let m = messages("这个 circle light 锁住了", &s, &d);
        assert_eq!(m[0]["content"], "校对。\n\n术语表：下面的词按这里的写法输出，即使语音识别听成了别的写法。\n- SQLite（可能被听成：circle light）");
        assert_eq!(m[1]["content"], "这个 circle light 锁住了");
        let plain = messages("文本", &s, &[]);
        assert_eq!(plain[0]["content"], "校对。");
        assert_eq!(plain[1]["content"], "文本");
    }

    #[test]
    fn deepseek_gets_thinking_turned_off_and_others_do_not() {
        let mut s = Settings::default();
        assert_eq!(payload("x", &s, &[])["thinking"]["type"], "disabled");
        assert_eq!(payload("x", &s, &[])["model"], "deepseek-flash");
        s.refine_base_url = "https://openrouter.ai/api/v1".into();
        s.refine_model = "openai/gpt-5.4-mini".into();
        assert!(payload("x", &s, &[]).get("thinking").is_none());
    }

    #[test]
    fn large_dictionary_keeps_the_system_prompt_fixed() {
        let mut s = Settings::default();
        s.refine_prompt = "校对。".into();
        let text: String = (0..40).map(|i| format!("Term{i}\n")).collect::<String>() + "SQLite = circle light\n";
        let d = crate::dictionary::parse(&text);
        let a = messages("这个 circle light 锁住了", &s, &d);
        let b = messages("别的话", &s, &d);
        assert_eq!(a[0]["content"], b[0]["content"]);
        assert_eq!(a[1]["content"], "<glossary>\n- SQLite（可能被听成：circle light）\n</glossary>\n\n这个 circle light 锁住了");
        assert_eq!(b[1]["content"], "别的话");
    }
}
