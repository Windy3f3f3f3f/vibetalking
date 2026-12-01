// The review box: shows a dictation (or a history item) to correct before it is copied. Enter copies and closes;
// Esc closes; Shift+Enter is a newline.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Pending = { id: string; text: string; auto_paste: boolean } | null;

const ta = document.getElementById("text") as HTMLTextAreaElement;
const hint = document.getElementById("hint") as HTMLSpanElement;
let pending: Pending = null;
let busy = false;

async function load() {
  busy = false;
  pending = await invoke<Pending>("review_ready");
  if (!pending) return;
  ta.value = pending.text;
  hint.textContent = pending.auto_paste ? "回车：复制并粘贴 · Esc：取消" : "回车：复制并关闭 · Esc：取消";
  ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);
}

async function confirm() {
  if (!pending || busy) return;
  busy = true;
  try {
    await invoke("review_confirm", { id: pending.id, text: ta.value });
  } catch (e) {
    busy = false;
    hint.textContent = String(e);
  }
}

ta.addEventListener("keydown", (e) => {
  if (e.isComposing) return;
  if (e.key === "Escape") {
    e.preventDefault();
    void invoke("review_cancel");
    return;
  }
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    void confirm();
  }
});

// the window is reused: the Rust side asks for a reload through this event
listen("review-open", () => void load());
load();
