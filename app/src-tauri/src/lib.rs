mod config;
mod corpus;
mod dictionary;
mod history;
mod hotkey;
mod indicator;
mod inject;
mod net;
mod recorder;
mod refine;
mod settings;
#[cfg(test)]
mod smoke;
mod transcribe;

use chrono::Utc;
use history::{HistoryItem, HistoryStore};
use hotkey::HotkeyEvent;
use recorder::Recorder;
use settings::{Settings, SettingsStore};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::mpsc;

/// What the review box is showing: the history item it will correct and the text it was filled with.
struct ReviewPending {
    id: String,
    text: String,
    auto_paste: bool,
}

struct AppState {
    history: Arc<HistoryStore>,
    settings: Arc<SettingsStore>,
    review: Arc<parking_lot::Mutex<Option<ReviewPending>>>,
}

#[tauri::command]
fn list_history(state: tauri::State<'_, AppState>) -> Vec<HistoryItem> {
    state.history.list()
}

#[tauri::command]
fn copy_history_item(id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let item = state
        .history
        .get(&id)
        .ok_or_else(|| "item not found".to_string())?;
    if item.error.is_some() || item.text.is_empty() {
        return Err("item is empty".to_string());
    }
    inject::copy_text(&item.text).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_history_item(id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.history.delete(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.history.clear().map_err(|e| e.to_string())
}

/// Save the user's correction of a history item and return the dictionary entries it suggests (each replaced
/// stretch: the corrected spelling, with the recognised one as its alias). What the dictionary already says is left
/// out; a term it has with another spelling stays, since adding it updates the spelling.
#[tauri::command]
fn correct_history_item(
    id: String,
    text: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<dictionary::Suggestion>, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("text is empty".to_string());
    }
    let before = state.history.correct(&id, &text).map_err(|e| e.to_string())?;
    let known = state.settings.dictionary();
    let fresh = dictionary::suggest_from_correction(&before, &text)
        .into_iter()
        .filter_map(|mut t| {
            match known.iter().find(|k| k.term.to_lowercase() == t.term.to_lowercase()) {
                Some(k) => {
                    t.aliases.retain(|a| !k.aliases.iter().any(|x| x.to_lowercase() == a.to_lowercase()));
                    (k.term != t.term || !t.aliases.is_empty()).then_some(t)
                }
                None => Some(t),
            }
        })
        .collect();
    Ok(fresh)
}

/// Merge entries into the dictionary (cleaned: what the text format cannot hold is dropped) and save; tells an
/// open settings window, and returns the new dictionary text.
#[tauri::command]
fn add_dictionary_terms(
    terms: Vec<dictionary::Term>,
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let mut s = state.settings.get();
    s.dictionary = dictionary::merge_into(&s.dictionary, &dictionary::sanitize(&terms));
    let text = s.dictionary.clone();
    state.settings.save(s).map_err(|e| e.to_string())?;
    let _ = app.emit("settings-updated", ());
    Ok(text)
}

/// The review box asks for what to show once its page has loaded.
#[tauri::command]
fn review_ready(state: tauri::State<'_, AppState>) -> serde_json::Value {
    match state.review.lock().as_ref() {
        Some(p) => serde_json::json!({ "id": p.id, "text": p.text, "auto_paste": p.auto_paste }),
        None => serde_json::Value::Null,
    }
}

/// Open the review box on a history item (the popover's 审阅 button).
#[tauri::command]
fn review_item(id: String, state: tauri::State<'_, AppState>, app: AppHandle) -> Result<(), String> {
    let item = state.history.get(&id).ok_or("item not found")?;
    let s = state.settings.get();
    show_review(&app, &state.review, ReviewPending { id, text: item.text, auto_paste: s.review_auto_paste });
    Ok(())
}

/// Enter in the review box: copy the text, record what changed, close. With `review_auto_paste`, paste it too.
#[tauri::command]
async fn review_confirm(id: String, text: String, app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let pending = state.review.lock().take();
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("text is empty".to_string());
    }
    let before = state.history.get(&id).map(|i| i.text).unwrap_or_default();
    if text != before {
        state.history.correct(&id, &text).map_err(|e| e.to_string())?;
        if state.settings.get().corpus_enabled {
            let _ = corpus::save_edit(&corpus::dir(&state.settings.data_dir()), &id, &before, &text, "review");
        }
    }
    inject::copy_text(&text).map_err(|e| e.to_string())?;
    if let Some(w) = app.get_webview_window("review") {
        let _ = w.hide();
    }
    let _ = app.emit("history-updated", ());
    if pending.map(|p| p.auto_paste).unwrap_or(false) {
        // the box has the focus; give the previous app a moment to take it back before pasting
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Err(e) = inject::paste_text(&text) {
                log::error!("auto-paste after review failed: {}", e);
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn review_cancel(app: AppHandle, state: tauri::State<'_, AppState>) {
    let _ = state.review.lock().take();
    if let Some(w) = app.get_webview_window("review") {
        let _ = w.hide();
    }
}

/// Show the review box, building it the first time; the page picks the text up with `review_ready`.
fn show_review(app: &AppHandle, review: &parking_lot::Mutex<Option<ReviewPending>>, pending: ReviewPending) {
    *review.lock() = Some(pending);
    if let Some(w) = app.get_webview_window("review") {
        place_review(app);
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit_to("review", "review-open", ());
        activate(app);
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "review", WebviewUrl::App("review.html".into()))
        .title("VibeTalking")
        .inner_size(640.0, 220.0)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .build();
    place_review(app);
}

/// Put the review box near the bottom of the active screen, horizontally centred, high enough not to sit on the
/// Dock. Re-run on every open, so a screen change or a different display is followed.
fn place_review(app: &AppHandle) {
    let Some(w) = app.get_webview_window("review") else { return };
    let Ok(Some(m)) = w.current_monitor().or_else(|_| w.primary_monitor()) else { return };
    let scale = m.scale_factor();
    let size = m.size();
    let origin = m.position();
    let w_px = 640.0 * scale;
    let h_px = 220.0 * scale;
    let margin_px = 96.0 * scale;
    let x = origin.x as f64 + (size.width as f64 - w_px) / 2.0;
    let y = origin.y as f64 + size.height as f64 - h_px - margin_px;
    let _ = w.set_position(PhysicalPosition::new(x.max(0.0), y.max(0.0)));
}

/// Make the app the active application so the review box can take typing (it is an accessory app with no Dock
/// icon, so showing a window alone does not activate it).
#[cfg(target_os = "macos")]
fn activate(app: &AppHandle) {
    let app = app.clone();
    let _ = app.run_on_main_thread(move || {
        use objc2_app_kit::NSApplication;
        use objc2_foundation::MainThreadMarker;
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).activate();
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn activate(_: &AppHandle) {}

/// `text` with the built-in developer dictionary merged in (terms already there keep their line and order).
#[tauri::command]
fn with_builtin_dictionary(text: String) -> String {
    dictionary::merge_into(&text, &dictionary::parse(config::DEFAULT_DICTIONARY))
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, AppState>) -> Settings {
    state.settings.get()
}

/// Save the settings page. `base_dictionary` is the dictionary text the page loaded: terms added from the history
/// since then are merged in rather than overwritten. Returns the dictionary text that was stored.
#[tauri::command]
fn save_settings(
    mut new: Settings,
    base_dictionary: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    net::validate_proxy(&new.proxy_url).map_err(|e| e.to_string())?;
    if let Some(base) = base_dictionary {
        new.dictionary = dictionary::merge_concurrent(&base, &new.dictionary, &state.settings.get().dictionary);
    }
    let text = new.dictionary.clone();
    state.settings.save(new).map_err(|e| e.to_string())?;
    Ok(text)
}

#[tauri::command]
fn get_meta(state: tauri::State<'_, AppState>) -> serde_json::Value {
    let s = state.settings.get();
    serde_json::json!({
        "hotkey": config::HOTKEY_LABEL,
        "platform": std::env::consts::OS,
        "accessibility_ok": hotkey::check_accessibility_trusted(false),
        "settings": s,
        "defaults": {
            "refine_prompt": config::REFINE_PROMPT,
            "refine_model": config::REFINE_MODEL,
            "refine_base_url": config::REFINE_BASE_URL,
            "audio_llm_base_url": config::AUDIO_LLM_BASE_URL,
            "audio_llm_model": config::AUDIO_LLM_MODEL,
        },
    })
}

#[tauri::command]
fn request_accessibility() -> bool {
    hotkey::check_accessibility_trusted(true)
}

#[tauri::command]
fn open_settings_window(app: AppHandle) {
    open_settings(&app);
}

#[tauri::command]
fn hide_popover(app: AppHandle) {
    if let Some(w) = app.get_webview_window("popover") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let history = Arc::new(HistoryStore::load().expect("history store init"));
    let settings = Arc::new(SettingsStore::load().expect("settings store init"));
    let review = Arc::new(parking_lot::Mutex::new(None));
    let (tx, rx) = mpsc::unbounded_channel::<HotkeyEvent>();
    let mut rx_opt = Some(rx);

    tauri::Builder::default()
        .manage(AppState {
            history: history.clone(),
            settings: settings.clone(),
            review: review.clone(),
        })
        .invoke_handler(tauri::generate_handler![
            list_history,
            copy_history_item,
            delete_history_item,
            clear_history,
            correct_history_item,
            add_dictionary_terms,
            with_builtin_dictionary,
            review_ready,
            review_item,
            review_confirm,
            review_cancel,
            get_settings,
            save_settings,
            get_meta,
            request_accessibility,
            open_settings_window,
            hide_popover,
            quit_app,
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            set_accessory_activation_policy();

            build_popover_window(app.handle())?;
            indicator::build(app.handle())?;

            // Right-click menu fallback
            let settings_item =
                MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 Voice2Text", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&settings_item, &quit_item])?;

            let icon = make_tray_icon(false);
            TrayIconBuilder::with_id("main")
                .icon(icon)
                .icon_as_template(true)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, ev| match ev.id.as_ref() {
                    "quit" => app.exit(0),
                    "settings" => open_settings(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    log::info!("tray event: {:?}", event);
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        rect,
                        ..
                    } = event
                    {
                        let app = tray.app_handle().clone();
                        let scale = tray
                            .app_handle()
                            .get_webview_window("popover")
                            .and_then(|w| w.scale_factor().ok())
                            .unwrap_or(1.0);
                        let pos = rect.position.to_physical::<f64>(scale);
                        let sz = rect.size.to_physical::<f64>(scale);
                        toggle_popover(&app, pos.x, pos.y, sz.width, scale);
                    }
                })
                .build(app)?;

            if let Some(rx) = rx_opt.take() {
                spawn_event_loop(app.handle().clone(), history.clone(), settings.clone(), review.clone(), rx);
            }
            hotkey::spawn_listener(tx.clone());

            #[cfg(target_os = "macos")]
            if !hotkey::check_accessibility_trusted(false) {
                let _ = hotkey::check_accessibility_trusted(true);
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("tauri run");
}

const POPOVER_W: f64 = 360.0;
const POPOVER_H: f64 = 480.0;

fn build_popover_window(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window("popover").is_some() {
        return Ok(());
    }
    let _w = WebviewWindowBuilder::new(app, "popover", WebviewUrl::App("popover.html".into()))
        .title("VibeTalking")
        .inner_size(POPOVER_W, POPOVER_H)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .shadow(true)
        .build()?;
    Ok(())
}

fn toggle_popover(app: &AppHandle, tray_px: f64, tray_py: f64, tray_pw: f64, scale: f64) {
    let Some(w) = app.get_webview_window("popover") else {
        log::warn!("popover window missing");
        return;
    };
    let visible = w.is_visible().unwrap_or(false);
    log::info!(
        "toggle_popover: visible={} tray_physical=({},{},w={}) scale={}",
        visible, tray_px, tray_py, tray_pw, scale
    );
    if visible {
        let _ = w.hide();
        return;
    }
    let pop_pw = POPOVER_W * scale;
    let px = tray_px + tray_pw / 2.0 - pop_pw / 2.0;
    let py = tray_py + tray_pw.max(60.0); // below the tray icon in physical px
    let _ = w.set_size(LogicalSize::new(POPOVER_W, POPOVER_H));
    let _ = w.set_position(PhysicalPosition::new(px, py));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit("popover-opened", ());
}

fn spawn_event_loop(
    app: AppHandle,
    history: Arc<HistoryStore>,
    settings: Arc<SettingsStore>,
    review: Arc<parking_lot::Mutex<Option<ReviewPending>>>,
    mut rx: mpsc::UnboundedReceiver<HotkeyEvent>,
) {
    std::thread::spawn(move || {
        let recorder = Recorder::new();
        let mut review_mode = false;
        while let Some(ev) = rx.blocking_recv() {
            match ev {
                HotkeyEvent::Pressed { review: r } => {
                    review_mode = r;
                    log::info!("hotkey pressed (review: {})", r);
                    // open the connections while the user speaks; the request after release reuses them
                    tauri::async_runtime::spawn(net::warm(settings.get()));
                    set_tray_state(&app, true);
                    let _ = app.emit("recording-state", true);
                    if let Err(e) = recorder.start() {
                        log::error!("start recording failed: {}", e);
                        set_tray_state(&app, false);
                        let _ = app.emit("recording-state", false);
                        indicator::hide(&app);
                        add_error_history(
                            &history,
                            &app,
                            0,
                            format!("start recording failed: {}", e),
                        );
                        continue;
                    }
                    // after the recorder started: finding the caret must not delay the first words
                    if settings.get().show_indicator {
                        indicator::show_recording(&app);
                    }
                }
                HotkeyEvent::Released => {
                    log::info!("hotkey released");
                    if !recorder.is_running() {
                        continue;
                    }
                    set_tray_state(&app, false);
                    let _ = app.emit("recording-state", false);
                    let (wav, duration_ms) = match recorder.stop() {
                        Ok(v) => v,
                        Err(e) => {
                            log::error!("stop: {}", e);
                            indicator::hide(&app);
                            add_error_history(
                                &history,
                                &app,
                                0,
                                format!("stop recording failed: {}", e),
                            );
                            continue;
                        }
                    };
                    if wav.len() < 4_000 {
                        log::warn!("recording too short ({} bytes), skipping", wav.len());
                        indicator::hide(&app);
                        continue;
                    }
                    if recorder::is_silent(&wav, 300) {
                        log::warn!("recording is silent; microphone permission?");
                        indicator::hide(&app);
                        add_error_history(&history, &app, duration_ms,
                            "没有录到声音。检查「系统设置 → 隐私与安全性 → 麦克风」里 VibeTalking 是否被允许。".into());
                        continue;
                    }
                    let hist = history.clone();
                    let app_h = app.clone();
                    let review = review.clone();
                    let data_dir = settings.data_dir();
                    let snap = settings.get();
                    let dict = dictionary::parse(&snap.dictionary);
                    indicator::show_processing(&app);
                    tauri::async_runtime::spawn(async move {
                        let _ = app_h.emit("processing-state", true);
                        let t0 = Instant::now();
                        match transcribe::transcribe(&wav, &snap, &dict).await {
                            Ok(model_raw) => {
                                log::info!("transcribed {} chars", model_raw.chars().count());
                                let asr_ms = t0.elapsed().as_millis() as u64;
                                // the dictionary's aliases are replaced after recognition and again after refine
                                let raw = dictionary::apply_aliases(&model_raw, &dict);
                                let applied = raw.clone();
                                let mut refine_ms = 0u64;
                                let (final_text, raw_text, refine_error) =
                                    if snap.refine_enabled && refine::has_credential(&snap) {
                                        let t_refine = Instant::now();
                                        let out = refine::refine(&raw, &snap, &dict).await;
                                        refine_ms = t_refine.elapsed().as_millis() as u64;
                                        match out {
                                            Ok(refined) => {
                                                let refined = dictionary::apply_aliases(&refined, &dict);
                                                log::info!(
                                                    "refined {} → {} chars",
                                                    raw.chars().count(),
                                                    refined.chars().count()
                                                );
                                                (refined, Some(raw), None)
                                            }
                                            Err(e) => {
                                                log::error!("refine failed, falling back to raw: {}", e);
                                                (raw, None, Some(e.to_string()))
                                            }
                                        }
                                    } else {
                                        (raw, None, None)
                                    };
                                let id = uuid::Uuid::new_v4().to_string();
                                if snap.corpus_enabled {
                                    let take = corpus::Take {
                                        id: &id,
                                        provider: &snap.transcribe_provider,
                                        model: &corpus::model_label(&snap),
                                        refine: refine_ms > 0,
                                        duration_ms,
                                        asr_ms,
                                        refine_ms,
                                        raw: &model_raw,
                                        applied: &applied,
                                        final_text: &final_text,
                                    };
                                    if let Err(e) = corpus::save_take(&corpus::dir(&data_dir), &take, Some(&wav)) {
                                        log::error!("corpus write failed: {}", e);
                                    }
                                }
                                indicator::hide(&app_h);
                                if review_mode {
                                    // the box shows the text; Enter copies it (and pastes, if configured)
                                    show_review(&app_h, &review, ReviewPending {
                                        id: id.clone(),
                                        text: final_text.clone(),
                                        auto_paste: snap.review_auto_paste,
                                    });
                                } else if let Err(e) = inject::paste_text(&final_text) {
                                    log::error!("paste failed: {}", e);
                                }
                                let _ = hist.add(HistoryItem {
                                    id,
                                    timestamp: Utc::now(),
                                    text: final_text,
                                    duration_ms,
                                    error: None,
                                    raw_text,
                                    refine_error,
                                    corrected_from: None,
                                });
                                let _ = app_h.emit("history-updated", ());
                            }
                            Err(e) => {
                                log::error!("transcribe failed: {}", e);
                                let _ = hist.add(HistoryItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    timestamp: Utc::now(),
                                    text: String::new(),
                                    duration_ms,
                                    error: Some(e.to_string()),
                                    raw_text: None,
                                    refine_error: None,
                                    corrected_from: None,
                                });
                                let _ = app_h.emit("history-updated", ());
                            }
                        }
                        indicator::hide(&app_h);
                        let _ = app_h.emit("processing-state", false);
                    });
                }
            }
        }
    });
}

fn add_error_history(history: &HistoryStore, app: &AppHandle, duration_ms: u64, error: String) {
    let _ = history.add(HistoryItem {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        text: String::new(),
        duration_ms,
        error: Some(error),
        raw_text: None,
        refine_error: None,
        corrected_from: None,
    });
    let _ = app.emit("history-updated", ());
}

#[cfg(target_os = "macos")]
fn set_accessory_activation_policy() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::MainThreadMarker;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let ns_app = NSApplication::sharedApplication(mtm);
    ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}

fn set_tray_state(app: &AppHandle, recording: bool) {
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_icon(Some(make_tray_icon(recording)));
        let _ = tray.set_icon_as_template(!recording);
    }
}

fn make_tray_icon(recording: bool) -> Image<'static> {
    let bytes: &'static [u8] = if recording {
        include_bytes!("../icons/tray-recording.png")
    } else {
        include_bytes!("../icons/tray-idle.png")
    };
    Image::from_bytes(bytes).expect("tray icon decode")
}

fn open_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("Voice2Text 设置")
        .inner_size(520.0, 460.0)
        .resizable(false)
        .build();
}
