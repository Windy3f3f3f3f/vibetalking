// The recording indicator next to the text caret: Rust picks the mode, this page only animates it.
import { listen } from "@tauri-apps/api/event";

const pill = document.getElementById("pill") as HTMLDivElement;

listen<string>("indicator-mode", (e) => {
  pill.className = `pill ${e.payload}`;
});
