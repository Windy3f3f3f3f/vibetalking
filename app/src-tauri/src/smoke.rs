//! Live smoke test of the transcription pipeline on a real machine (ignored by default; it calls paid APIs).
//!
//! It reads the app's own settings.json (keys, dictionary, proxy), sends each WAV in `V2T_SMOKE_WAVS` through
//! `transcribe` + `apply_aliases` for every backend in `V2T_SMOKE_PROVIDERS`, and prints what the app would paste.
//! Network goes the way the app's goes (shared client, system proxy on macOS).
//!
//! ```bash
//! V2T_SMOKE_WAVS=/path/to/wavs V2T_SMOKE_PROVIDERS=qwen35_omni_flash,audio_llm \
//!   cargo test --lib smoke -- --ignored --nocapture
//! ```
//!
//! Optional: `V2T_SMOKE_DICT` (a dictionary text file used instead of the settings' one), `V2T_SMOKE_SETTINGS`
//! (another settings.json), `OPENROUTER_API_KEY` / `DASHSCOPE_API_KEY` (used when the settings have no key).

use crate::{dictionary, settings::Settings, transcribe};
use std::time::Instant;

#[test]
#[ignore]
fn smoke() {
    let path = std::env::var("V2T_SMOKE_SETTINGS").map(std::path::PathBuf::from).unwrap_or_else(|_| {
        dirs::data_dir().expect("data dir").join("com.vibetalk.dictation").join("settings.json")
    });
    let mut settings: Settings = match std::fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(&s).expect("settings.json parses"),
        Err(_) => Settings::default(),
    };
    crate::settings::migrate(&mut settings);
    if let Ok(p) = std::env::var("V2T_SMOKE_DICT") {
        // an empty value runs without a dictionary (to compare)
        settings.dictionary = if p.is_empty() { String::new() } else { std::fs::read_to_string(p).expect("dictionary file") };
    }
    let dict = dictionary::parse(&settings.dictionary);
    let dir = std::env::var("V2T_SMOKE_WAVS").expect("set V2T_SMOKE_WAVS to a directory of .wav files");
    let mut wavs: Vec<_> = std::fs::read_dir(&dir)
        .expect("wav dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "wav").unwrap_or(false))
        .collect();
    wavs.sort();
    let providers = std::env::var("V2T_SMOKE_PROVIDERS").unwrap_or_else(|_| settings.transcribe_provider.clone());
    println!("settings: {} | dictionary: {} terms | proxy: {:?}", path.display(), dict.len(), settings.proxy_url);
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let mut failures = 0;
    for provider in providers.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let mut s = settings.clone();
        s.transcribe_provider = provider.to_string();
        for wav in &wavs {
            let bytes = std::fs::read(wav).expect("wav");
            let t = Instant::now();
            let res = rt.block_on(transcribe::transcribe(&bytes, &s, &dict));
            let secs = t.elapsed().as_secs_f32();
            let name = wav.file_name().unwrap().to_string_lossy();
            match res {
                Ok(raw) => {
                    let out = dictionary::apply_aliases(&raw, &dict);
                    println!("[{provider}] {name} {secs:.2}s\n  raw:   {raw}\n  final: {out}");
                }
                Err(e) => {
                    failures += 1;
                    println!("[{provider}] {name} {secs:.2}s ERROR {e}");
                }
            }
        }
    }
    assert_eq!(failures, 0, "{failures} calls failed");
}
