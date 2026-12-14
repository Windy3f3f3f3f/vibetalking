import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface Settings {
  app_id: string;
  access_token: string;
  resource_id: string;
  language: string;
  transcribe_provider: string;
  dashscope_api_key: string;
  dashscope_base_url: string;
  qwen_asr_model: string;
  qwen_asr_language: string;
  omni_prompt: string;
  refine_enabled: boolean;
  refine_api_key: string;
  refine_base_url: string;
  refine_model: string;
  refine_prompt: string;
  dictionary: string;
  proxy_url: string;
  audio_llm_base_url: string;
  audio_llm_api_key: string;
  audio_llm_model: string;
  review_auto_paste: boolean;
  corpus_enabled: boolean;
  show_indicator: boolean;
}

interface Defaults {
  refine_prompt: string;
  refine_model: string;
  refine_base_url: string;
  audio_llm_base_url: string;
  audio_llm_model: string;
}

interface Meta {
  hotkey: string;
  platform: string;
  accessibility_ok: boolean;
  settings: Settings;
  defaults: Defaults;
}

let defaults: Defaults | null = null;
// the dictionary text as loaded: sent back on save so the backend can keep terms added from the history meanwhile
let baseDictionary = "";
let dictionaryDirty = false;

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

async function load() {
  const meta = await invoke<Meta>("get_meta");
  $("platform").textContent =
    meta.platform === "macos" ? "macOS" : meta.platform === "windows" ? "Windows" : meta.platform;
  $("hotkey").textContent = meta.hotkey;

  if (meta.platform === "macos") {
    $("perm").textContent = meta.accessibility_ok ? "已授权" : "未授权";
    ($("grant") as HTMLButtonElement).style.display = meta.accessibility_ok ? "none" : "";
  } else {
    $("perm-row").style.display = "none";
  }

  ($("transcribe_provider") as HTMLSelectElement).value = meta.settings.transcribe_provider;
  ($("app_id") as HTMLInputElement).value = meta.settings.app_id;
  ($("access_token") as HTMLInputElement).value = meta.settings.access_token;
  ($("resource_id") as HTMLInputElement).value = meta.settings.resource_id;
  ($("language") as HTMLInputElement).value = meta.settings.language;
  ($("dashscope_api_key") as HTMLInputElement).value = meta.settings.dashscope_api_key;
  ($("dashscope_base_url") as HTMLInputElement).value = meta.settings.dashscope_base_url;
  ($("qwen_asr_model") as HTMLInputElement).value = meta.settings.qwen_asr_model;
  ($("qwen_asr_language") as HTMLInputElement).value = meta.settings.qwen_asr_language;
  ($("omni_prompt") as HTMLTextAreaElement).value = meta.settings.omni_prompt;
  ($("refine_enabled") as HTMLInputElement).checked = meta.settings.refine_enabled;
  ($("refine_api_key") as HTMLInputElement).value = meta.settings.refine_api_key;
  ($("refine_base_url") as HTMLInputElement).value = meta.settings.refine_base_url;
  ($("refine_model") as HTMLInputElement).value = meta.settings.refine_model;
  ($("refine_prompt") as HTMLTextAreaElement).value = meta.settings.refine_prompt;
  ($("dictionary") as HTMLTextAreaElement).value = meta.settings.dictionary ?? "";
  baseDictionary = meta.settings.dictionary ?? "";
  dictionaryDirty = false;
  ($("proxy_url") as HTMLInputElement).value = meta.settings.proxy_url ?? "";
  ($("review_auto_paste") as HTMLInputElement).checked = meta.settings.review_auto_paste ?? false;
  ($("corpus_enabled") as HTMLInputElement).checked = meta.settings.corpus_enabled ?? false;
  ($("show_indicator") as HTMLInputElement).checked = meta.settings.show_indicator ?? true;
  ($("audio_llm_api_key") as HTMLInputElement).value = meta.settings.audio_llm_api_key ?? "";
  ($("audio_llm_base_url") as HTMLInputElement).value =
    meta.settings.audio_llm_base_url || meta.defaults.audio_llm_base_url;
  ($("audio_llm_model") as HTMLInputElement).value = meta.settings.audio_llm_model || meta.defaults.audio_llm_model;
  defaults = meta.defaults;
  syncProviderFields();
}

function syncProviderFields() {
  const provider = ($("transcribe_provider") as HTMLSelectElement).value;
  const isQwen = provider.startsWith("qwen");
  const isOmni = provider.startsWith("qwen35_omni");
  const isQwenAsr = provider === "qwen3_asr_flash";
  const isAudioLlm = provider === "audio_llm";

  ($("qwen-card") as HTMLElement).style.display = isQwen ? "" : "none";
  ($("volc-card") as HTMLElement).style.display = provider === "volc_openspeech" ? "" : "none";
  ($("audio-llm-card") as HTMLElement).style.display = isAudioLlm ? "" : "none";
  ($("prompt-card") as HTMLElement).style.display = isOmni || isAudioLlm ? "" : "none";
  document
    .querySelectorAll<HTMLElement>(".qwen-asr-row")
    .forEach((el) => (el.style.display = isQwenAsr ? "" : "none"));
}

$("grant").addEventListener("click", async () => {
  await invoke("request_accessibility");
  setTimeout(load, 400);
});

$("transcribe_provider").addEventListener("change", syncProviderFields);

$("dictionary").addEventListener("input", () => (dictionaryDirty = true));

$("dictionary_builtin").addEventListener("click", async () => {
  const ta = $("dictionary") as HTMLTextAreaElement;
  ta.value = await invoke<string>("with_builtin_dictionary", { text: ta.value });
  dictionaryDirty = true;
});

// terms added from the history while this window is open: show them unless the user is editing the dictionary
// (then the save merges them in)
listen("settings-updated", async () => {
  if (dictionaryDirty) return;
  const meta = await invoke<Meta>("get_meta");
  ($("dictionary") as HTMLTextAreaElement).value = meta.settings.dictionary ?? "";
  baseDictionary = meta.settings.dictionary ?? "";
});

$("refine_reset").addEventListener("click", () => {
  if (!defaults) return;
  ($("refine_prompt") as HTMLTextAreaElement).value = defaults.refine_prompt;
  ($("refine_model") as HTMLInputElement).value = defaults.refine_model;
  ($("refine_base_url") as HTMLInputElement).value = defaults.refine_base_url;
});

$("save").addEventListener("click", async () => {
  const s: Settings = {
    app_id: ($("app_id") as HTMLInputElement).value.trim(),
    access_token: ($("access_token") as HTMLInputElement).value.trim(),
    resource_id: ($("resource_id") as HTMLInputElement).value.trim(),
    language: ($("language") as HTMLInputElement).value.trim(),
    transcribe_provider: ($("transcribe_provider") as HTMLSelectElement).value,
    dashscope_api_key: ($("dashscope_api_key") as HTMLInputElement).value.trim(),
    dashscope_base_url: ($("dashscope_base_url") as HTMLInputElement).value.trim(),
    qwen_asr_model: ($("qwen_asr_model") as HTMLInputElement).value.trim(),
    qwen_asr_language: ($("qwen_asr_language") as HTMLInputElement).value.trim(),
    omni_prompt: ($("omni_prompt") as HTMLTextAreaElement).value.trim(),
    refine_enabled: ($("refine_enabled") as HTMLInputElement).checked,
    refine_api_key: ($("refine_api_key") as HTMLInputElement).value.trim(),
    refine_base_url: ($("refine_base_url") as HTMLInputElement).value.trim(),
    refine_model: ($("refine_model") as HTMLInputElement).value.trim(),
    refine_prompt: ($("refine_prompt") as HTMLTextAreaElement).value.trim(),
    dictionary: ($("dictionary") as HTMLTextAreaElement).value,
    proxy_url: ($("proxy_url") as HTMLInputElement).value.trim(),
    audio_llm_base_url: ($("audio_llm_base_url") as HTMLInputElement).value.trim(),
    audio_llm_api_key: ($("audio_llm_api_key") as HTMLInputElement).value.trim(),
    audio_llm_model: ($("audio_llm_model") as HTMLInputElement).value.trim(),
    review_auto_paste: ($("review_auto_paste") as HTMLInputElement).checked,
    corpus_enabled: ($("corpus_enabled") as HTMLInputElement).checked,
    show_indicator: ($("show_indicator") as HTMLInputElement).checked,
  };
  const status = $("save-status");
  try {
    const stored = await invoke<string>("save_settings", { new: s, baseDictionary });
    ($("dictionary") as HTMLTextAreaElement).value = stored;
    baseDictionary = stored;
    dictionaryDirty = false;
    status.textContent = "已保存";
    status.className = "ok";
    setTimeout(() => (status.textContent = ""), 1500);
  } catch (e) {
    status.textContent = String(e);
    status.className = "err";
  }
});

load();
