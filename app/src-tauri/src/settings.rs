use anyhow::{anyhow, Result};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub app_id: String,
    pub access_token: String,
    pub resource_id: String,
    pub language: String,
    pub transcribe_provider: String,
    pub dashscope_api_key: String,
    pub dashscope_base_url: String,
    pub qwen_asr_model: String,
    pub qwen_asr_language: String,
    pub omni_prompt: String,
    pub refine_enabled: bool,
    pub refine_api_key: String,
    pub refine_base_url: String,
    pub refine_model: String,
    pub refine_prompt: String,
    /// Personal dictionary, one term per line, `term = alias, alias` (dictionary.rs).
    pub dictionary: String,
    /// HTTP proxy for every request, e.g. http://127.0.0.1:7890; empty = environment / system proxy.
    pub proxy_url: String,
    pub audio_llm_base_url: String,
    pub audio_llm_api_key: String,
    pub audio_llm_model: String,
    /// Review box: after Enter, also paste into the app that had focus (default: copy only).
    pub review_auto_paste: bool,
    /// Keep every dictation (audio + texts) in `corpus/` as local training data. Off by default.
    pub corpus_enabled: bool,
    /// While recording, show an animated pill at the text caret (indicator.rs). On by default.
    pub show_indicator: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            app_id: crate::config::APP_ID.into(),
            access_token: crate::config::ACCESS_TOKEN.into(),
            resource_id: crate::config::RESOURCE_ID.into(),
            language: crate::config::LANGUAGE.into(),
            transcribe_provider: crate::config::TRANSCRIBE_PROVIDER.into(),
            dashscope_api_key: String::new(),
            dashscope_base_url: crate::config::DASHSCOPE_BASE_URL.into(),
            qwen_asr_model: crate::config::QWEN_ASR_MODEL.into(),
            qwen_asr_language: String::new(),
            omni_prompt: crate::config::OMNI_PROMPT.into(),
            refine_enabled: true,
            refine_api_key: String::new(),
            refine_base_url: crate::config::REFINE_BASE_URL.into(),
            refine_model: crate::config::REFINE_MODEL.into(),
            refine_prompt: crate::config::REFINE_PROMPT.into(),
            dictionary: crate::config::DEFAULT_DICTIONARY.into(),
            proxy_url: String::new(),
            audio_llm_base_url: crate::config::AUDIO_LLM_BASE_URL.into(),
            audio_llm_api_key: String::new(),
            audio_llm_model: crate::config::AUDIO_LLM_MODEL.into(),
            review_auto_paste: false,
            corpus_enabled: false,
            show_indicator: true,
        }
    }
}

/// Fix stored settings that stopped working. settings.json stores every field, so a default that went bad has to
/// be replaced on load; only on the default DashScope endpoint, where the old Qwen ASR snapshot is known to answer
/// 404 (a custom gateway may still serve it).
pub fn migrate(inner: &mut Settings) {
    let default_endpoint = {
        let b = inner.dashscope_base_url.trim().trim_end_matches('/');
        b.is_empty() || b == crate::config::DASHSCOPE_BASE_URL
    };
    if default_endpoint && crate::config::DEAD_QWEN_ASR_MODELS.contains(&inner.qwen_asr_model.trim()) {
        log::warn!("replacing dead Qwen ASR model {} with {}", inner.qwen_asr_model, crate::config::QWEN_ASR_MODEL);
        inner.qwen_asr_model = crate::config::QWEN_ASR_MODEL.into();
    }
}

pub struct SettingsStore {
    path: PathBuf,
    inner: RwLock<Settings>,
}

impl SettingsStore {
    pub fn load() -> Result<Self> {
        let dir = dirs::data_dir()
            .ok_or_else(|| anyhow!("no data dir"))?
            .join("com.vibetalk.dictation");
        fs::create_dir_all(&dir)?;
        let path = dir.join("settings.json");
        let mut inner: Settings = if path.exists() {
            serde_json::from_str(&fs::read_to_string(&path)?).unwrap_or_default()
        } else {
            Settings::default()
        };
        migrate(&mut inner);
        Ok(Self {
            path,
            inner: RwLock::new(inner),
        })
    }

    pub fn dictionary(&self) -> Vec<crate::dictionary::Term> {
        crate::dictionary::parse(&self.inner.read().dictionary)
    }

    pub fn data_dir(&self) -> std::path::PathBuf {
        self.path.parent().map(|p| p.to_path_buf()).unwrap_or_default()
    }

    pub fn get(&self) -> Settings {
        self.inner.read().clone()
    }

    pub fn save(&self, new: Settings) -> Result<()> {
        {
            let mut w = self.inner.write();
            *w = new;
        }
        let data = self.inner.read().clone();
        fs::write(&self.path, serde_json::to_string_pretty(&data)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_replaces_the_dead_model_only_on_the_default_endpoint() {
        let mut s = Settings { qwen_asr_model: "qwen3-asr-flash-2026-02-10".into(), ..Settings::default() };
        migrate(&mut s);
        assert_eq!(s.qwen_asr_model, "qwen3-asr-flash");
        let mut c = Settings {
            qwen_asr_model: "qwen3-asr-flash-2026-02-10".into(),
            dashscope_base_url: "https://my-gateway.example.com/v1".into(),
            ..Settings::default()
        };
        migrate(&mut c);
        assert_eq!(c.qwen_asr_model, "qwen3-asr-flash-2026-02-10");
    }
}
