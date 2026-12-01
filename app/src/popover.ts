import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface HistoryItem {
  id: string;
  timestamp: string;
  text: string;
  duration_ms: number;
  error: string | null;
  raw_text?: string | null;
  refine_error?: string | null;
  corrected_from?: string | null;
}

interface Term {
  term: string;
  aliases: string[];
}


const list = document.getElementById("list") as HTMLUListElement;
const empty = document.getElementById("empty") as HTMLDivElement;
const statusText = document.getElementById("status-text") as HTMLSpanElement;
const dot = document.getElementById("dot") as HTMLSpanElement;
let isRecording = false;
let isProcessing = false;

function escapeAttr(s: string): string {
  return s.replace(/"/g, "&quot;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function fmtTime(iso: string): string {
  const d = new Date(iso);
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  if (sameDay) return `${hh}:${mm}`;
  return `${d.getMonth() + 1}/${d.getDate()} ${hh}:${mm}`;
}

function fmtDur(ms: number): string {
  const s = ms / 1000;
  return s < 10 ? `${s.toFixed(1)}s` : `${Math.round(s)}s`;
}

function render(items: HistoryItem[]) {
  list.innerHTML = "";
  if (items.length === 0) {
    empty.style.display = "flex";
    list.style.display = "none";
    return;
  }
  empty.style.display = "none";
  list.style.display = "block";
  for (const it of items) {
    const li = document.createElement("li");
    li.className = "hist-item" + (it.error ? " err" : "");
    const preview = it.error ? `[失败] ${it.error}` : it.text;
    const refined = !!it.raw_text && !it.refine_error;
    const refineFailed = !!it.refine_error;
    let badge = "";
    if (refined) badge = `<span class="hist-badge ok" title="已 refine">↻</span>`;
    else if (refineFailed) badge = `<span class="hist-badge warn" title="refine 失败,使用原始转写: ${escapeAttr(it.refine_error!)}">!↻</span>`;
    li.innerHTML = `
      <div class="hist-row1">
        <span class="hist-time">${fmtTime(it.timestamp)}</span>
        <span class="hist-dur">${fmtDur(it.duration_ms)}</span>
        ${badge}
      </div>
      <div class="hist-text"></div>
    `;
    const textEl = li.querySelector(".hist-text") as HTMLDivElement;
    textEl.textContent = preview;
    const tips: string[] = [];
    if (it.raw_text) tips.push(`原始 ASR:\n${it.raw_text}`);
    if (it.corrected_from) tips.push(`纠正前:\n${it.corrected_from}`);
    if (tips.length) textEl.title = tips.join("\n\n");
    if (it.corrected_from) {
      const row1 = li.querySelector(".hist-row1") as HTMLDivElement;
      row1.insertAdjacentHTML("beforeend", `<span class="hist-badge ok" title="已纠正">✎</span>`);
    }
    li.addEventListener("click", async () => {
      if (session?.id === it.id) return;
      if (it.error || !it.text) return;
      try {
        await invoke("copy_history_item", { id: it.id });
        li.classList.add("copied");
        setTimeout(() => li.classList.remove("copied"), 800);
      } catch (e) {
        console.error(e);
      }
    });
    const del = document.createElement("button");
    del.className = "hist-del";
    del.textContent = "×";
    del.title = "删除";
    del.addEventListener("click", async (e) => {
      e.stopPropagation();
      await invoke("delete_history_item", { id: it.id });
      await refresh();
    });
    li.appendChild(del);
    if (!it.error && it.text) {
      const edit = document.createElement("button");
      edit.className = "hist-edit-btn";
      edit.textContent = "✎";
      edit.title = "纠正这条，并把改动加进词典";
      edit.addEventListener("click", (e) => {
        e.stopPropagation();
        if (session && session.id !== it.id && session.busy) return;
        startEditing(li, it);
        void refresh(); // close another item's editor, if one was open
      });
      li.appendChild(edit);
    }
    list.appendChild(li);
    if (session?.id === it.id) renderSession(li);
  }
}

// One correction at a time. Its whole state lives here, not in the DOM, so a refresh (a new dictation, the popover
// reopening) re-renders it as it was: the draft, the phase, the suggestions and their edits.
interface Suggestion {
  term: string;
  aliases: string[];
  guessed: boolean;
}
interface EditableSuggestion {
  term: string;
  aliases: string;
  checked: boolean;
  guessed: boolean;
}
interface EditSession {
  id: string;
  draft: string;
  phase: "editing" | "suggestions";
  suggestions: EditableSuggestion[];
  busy: boolean;
  msg: string;
}
let session: EditSession | null = null;

function startEditing(li: HTMLLIElement, it: HistoryItem) {
  session = { id: it.id, draft: it.text, phase: "editing", suggestions: [], busy: false, msg: "" };
  renderSession(li);
}

async function endSession() {
  session = null;
  await refresh();
}

function button(cls: string, text: string, onClick: () => void): HTMLButtonElement {
  const b = document.createElement("button");
  b.className = cls;
  b.textContent = text;
  b.disabled = !!session?.busy;
  b.addEventListener("click", onClick);
  return b;
}

function renderSession(li: HTMLLIElement) {
  const s = session;
  if (!s) return;
  li.classList.add("editing");
  li.querySelector(".hist-editor")?.remove();
  const box = document.createElement("div");
  box.className = "hist-editor";
  box.addEventListener("click", (e) => e.stopPropagation());
  const bar = document.createElement("div");
  bar.className = "hist-editor-bar";
  const msg = document.createElement("span");
  msg.className = "hist-editor-msg";
  msg.textContent = s.msg;

  if (s.phase === "editing") {
    const ta = document.createElement("textarea");
    ta.value = s.draft;
    ta.rows = Math.min(8, Math.max(3, Math.ceil(s.draft.length / 22)));
    ta.disabled = s.busy;
    ta.addEventListener("input", () => (s.draft = ta.value));
    bar.append(
      msg,
      button("link-btn", "取消", () => void endSession()),
      button("btn-sm", "保存纠正", () => void saveCorrection(li)),
    );
    box.append(ta, bar);
    li.appendChild(box);
    if (!s.busy) ta.focus();
    return;
  }

  const title = document.createElement("div");
  title.className = "hist-sugg-title";
  title.textContent = "已保存。把这些改动加进词典？（可以先改）";
  box.appendChild(title);
  for (const sg of s.suggestions) {
    const row = document.createElement("div");
    row.className = "hist-sugg";
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = sg.checked;
    cb.disabled = s.busy;
    cb.addEventListener("change", () => (sg.checked = cb.checked));
    const term = document.createElement("input");
    term.type = "text";
    term.className = "hist-sugg-term";
    term.value = sg.term;
    term.title = sg.guessed ? "词的边界是猜的，请确认" : "正确写法";
    term.disabled = s.busy;
    term.addEventListener("input", () => (sg.term = term.value));
    const heard = document.createElement("span");
    heard.textContent = "听成";
    const alias = document.createElement("input");
    alias.type = "text";
    alias.className = "hist-sugg-alias";
    alias.value = sg.aliases;
    alias.placeholder = "（无）";
    alias.title = "语音识别听成的写法，逗号隔开";
    alias.disabled = s.busy;
    alias.addEventListener("input", () => (sg.aliases = alias.value));
    row.append(cb, term, heard, alias);
    if (sg.guessed) {
      const hint = document.createElement("span");
      hint.className = "hist-sugg-guess";
      hint.textContent = "猜的";
      row.appendChild(hint);
    }
    box.appendChild(row);
  }
  bar.append(
    msg,
    button("link-btn", "不用", () => void endSession()),
    button("btn-sm", "加入词典", () => void addTerms(li)),
  );
  box.appendChild(bar);
  li.appendChild(box);
}

async function saveCorrection(li: HTMLLIElement) {
  const s = session;
  if (!s || s.busy) return;
  const text = s.draft.trim();
  const item = (await invoke<HistoryItem[]>("list_history")).find((x) => x.id === s.id);
  if (!text || (item && text === item.text)) return endSession();
  s.busy = true;
  s.msg = "保存中…";
  renderSession(li);
  try {
    const sugg = await invoke<Suggestion[]>("correct_history_item", { id: s.id, text });
    if (sugg.length === 0) return endSession();
    s.phase = "suggestions";
    // a guessed word boundary starts unticked
    s.suggestions = sugg.map((x) => ({ term: x.term, aliases: x.aliases.join(", "), checked: !x.guessed, guessed: x.guessed }));
    s.msg = "";
  } catch (e) {
    s.msg = String(e);
  }
  s.busy = false;
  renderSession(li);
}

async function addTerms(li: HTMLLIElement) {
  const s = session;
  if (!s || s.busy) return;
  const terms: Term[] = s.suggestions
    .filter((x) => x.checked && x.term.trim())
    .map((x) => ({
      term: x.term.trim(),
      aliases: x.aliases
        .split(/[,，、]/)
        .map((a) => a.trim())
        .filter((a) => a && a.toLowerCase() !== x.term.trim().toLowerCase()),
    }));
  if (terms.length === 0) return endSession();
  s.busy = true;
  renderSession(li);
  try {
    await invoke("add_dictionary_terms", { terms });
    s.msg = `已加入 ${terms.length} 个`;
    renderSession(li);
    setTimeout(() => void endSession(), 700);
  } catch (e) {
    s.busy = false;
    s.msg = String(e);
    renderSession(li);
  }
}

async function refresh() {
  const items = await invoke<HistoryItem[]>("list_history");
  render(items);
}

document.getElementById("clear")!.addEventListener("click", async () => {
  if (!confirm("清空所有历史?")) return;
  await invoke("clear_history");
  await refresh();
});

document.getElementById("review")!.addEventListener("click", async () => {
  const items = await invoke<HistoryItem[]>("list_history");
  const last = items.find((x) => !x.error && x.text);
  if (last) await invoke("review_item", { id: last.id });
  await invoke("hide_popover");
});

document.getElementById("settings")!.addEventListener("click", async () => {
  await invoke("open_settings_window");
  await invoke("hide_popover");
});

document.getElementById("quit")!.addEventListener("click", async () => {
  await invoke("quit_app");
});

listen("history-updated", refresh);
listen("popover-opened", refresh);
listen<boolean>("recording-state", (ev) => {
  isRecording = ev.payload;
  updateStatus();
});
listen<boolean>("processing-state", (ev) => {
  isProcessing = ev.payload;
  updateStatus();
});

function updateStatus() {
  dot.classList.toggle("rec", isRecording);
  dot.classList.toggle("busy", !isRecording && isProcessing);
  if (isRecording) {
    dot.classList.add("rec");
    statusText.textContent = "正在录音…";
  } else if (isProcessing) {
    dot.classList.remove("rec");
    statusText.textContent = "正在转写…";
  } else {
    dot.classList.remove("rec");
    statusText.textContent = "就绪 · 按住 Fn 说话";
  }
}

refresh();
