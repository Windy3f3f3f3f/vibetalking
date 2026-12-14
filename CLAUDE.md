# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 这是什么

VibeTalking —— 一个 Tauri 2 写的菜单栏 push-to-talk 听写工具,支持 macOS + Windows。按住全局快捷键(macOS 是 Fn,Windows 是右 Alt)说话,松开后转写(默认百炼 Qwen3.5 Omni Flash,可选 Omni Plus、Qwen3 ASR Flash、OpenRouter 上的 Gemini 4 Argon、字节 OpenSpeech),按个人词典纠正、可选 LLM 润色,再自动粘到当前焦点的输入框。各转写方案和润色模型的实测在 [docs/benchmark.md](docs/benchmark.md),审阅框与听写语料的设计在 [docs/review-box-and-corpus.md](docs/review-box-and-corpus.md)。

仓库根目录还有一些不相关的 Python 脚本(`transcribe.py`、`format_*.py`、`*.m4a/.aac/.txt`)和 `old/`(已归档的 Swift 原型)。真正的 app 代码全在 `app/` 下。

## 常用命令

都在 `app/` 下跑:

```bash
npm install
npm run tauri dev      # 开发:vite + Rust 热重载
npm run tauri build    # 出包 → src-tauri/target/release/bundle/
npm run build          # 只构建前端(vite,输出到 ../dist)
```

只动 Rust:

```bash
cargo check --manifest-path app/src-tauri/Cargo.toml
cargo build --manifest-path app/src-tauri/Cargo.toml --release
```

`cargo test --lib` 跑词典、转写提示词和 refine 消息的单元测试(不调外部 API);快捷键、录音和粘贴仍要跑应用手测。

## 本地测试构建产物

`tauri build` 出包后,产物落在:

```
app/src-tauri/target/release/bundle/
├── dmg/VibeTalking_<ver>_aarch64.dmg     # macOS 安装镜像
└── macos/VibeTalking.app                 # 可直接双击的 .app
```

本机当前安装位置:

```
/Applications/VibeTalking.app               # 当前(新名)
/Applications/VibeTalk.app                  # 旧名,可删
```

启动:`open /Applications/VibeTalking.app`,然后看菜单栏麦克风图标。日志走 stderr;开发态可以直接 `RUST_LOG=info npm run tauri dev` 看。

替换本机 `/Applications/VibeTalking.app` 后,一定要确认 macOS 签名 identifier 稳定。否则系统辅助功能权限会绑定到临时签名身份,设置页可能看起来已授权,但 `CGEventTap` 收不到 Fn,表现为按住 Fn 托盘不变橙色、没有录音状态:

```bash
codesign -dv --verbose=4 /Applications/VibeTalking.app 2>&1 | grep Identifier
```

期望输出里是 `Identifier=com.vibetalk.dictation`。如果看到类似 `Identifier=voice2text-...` 的随机值,先退出应用并重签:

```bash
pkill -f '/Applications/VibeTalking.app/Contents/MacOS/voice2text' || true
codesign --force --deep --sign - --identifier com.vibetalk.dictation /Applications/VibeTalking.app
tccutil reset Accessibility com.vibetalk.dictation
open /Applications/VibeTalking.app
```

重置后需要在 macOS 系统设置里重新允许 VibeTalking 的“辅助功能”权限,然后再测试 Fn。不要只看设置页文字,最终验证标准是按住 Fn 时托盘图标立刻变橙色。Fn/Globe 在 macOS 上可能被系统设置为“切换输入法”;如果第一次能录音、后续变成切换输入法,说明系统行为没有被拦截,优先检查 `hotkey/macos.rs` 里 event tap 是否用了可拦截的 `CGEventTapOptions::Default`,并且对 Fn/Globe 相关事件返回 `CallbackResult::Drop`。

### 运行时数据目录(用户配置 + 历史)

```
~/Library/Application Support/com.vibetalk.dictation/
├── settings.json     # 后端选择与凭证、提示词、个人词典(dictionary)、代理(proxy_url)
└── history.json      # 最近 500 条转写记录
```

首次启动 `SettingsStore::load()` 会用 `config.rs` 里 hard-code 的默认值生成 `settings.json`,所以本机不需要再手动填 key。如果改了 `config.rs` 的 default 想生效,要么删掉这个 `settings.json` 让它重建,要么直接编辑该文件。

旧 bundle id 残留的 `~/Library/Application Support/com.voice2text.app/` 可以删。

### 权限重置(macOS 调试用)

换 bundle identifier 或者签名后,辅助功能/麦克风的授权会失效。强制重置:

```bash
tccutil reset Accessibility com.vibetalk.dictation
tccutil reset Microphone    com.vibetalk.dictation
```

下次启动会重新弹授权框。

如果刚替换过 `/Applications/VibeTalking.app`,先检查并修正上面的 `codesign` identifier,再做 `tccutil reset`。否则会反复授权到错误/临时签名身份,Fn 热键仍然没反应。

## 发布流程

推一个 `v*` 形式的 tag(例如 `v0.1.0`),`.github/workflows/release.yml` 会用 `tauri-apps/tauri-action@v0` 矩阵构建三份产物(macOS aarch64、macOS x86_64、Windows)并上传到 draft release。然后 `gh release edit <tag> --draft=false` 发布。

要为同一个版本重新触发构建:删掉 release 和 tag(`gh release delete v0.1.0 --cleanup-tag --yes`),再推一次。`app/src-tauri/tauri.conf.json` 里的 `version` 要和 tag 对齐。

workflow 里的 `permissions: contents: write` 是 GITHUB_TOKEN 创建 release 必需的;同时仓库默认 workflow 权限也必须改成 "read and write":

```bash
gh api -X PUT /repos/<owner>/<repo>/actions/permissions/workflow \
  -f default_workflow_permissions=write
```

## 架构

### 事件主链路

`hotkey::spawn_listener` 跑在一条独立线程上,往 `mpsc::UnboundedSender` 里推 `HotkeyEvent::Pressed { review }` / `Released`(`review` = 按下时是否按着审阅修饰键:macOS 的 Option、Windows 的 Shift)。`lib.rs` 的 `spawn_event_loop` 又在自己的线程上消费这些事件:

- **Pressed { review }** → 记住 `review`(整轮有效),`Recorder::start()`,emit `recording-state=true` 给 webview,托盘图标换橙色;录音开始后(设置 `show_indicator`,默认开)`indicator::show_recording` 在输入位置显示录音提示
- **Pressed** 同时 `net::warm()`:向本次要用的转写(和 refine)端点发 HEAD,用户说话时就把 TCP+TLS 连接建好
- **Released** → `Recorder::stop()` 返回 `(wav_bytes, duration_ms)`。然后在 `tauri::async_runtime` 上:`transcribe::transcribe(&wav, &settings, &dict)` → `dictionary::apply_aliases` → 可选 `refine::refine(&raw, &settings, &dict)` 再 `apply_aliases` → 语料开启时 `corpus::save_take` → 审阅模式下 `show_review()` 弹框,否则 `inject::paste_text()` 写剪贴板 + 合成 ⌘V/Ctrl+V → `HistoryStore::add()` 持久化 → emit `history-updated` 让 popover 刷新

### 词典、请求格式和连接(2026-11-30,参考 sglang-omni/Voxt)

- `dictionary.rs` 是纯函数(不碰网络和 Tauri,有单测):解析 `term = alias, alias`;转写用的术语表(全部词,上限 120 个、3000 字);refine 用的术语表(≤30 个整份进 system prompt,更多只把文本提到的放进 user 消息开头的 `<glossary>`);热词;别名替换;从纠正里提议词条;合并进词典。
- 转写请求的格式是「指令 + 术语表在 user 消息开头,音频在最后」,不要改成「指令放 system、user 里只有音频」:那样 qwen3.5-omni-flash 会把念的话当成请求去回答(37 句里有 2 句直接写出了代码)。固定内容在前也是前缀缓存能命中的前提。
- 审阅模式下不自动粘贴:文字进框,回车才复制。`AppState.review` 是唯一存放待审内容的地方,`review_confirm` 先 `take()` 再处理。
- `net.rs` 持有全局唯一的 `reqwest::Client`(按 `proxy_url` 重建),所有请求共用连接池。不要再在请求函数里 `Client::builder()...build()`。
- reqwest 开了 `macos-system-configuration`,在 macOS 上跟随系统代理;`proxy_url` 填 `direct` 时完全直连(百炼和 DeepSeek 都在国内,推荐),填地址时走该代理;OpenRouter 在国内必须经代理。
- refine 默认 DeepSeek 官方 `deepseek-flash`,地址是 `api.deepseek.com` 时请求自动带 `thinking: disabled`(默认思考会慢一倍、改动更多)。

跨线程状态用 `Arc<HistoryStore>` 和 `Arc<SettingsStore>` 传(内部各自包 `parking_lot::Mutex`),通过 `tauri::Manager` 注册,这样 `#[tauri::command]` 处理器能用 `tauri::State<'_, AppState>` 拿到。

### 平台分支(共享 ~77%)

带 `#[cfg(target_os = ...)]` 的地方:

- `hotkey/macos.rs` —— CGEventTap 监听 Fn 键;同时通过 `AXIsProcessTrustedWithOptions` 把关辅助功能权限。macOS 的 Fn/Globe 可能会触发系统“切换输入法”,所以这里不能用纯 `ListenOnly` 长期放行;要用可拦截 tap,并对 Fn/Globe 事件 `Drop`,否则会出现第一次能录音、后续 Fn 变成切输入法的问题。
- `hotkey/windows.rs` —— `WH_KEYBOARD_LL` 低层 hook 监听 `VK_RMENU`。静态 sender 用 `OnceLock<UnboundedSender>`(**不要**用 `static mut`)。windows crate 0.58 下 `HMODULE` 要显式包成 `HINSTANCE(hmod.0)`
- `inject::synthesize_paste` —— macOS 用 `CGEventPost(⌘V)`,Windows 用 `SendInput(Ctrl+V)`
- `indicator::locate` —— macOS 用辅助功能 API 取焦点输入框的文字光标(`AXSelectedTextRange` + `AXBoundsForRange`,取不到用输入框的 `AXPosition`/`AXSize`),并对前台 app 设一次 `AXManualAccessibility`(Chromium/Electron 才会暴露输入框);其它平台返回 None,提示跟着鼠标

其它(cpal 录音、reqwest HTTP、arboard 剪贴板、UI)都是共享的。

### 前端(无框架)

四份静态 HTML,各自有自己的 TS 入口:

- `src/popover.html` + `popover.ts` —— 托盘下拉的 popover,显示录音状态 + 历史列表。监听 `recording-state`、`history-updated`、`popover-opened`;调用 `list_history`、`copy_history_item`、`delete_history_item`、`clear_history`、`open_settings_window`、`hide_popover`、`quit_app`
- `src/settings.html` + `settings.ts` —— 后端、凭证、个人词典、网络代理。调用 `get_meta`、`save_settings`、`request_accessibility`
- popover 每条历史有 ✎:改正后调 `correct_history_item`(返回建议词条),勾选后调 `add_dictionary_terms` 合并进词典;底部「审阅」调 `review_item` 打开审阅框
- `src/review.html` + `review.ts` —— 审阅框。加载时调 `review_ready` 取要显示的内容(Rust 侧 `AppState.review` 里存 pending),回车调 `review_confirm`(复制、记录改动、关闭,可配置自动粘贴),Esc 调 `review_cancel`;窗口复用,再次打开时 Rust 发 `review-open` 让它重新取内容
- `src/indicator.html` + `indicator.ts` + `indicator.css` —— 录音提示(64×26 的药丸):录音时红点 + 波形,松开后三个点,粘贴前隐藏。只画动画,模式来自 Rust 发的 `indicator-mode`(`recording` / `processing`)。窗口在启动时建好并隐藏,`focusable(false)` + 忽略鼠标,所以显示时不抢焦点,粘贴仍然落在原来的输入框;位置在 Rust 侧(`indicator.rs`)算:光标右侧 → 输入框右端 → 鼠标旁
- `corpus.rs` —— 本机听写语料(默认关闭):`corpus/index.jsonl` 每行一个 JSON(`take` / `edit` / `audio`),录音在 `corpus/audio/`,超过 2 GB 按最旧删除;`model_label()` 把设置映射成语料里记的型号名

`vite.config.ts` 把四个页面都声明为 input,输出到 `../dist`(也就是 `src/` 的同级,**不是** `src/dist/`),这样 Tauri 的 `frontendDist: "../dist"` 才能找到。

### Popover 定位(macOS 坑)

Retina + 多显示器下,`TrayIconEvent::Click.rect` 给的是物理坐标,而且副屏可能是负值。`lib.rs` 里的 `toggle_popover` 必须取 popover 窗口真实的 `scale_factor()`,显式传进去 —— rect 转换用 `to_physical::<f64>(scale)`,popover 宽度也要换算成物理像素,最后用 `set_position(PhysicalPosition)`。在 Retina 上对 `to_logical()` 传 `scale=1.0` 会把 popover 放到屏外。

### 设置和历史持久化

`SettingsStore`(settings.json)和 `HistoryStore`(history.json,上限 `HISTORY_MAX = 500`)都放在 `dirs::data_dir()/com.vibetalk.dictation/`。这个路径要和 `tauri.conf.json` 的 bundle identifier 保持一致。

`identifier` **不能**以 `.app` 结尾 —— macOS 会把它当成 bundle 扩展名,build 会警告/失败。我们用的是 `com.vibetalk.dictation`。

### macOS bundle 配置

- `app/src-tauri/Info.plist` 会被 tauri-build 自动合并进最终 bundle 的 Info.plist。里面有 `NSMicrophoneUsageDescription`(系统弹麦克风权限框必需)和 `LSUIElement=true`(从 Dock 隐藏,菜单栏 only 应用必备)
- 除了 `LSUIElement`,代码里 `set_accessory_activation_policy` 还显式调了一次 `NSApplicationActivationPolicy::Accessory`
- `app/src-tauri/icons/icon.ico` 必须存在,否则 Windows `tauri build` 会失败("required for generating a Windows Resource file")。从 `icon.png` 用 PIL 重新生成: `Image.save('icon.ico', format='ICO', sizes=[(16,16),...,(256,256)])`

### API 凭证

`config.rs` 里所有凭据的默认值都是空的(字节的 APP_ID / ACCESS_TOKEN 曾经明文写在这里,2026-07 清掉);凭据只来自用户的 settings.json 或环境变量。`transcribe::transcribe` 接收运行时的 `Settings` 快照,**不要**写直接读 `config::APP_ID` 去发请求的代码,统一走 `SettingsStore::get()`。仓库是公开的,任何 key、token 都不要写进代码或默认值。

## 需要保持的约定

- 录音太短的阈值(`wav.len() < 4_000` 字节)是静默丢弃,不要把它当成错误塞进历史
- `transcribe()` 的错误会作为一条 `error: Some(...)`、`text: String::new()` 的 history item 持久化,popover 里会渲染成红色
- 个人词典里有私人人名,只存在用户本机的 settings.json;仓库代码和默认值里不要写任何真实人名(仓库是公开的)
- 托盘图标:`tray-idle.png` 是黑色 + `icon_as_template(true)`,让 macOS 自动适配菜单栏色调。`tray-recording.png` 是橙色 #ff9500,**不能**作为 template(否则颜色会被吃掉)
