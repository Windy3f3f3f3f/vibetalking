//! Local dictation corpus (settings.corpus_enabled, off by default): every take's audio and texts, and every
//! correction of them, appended to `<data dir>/corpus/index.jsonl` with the audio in `corpus/audio/`.
//!
//! It is the user's own training data: it never leaves the machine. The schema is one JSON object per line, so a
//! script (or `jq`) can read it as it grows: `take` (what was said and transcribed), `edit` (a later correction),
//! `audio` (where the recording of a take is). Audio is pruned oldest-first above [`AUDIO_BUDGET`]; the text stays.

use anyhow::{Context, Result};
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Audio kept in total before the oldest files are removed (the recordings, not the text).
pub const AUDIO_BUDGET: u64 = 2 << 30;

pub struct Take<'a> {
    pub id: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub refine: bool,
    pub duration_ms: u64,
    pub asr_ms: u64,
    pub refine_ms: u64,
    pub raw: &'a str,
    pub applied: &'a str,
    pub final_text: &'a str,
}

/// The model behind a transcription, as the corpus records it (the provider decides which setting names it).
pub fn model_label(settings: &crate::settings::Settings) -> String {
    match settings.transcribe_provider.as_str() {
        "qwen35_omni_flash" => "qwen3.5-omni-flash".into(),
        "qwen35_omni_plus" => "qwen3.5-omni-plus".into(),
        "qwen3_asr_flash" => settings.qwen_asr_model.clone(),
        crate::transcribe::PROVIDER_AUDIO_LLM => settings.audio_llm_model.clone(),
        _ => "volc-openspeech".into(),
    }
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("corpus")
}

fn append(root: &Path, value: serde_json::Value) -> Result<()> {
    fs::create_dir_all(root.join("audio"))?;
    let line = serde_json::to_string(&value)? + "\n";
    let mut f = OpenOptions::new().create(true).append(true).open(root.join("index.jsonl"))?;
    f.write_all(line.as_bytes())?;
    Ok(())
}

/// Record one dictation; with `audio`, also store the WAV. Returns the audio path, if stored.
pub fn save_take(root: &Path, take: &Take, audio: Option<&[u8]>) -> Result<Option<PathBuf>> {
    let ts = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    append(root, json!({
        "v": 1, "kind": "take", "id": take.id, "ts": ts, "provider": take.provider, "model": take.model,
        "refine": take.refine, "duration_ms": take.duration_ms, "asr_ms": take.asr_ms,
        "refine_ms": take.refine_ms, "raw": take.raw, "applied": take.applied, "final": take.final_text,
    }))?;
    let Some(wav) = audio else { return Ok(None) };
    let path = root.join("audio").join(format!("{}.wav", take.id));
    fs::write(&path, wav).with_context(|| format!("write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    let sha = sha256(wav);
    append(root, json!({ "v": 1, "kind": "audio", "id": take.id, "ts": ts,
                         "file": format!("audio/{}.wav", take.id), "sha256": sha }))?;
    prune_audio(root, AUDIO_BUDGET)?;
    Ok(Some(path))
}

/// A correction of an earlier take: review box, or the history's ✎.
pub fn save_edit(root: &Path, id: &str, from: &str, to: &str, source: &str) -> Result<()> {
    append(root, json!({
        "v": 1, "kind": "edit", "id": id, "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "from": from, "to": to, "source": source,
    }))
}

/// Remove the oldest audio files until the directory holds at most `budget` bytes.
pub fn prune_audio(root: &Path, budget: u64) -> Result<()> {
    let dir = root.join("audio");
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let Ok(rd) = fs::read_dir(&dir) else { return Ok(()) };
    let mut total = 0u64;
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        total += m.len();
        files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()));
    }
    if total <= budget {
        return Ok(());
    }
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= budget {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    // small dependency-free SHA-256 (FIPS 180-4), only used to name the content of audio files
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = bytes.to_vec();
    let bits = (bytes.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) = (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (dst, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *dst = dst.wrapping_add(v);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take<'a>(id: &'a str) -> Take<'a> {
        Take { id, provider: "qwen35_omni_flash", model: "qwen3.5-omni-flash", refine: true, duration_ms: 2500,
               asr_ms: 1100, refine_ms: 800, raw: "李木，那边的卡", applied: "李沐，那边的卡", final_text: "李沐，那边的卡" }
    }

    fn lines(root: &Path) -> Vec<serde_json::Value> {
        fs::read_to_string(root.join("index.jsonl")).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_take_and_an_edit_are_appended() {
        let root = std::env::temp_dir().join(format!("v2t-corpus-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let audio = save_take(&root, &take("t1"), Some(b"RIFF....")).unwrap().unwrap();
        assert_eq!(audio.file_name().unwrap(), "t1.wav");
        assert_eq!(sha256(b"RIFF...."), lines(&root)[1]["sha256"]);
        save_take(&root, &take("t2"), None).unwrap();
        save_edit(&root, "t1", "李沐，那边的卡", "李沐，那边的空卡", "review").unwrap();
        let l = lines(&root);
        assert_eq!(l.len(), 4);
        assert_eq!((l[0]["kind"].as_str(), l[0]["final"].as_str(), l[0]["provider"].as_str()),
                   (Some("take"), Some("李沐，那边的卡"), Some("qwen35_omni_flash")));
        assert_eq!((l[1]["kind"].as_str(), l[1]["file"].as_str()), (Some("audio"), Some("audio/t1.wav")));
        assert_eq!(l[2]["kind"], "take");
        assert!(l[2].get("file").is_none());
        assert_eq!((l[3]["kind"].as_str(), l[3]["source"].as_str()), (Some("edit"), Some("review")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn audio_is_pruned_oldest_first() {
        let root = std::env::temp_dir().join(format!("v2t-corpus-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            save_take(&root, &take(id), Some(&vec![i as u8; 100])).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20)); // distinct mtimes
        }
        prune_audio(&root, 150).unwrap();
        let left: Vec<String> = fs::read_dir(root.join("audio")).unwrap()
            .flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with('c'), "{left:?}");
        assert_eq!(lines(&root).iter().filter(|l| l["kind"] == "take").count(), 3); // the text stays
        let _ = fs::remove_dir_all(&root);
    }
}
