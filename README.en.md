# VibeTalking

> Hold a key to talk, release and your speech gets transcribed and pasted into whatever input you're focused on.

An open-source dictation tool that lives in the menu bar, for macOS (Apple silicon and Intel) and Windows. It is tuned for technical speech that mixes Chinese and English: instructions to a coding agent, a discussion of an experiment, a description of an error, where vLLM, GRPO and idempotency key all have to come out right. Transcription uses Qwen3.5 Omni Flash on Alibaba Cloud Bailian by default; DeepSeek V4.1 Flash can then remove fillers and the parts you took back.

[中文](./README.md)

![VibeTalking](./assets/image.png)

## Why use it

**It gets technical speech right.** On 37 read-aloud sentences mixing Chinese and English (instructions to agents, research talk, debugging, numbers and versions), the default model's character error rate is 2.7%; under the same conditions Voxt's default local model, Qwen3-ASR 1.7B, makes 5.0%. The developer dictionary that ships with the app brings it to 2.2%; add your own names and terms and it drops to 0.9%, with 184 of 186 English terms right. Method and all numbers: [docs/benchmark.md](docs/benchmark.md).

**Text about a second after you let go.** Connecting directly to Bailian from mainland China, a sentence takes about 1.1 s from releasing the key to having the text; the connection is opened when you press the key, while you speak. Refine adds about 0.8 s.

**No subscription.** The app is free and open source (MIT). Transcription and refine use your own Bailian and DeepSeek keys, billed by usage: well under a cent per sentence.

**Your audio goes only where you choose.** No account and no VibeTalking server; requests go from your computer straight to the official APIs you configure, never through a third-party relay.

**The dictionary learns.** Put names and terms in your dictionary and the model writes them that way; what the model still gets wrong is replaced by the recorded mis-hearing. Correct a dictation once in the history and the change is offered as a dictionary entry.

## Compared with similar tools

What each product published as of November 2026:

| | VibeTalking | Typeless | Wispr Flow | Doubao IME | Voxt |
|---|---|---|---|---|---|
| Open source | MIT | No | No | No | Apache-2.0 |
| Cost | Free app; API billed by usage, under a cent per sentence | Free tier with a weekly word limit; Pro $12/month yearly, $30 monthly | Free tier with a weekly word limit; Pro $12/month yearly, $15 monthly | Free | Free; local models or your own API |
| Platforms | macOS, Windows | macOS, Windows, Linux, iOS, Android | macOS, Windows, iOS, Android | Windows, macOS, iOS, Android | macOS 15+, Apple silicon only |
| Speech model | Your choice: Bailian Qwen3.5 Omni / Qwen3-ASR, ByteDance recognition, any OpenAI-compatible API that accepts audio | Not disclosed | Not disclosed | Doubao's own, not swappable | Local Qwen3-ASR and others, or a cloud recognition service |
| Where audio goes | The official APIs you configure, no server in between | Typeless's cloud and its AI providers | Wispr's cloud | ByteDance | Your Mac (local models) or the API you configure |
| Personal dictionary | In the prompt and as hot words; mis-hearings replaced by the dictionary; learns from corrections | Yes, can add terms automatically | Yes | Learns your corrections | Recognition hints; suggestions from history and corrections |

VibeTalking only does dictation: there is no phone version, and it cannot rewrite or translate selected text by voice, which Typeless and Voxt can.

## Pipeline

```
hold hotkey → record → transcribe (Qwen Omni, with the dictionary) → replace mis-hearings → optional refine (DeepSeek) → paste at cursor
```

1. **Transcribe**: the recording goes to the selected backend (default Qwen3.5 Omni Flash), with the personal dictionary in the prompt.
2. **Dictionary**: mis-hearings the dictionary records are replaced by the right spelling.
3. **Refine (optional)**: an OpenAI-compatible chat API (default DeepSeek V4.1 Flash) removes fillers such as 嗯 / 那个 / 就是说 and the parts you took back, adds punctuation and normalises numbers, without summarising or rewording; if it fails, the text before refine is used.
4. **Paste**: a synthesized Cmd/Ctrl+V into the focused input.

## Features

- **Push-to-talk**: hold the hotkey to record, release to transcribe and auto-paste into any text field
- **Swappable transcribe backend**: Qwen3.5 Omni Flash / Omni Plus / Qwen3 ASR Flash / any OpenAI-compatible API that accepts audio (e.g. Gemini 4 Argon on OpenRouter) / ByteDance OpenSpeech
- **Personal dictionary**: ships with 59 common developer terms (GitHub, PyTorch, vLLM, Next.js, …) to edit or extend; it goes into the transcription prompt and is passed as hot words to Qwen3 ASR and OpenSpeech; mis-hearings in the result are replaced by the dictionary; code, paths and URLs are never changed
- **Never carries out what you dictate**: say "write me a script" and you get that sentence, not a script. The prompt says to transcribe only; if a model answers anyway (the result is longer than the recording could hold), the audio goes to a pure recognition model instead
- **Learns from corrections**: correct an item in the history and the change is offered as a dictionary entry (e.g. `SQLite = circle light`)
- **Optional LLM refine**: DeepSeek V4.1 Flash by default (thinking turned off), or any OpenAI-compatible endpoint
- **Review box (optional)**: hold Option + Fn and the text appears in a small box to correct first; Enter copies (optionally pastes). The history popover has a "审阅" button for the last item
- **Local dictation corpus (off by default)**: when on, every dictation's audio and texts are kept on this Mac, with corrections appended; usable as your own training data or eval set
- **Connection reuse and warm-up**: one pool of connections for every request, opened when you press the hotkey
- **Menu-bar resident**: click the tray icon for a popover with your history; auto-hides on blur
- **History**: the last 500 items with both the raw transcript and the final text; click to copy
- **Lightweight**: native Tauri + Rust, not Electron

## Hotkey

| Platform | Hold |
|---|---|
| macOS | **Fn** |
| Windows | **Right Alt** |

## Install

### macOS

1. Grab the latest `VibeTalking_*.dmg` from [Releases](https://github.com/Windy3f3f3f3f/vibetalking/releases)
2. Open the dmg, drag VibeTalking to Applications
3. Launch from Launchpad. On first run you'll need to grant:
   - **Microphone**: accept when prompted
   - **Accessibility**: System Settings → Privacy & Security → Accessibility → enable VibeTalking (required to listen for the Fn key and synthesize Cmd+V)
4. Not notarized — first launch may be blocked by Gatekeeper. Right-click the app and choose "Open" once to bypass.

### Windows

1. Grab the latest `VibeTalking_*.msi` from [Releases](https://github.com/Windy3f3f3f3f/vibetalking/releases)
2. Run the installer, launch from the Start menu
3. Grant microphone access on first recording

## Configuration

Right-click the tray icon → Settings.

### 1. Transcribe backend (ASR)

Pick a model under "转写后端" (Transcribe backend):

| Option | Notes |
|---|---|
| **Qwen3.5 Omni Flash** (default) | Bailian multimodal, fast, good at mixed Chinese-English |
| **Qwen3.5 Omni Plus** | Stronger tier of the same family |
| **Qwen3 ASR Flash** | Pure ASR model |
| **Gemini 4 Argon (OpenRouter)** | Any OpenAI-compatible API that accepts `input_audio`; defaults to Gemini 4 Argon on OpenRouter. Needs a proxy from mainland China |
| **ByteDance OpenSpeech** | Legacy Volcano Engine recording-recognition (kept) |

For the Qwen backends, fill the **API Key** in the "DashScope / Qwen" card ([get one from Alibaba Bailian](https://bailian.console.aliyun.com/)). Base URL defaults to `https://dashscope.aliyuncs.com/compatible-mode/v1`; you can also leave the key blank and let it read the `DASHSCOPE_API_KEY` environment variable. "Omni Prompt" is the instruction passed to the model at transcription time — edit as needed.

### 2. LLM refine (optional)

The "Refine (LLM 后处理)" card treats **any** OpenAI-compatible chat completions endpoint as the post-processor — **which provider and which model is entirely up to you**:

- **Enable refine**: only runs the LLM pass when checked
- **Base URL / Model / API Key**: point it at your own endpoint (OpenAI, a self-hosted vLLM, any aggregator gateway, …). The default is `deepseek-flash` (DeepSeek V4.1 Flash) on DeepSeek's own API (`https://api.deepseek.com`), with its thinking mode turned off by the app: about 0.8 s from mainland China, and the best at dropping fillers and resolving self-corrections. Any OpenAI-compatible endpoint works
- If the API Key is left blank, it falls back to `DEEPSEEK_API_KEY`, `AIHUBMIX_API_KEY` or `OPENAI_API_KEY`; an app started from the Dock does not see your shell's environment, so filling it in is safer
- **Refine Prompt**: the post-processing prompt; editable, with a one-click reset to default

### 3. Personal dictionary

In the "个人词典" card, write one name or term per line; the spellings speech recognition tends to produce go after an equals sign, comma separated. A new install starts with a developer dictionary; existing users can press "加入常用开发者词表" to merge it in:

```text
SQLite = circle light
hydration mismatch = hydrogen mismatch
GRPO
vLLM
```

The dictionary is used four ways: it goes into the Omni / Gemini transcription prompt and the refine prompt; it is passed as context / hot words to Qwen3 ASR and ByteDance OpenSpeech; after transcription and refine, every spelling after an equals sign is replaced by the term before it; and terms of three or more characters with a capital after the first letter or a digit (vLLM, GRPO, Qwen3.5) are restored when their case or spacing comes out wrong. Code, paths and URLs (ASCII stretches with `/ _ = ( ) :` and the like) are never rewritten. A dictionary of up to 30 terms goes into the prompt whole; with more, refine only carries the terms the text mentions.

In the menu-bar history, click ✎ on an item, fix the text and press "保存纠正": the changes are offered as dictionary entries; tick the ones you want and press "加入词典".

### 4. Review box and corpus

By default holding Fn pastes directly. Holding **Option + Fn** (Shift + Right Alt on Windows) opens a review box instead: the text appears there, Enter copies and closes (a setting makes Enter paste too), Esc cancels. The history popover's "审阅" button opens the last item in the same box. What you change there is recorded.

"保存听写语料" is off by default. When on, every dictation leaves its audio (`corpus/audio/`) and one JSON line (`corpus/index.jsonl`: the model's raw output, the text after the dictionary, the final text, backend, timings) under the data directory, and reviews and corrections append another line. Local only, never uploaded; audio beyond 2 GB is pruned oldest-first, the text is kept.

### 5. Network

The proxy field under "网络" takes three kinds of value: leave it empty to follow the system proxy (on macOS, turn on Clash's system proxy); `direct` to connect directly; or a proxy address such as `http://127.0.0.1:7890`. With Bailian and DeepSeek only, use `direct`: both are in mainland China and fastest reached directly. OpenRouter needs a proxy from mainland China.

### ByteDance OpenSpeech (optional)

If you use the ByteDance backend, fill App ID / Access Token / Resource ID / Language in its card. Sign up at [Volcano Engine Speech Services](https://console.volcengine.com/speech/service/10011) and enable the large-model recording-recognition service to get credentials.

## Usage

Hold the hotkey → speak → release → about 1 s later (about 2 s with refine) the text pastes itself into the focused input. The tray icon turns orange while recording.

Left-click the tray icon to expand the history popover:
- Click any row to copy it to the clipboard
- Click ✎ on a row to correct it; the change can go into the dictionary
- Hover an item and click × to delete
- Bottom row: Clear / Settings / Quit

## Build from source

Requires Node 18+, Rust stable, npm.

```bash
cd app
npm install
npm run tauri dev      # dev mode
npm run tauri build    # bundle, output in src-tauri/target/release/bundle/
cd src-tauri && cargo test --lib   # unit tests for the dictionary, prompts and refine requests; no API calls
```

## Stack

- [Tauri 2](https://tauri.app/) — app framework
- Rust — backend (audio capture, HTTP, hotkey, clipboard, ASR + refine calls)
- TypeScript + Vite — frontend (popover / settings)
- Transcription: Qwen3.5 Omni / Qwen3 ASR (Alibaba Bailian DashScope), ByteDance OpenSpeech, or any OpenAI-compatible API that accepts audio
- Refine: DeepSeek V4.1 Flash, or any OpenAI-compatible LLM

Most of the code is shared across platforms; only the global hotkey listener and paste-key synthesis need platform-specific branches.

## License

MIT
