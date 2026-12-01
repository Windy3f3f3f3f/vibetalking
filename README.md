# VibeTalking

> 按住一个键说话,松开自动把语音转成文字粘到当前输入框。

开源的听写小工具,常驻菜单栏,支持 macOS(Apple 芯片和 Intel)和 Windows。它为中英夹杂的技术口语调过:给 coding agent 下指令、和同学讨论实验、描述一个报错,里面的 vLLM、GRPO、idempotency key 都要写对。转写默认用阿里云百炼的 Qwen3.5 Omni Flash,可选再用 DeepSeek V4.1 Flash 去掉口头填充词和说错重说的部分。

[English](./README.en.md)

![VibeTalking](./assets/image.png)

## 为什么用它

**技术口语听得准。** 在 37 句中英夹杂的朗读上实测(给 agent 的指令、科研讨论、排查报错、数字和版本号),默认模型的字错率是 2.7%;同样条件下,Voxt 默认的本地模型 Qwen3-ASR 1.7B 是 5.0%。装好就带一份开发者常用词表,降到 2.2%;再填上自己的人名和术语,降到 0.9%,186 处英文术语写对 184 处。方法和全部数字见 [docs/benchmark.md](docs/benchmark.md)。

**松开约 1 秒出字。** 国内网络直连百炼,一句话从松开按键到拿到文字约 1.1 秒;按下按键时就先把连接建好,说话的时间不浪费。开着润色再多约 0.8 秒。

**不用订阅。** 软件免费开源(MIT)。转写和润色直接用你自己在阿里云百炼、DeepSeek 申请的 key,按量计费,一句话不到一分钱。

**录音只去你选的地方。** 没有账号,也没有 VibeTalking 自己的服务器;请求从你的电脑直接发到你配置的官方接口,不经第三方中转。

**词典会越用越准。** 人名和术语写进个人词典,模型照着写;模型没写对的,按词典里记下的误听写法直接换掉。在历史里改正一次,改动会被提议加进词典。

## 和同类产品比

2026 年 11 月各家公开的信息:

| | VibeTalking | Typeless | Wispr Flow | 豆包输入法 | Voxt |
|---|---|---|---|---|---|
| 开源 | MIT | 否 | 否 | 否 | Apache-2.0 |
| 费用 | 软件免费,API 按量付费,一句不到一分钱 | 免费版每周限字数;Pro 年付每月 12 美元,月付 30 美元 | 免费版每周限字数;Pro 年付每月 12 美元,月付 15 美元 | 免费 | 免费;用本地模型或自配 API |
| 平台 | macOS、Windows | macOS、Windows、Linux、iOS、Android | macOS、Windows、iOS、Android | Windows、macOS、iOS、Android | macOS 15 以上,仅 Apple 芯片 |
| 转写模型 | 自己选:百炼 Qwen3.5 Omni / Qwen3-ASR、字节录音识别、任意收音频的 OpenAI 兼容接口 | 不公开 | 不公开 | 豆包自家,不能换 | 本地 Qwen3-ASR 等,或接云端识别服务 |
| 录音发往 | 你配置的官方接口,没有中间服务器 | Typeless 的云端及其合作的 AI 服务商 | Wispr 的云端 | 字节 | 本机(用本地模型时)或你配置的接口 |
| 个人词典 | 进提示词和热词;误听写法按词典直接替换;从纠正中学习 | 有,可自动添加 | 有 | 自动记住改词习惯 | 作识别提示;可从历史和纠正中建议 |

VibeTalking 只做听写:没有手机版,也不能选中文字后用语音改写或翻译,这两样 Typeless 和 Voxt 有。

## 工作流程

```
按住快捷键 → 录音 → 转写(Qwen Omni,带词典)→ 按词典替换误听写法 → 可选润色(DeepSeek)→ 自动粘贴到光标处
```

1. **转写**:把录音发给所选转写后端(默认 Qwen3.5 Omni Flash),提示词里带着个人词典。
2. **词典替换**:把结果里词典记下的误听写法换成正确写法。
3. **润色(可选)**:把文字交给一个 OpenAI 兼容的 chat 接口(默认 DeepSeek V4.1 Flash)去掉「嗯 / 那个 / 就是说」、说错重说的部分,补标点、规范数字,但不总结、不改写;失败时回退到润色前的文字。
4. **粘贴**:合成 Cmd/Ctrl+V 粘到当前输入框。

## 特性

- **Push-to-talk**:按住快捷键录音,松开转写并自动粘贴到任何输入框
- **可换转写后端**:Qwen3.5 Omni Flash / Omni Plus / Qwen3 ASR Flash / 任意收音频的 OpenAI 兼容接口(如 OpenRouter 上的 Gemini 4 Argon)/ 字节 OpenSpeech,设置里一键切换
- **个人词典**:自带 59 个开发者常用词(GitHub、PyTorch、vLLM、Next.js……),可删可加;词典进转写提示词、作为热词交给 Qwen3 ASR 和字节,结果里的误听写法按词典直接替换;代码、路径和网址不会被改
- **不会替你执行**:说「帮我写一个脚本」,粘出来的是这句话,不是一段脚本。提示词里明确要求只转写;万一模型还是答了(结果长得不像这段录音说得出来的),自动改用纯识别模型重转
- **从纠正里学词**:在历史里改正一条转写,改动会被提议加进词典(例如 `SQLite = circle light`)
- **可选 LLM 润色**:默认 DeepSeek V4.1 Flash(自动关掉思考模式),也可以换成任何 OpenAI 兼容接口
- **审阅框(可选)**:按住 Option + Fn 说话,不直接粘贴,先弹出一个小框让你改,回车复制(可配置回车后直接粘贴);历史弹窗里也有「审阅」
- **本机听写语料(默认关闭)**:开启后每次听写把录音和文字存在本机,审阅和纠正也追加记录,可以作为你自己的训练语料或评测集
- **连接复用与预热**:所有请求共用一组连接,按下快捷键时就把连接建好
- **菜单栏常驻**:点击图标弹出历史 popover,失焦自动收起
- **历史记录**:保留最近 500 条,存原始转写和最终文字,点一下复制
- **轻量**:原生 Tauri + Rust,不跑 Electron

## 快捷键

| 平台 | 按住键 |
|---|---|
| macOS | **Fn** |
| Windows | **Right Alt** |

## 安装

### macOS

1. 去 [Releases](https://github.com/Windy3f3f3f3f/vibetalking/releases) 下最新 `VibeTalking_*.dmg`
2. 打开 dmg → 把 VibeTalking 拖到 Applications
3. 从 Launchpad 启动。首次会弹两个授权:
   - **麦克风**:允许
   - **辅助功能**:系统设置 → 隐私与安全 → 辅助功能 → 勾选 VibeTalking(用于监听 Fn 键 + 合成粘贴)
4. 因为没做公证,首次启动可能被 Gatekeeper 拦,右键 App 选"打开"绕过一次即可

### Windows

1. 去 [Releases](https://github.com/Windy3f3f3f3f/vibetalking/releases) 下最新 `VibeTalking_*.msi`
2. 双击安装 → 从开始菜单启动
3. 首次录音时授权麦克风即可

## 配置

托盘图标右键 → 设置。

### 1. 转写后端 (ASR)

在「转写后端」里选模型:

| 选项 | 说明 |
|---|---|
| **Qwen3.5 Omni Flash**(默认) | 阿里云百炼多模态,快,中英混说效果好 |
| **Qwen3.5 Omni Plus** | 同系列更强档 |
| **Qwen3 ASR Flash** | 纯 ASR 模型 |
| **Gemini 4 Argon(OpenRouter)** | 任何收 `input_audio` 的 OpenAI 兼容接口,默认 OpenRouter 上的 Gemini 4 Argon;在国内要经代理 |
| **字节 OpenSpeech** | 旧的字节火山引擎录音识别大模型(仍保留) |

用 Qwen 系列时,在「DashScope / Qwen」卡片里填 **API Key**(阿里云百炼,[获取](https://bailian.console.aliyun.com/));Base URL 默认 `https://dashscope.aliyuncs.com/compatible-mode/v1`,也可把 key 留空、改读环境变量 `DASHSCOPE_API_KEY`。Omni Prompt 是转写时给模型的指令,可按需修改。

### 2. LLM 润色(可选)

「Refine(LLM 后处理)」卡片——这一步把任何 OpenAI 兼容的 chat completions 接口当后处理器,**用谁、用什么模型完全由你配置**。只要术语准确、不在乎口头填充词,可以不开,出字更快:

- **启用 refine**:勾上才会在转写后再过一遍 LLM
- **Base URL / Model / API Key**:填你自己的接口即可(OpenAI、自建 vLLM、各类聚合网关……)。默认是 DeepSeek 官方 API 的 `deepseek-flash`(V4.1 Flash,地址 `https://api.deepseek.com`),应用会自动关掉它的思考模式;国内直连约 0.8 秒,口头填充词和说错重说处理得最好。也可以换成任何 OpenAI 兼容接口
- API Key 留空时依次读环境变量 `DEEPSEEK_API_KEY`、`AIHUBMIX_API_KEY`、`OPENAI_API_KEY`;从程序坞启动的 app 读不到终端里的环境变量,建议直接填
- **Refine Prompt**:后处理提示词,可改,可一键恢复默认

### 3. 个人词典

「个人词典」卡片里每行写一个人名或术语;语音识别常听成的写法写在等号后面,用逗号隔开。新装时里面已经有一份开发者常用词表;老用户点「加入常用开发者词表」合并进来:

```text
SQLite = circle light
hydration mismatch = hydrogen mismatch
GRPO
vLLM
```

词典有四个用处:写进 Omni / Gemini 的转写提示词和 refine 的提示词;作为 context / 热词交给 Qwen3 ASR 和字节 OpenSpeech;转写和润色之后,把等号后面的写法直接换成前面的写法;三个字符以上、首字母之后带大写或数字的术语(vLLM、GRPO、Qwen3.5),大小写和空格写错的也会改回来。代码、路径和网址(带 `/ _ = ( ) :` 这类符号的英文串)不会被替换。不超过 30 个词时整份放进提示词;词多时 refine 只带这句话里提到的词。

在菜单栏历史里点一条转写右上角的 ✎,改正后点「保存纠正」,改动会被提议加进词典,勾选后点「加入词典」即可。

### 4. 审阅框与语料

默认按住 Fn 是直接粘贴。按住 **Option + Fn**(Windows 是 Shift + 右 Alt)时先弹出一个审阅框:文字出现在框里,改完按回车复制并关闭(设置里可以改成回车后直接粘贴),按 Esc 取消。历史弹窗底部也有「审阅」,打开最近一条继续改。框里改的差别会记下来。

「保存听写语料」默认关闭。开启后每次听写在数据目录的 `corpus/` 下留一份:录音(`corpus/audio/`)和一行 JSON(`corpus/index.jsonl`),含模型的原始输出、词典处理后的文字、最终文字、后端、耗时;审阅和纠正会再追加一行改动记录。只在本机,不会上传;录音总量超过 2 GB 时删除最旧的,文字保留。

### 5. 网络

「网络」里的代理一栏有三种填法:留空跟随系统代理(macOS 上 Clash 等开了系统代理即可);填 `direct` 完全直连;或者填 `http://127.0.0.1:7890` 这样的代理地址。只用百炼和 DeepSeek 时建议填 `direct`,两家都在国内,直连最快;用 OpenRouter 时国内要经代理。

### 字节 OpenSpeech(可选)

若用字节后端,在对应卡片填 App ID / Access Token / Resource ID / Language。去 [字节火山引擎语音服务](https://console.volcengine.com/speech/service/10011) 开通"录音文件识别大模型"获取凭证。

## 使用

按住快捷键 → 说话 → 松开 → 约 1 秒(开润色约 2 秒),文字自动粘到光标所在输入框。托盘图标会在录音时变橙。

菜单栏左键展开历史 popover:
- 单击条目复制到剪贴板
- 右上 ✎ 纠正这条转写,改动可以加进词典
- 右上 × 删除单条
- 底部"清空 / 设置 / 退出"

## 从源码构建

需要 Node 18+、Rust stable、npm。

```bash
cd app
npm install
npm run tauri dev      # 开发模式
npm run tauri build    # 出安装包,产物在 src-tauri/target/release/bundle/
cd src-tauri && cargo test --lib   # 词典、提示词、润色请求等单元测试,不调外部 API
```

## 技术栈

- [Tauri 2](https://tauri.app/) — 应用框架
- Rust — 后端(录音、HTTP、热键、剪贴板、ASR + refine 调用)
- TypeScript + Vite — 前端(popover / 设置页)
- 转写:Qwen3.5 Omni / Qwen3 ASR(阿里云百炼 DashScope)、字节 OpenSpeech,或任意收音频的 OpenAI 兼容接口
- 润色:DeepSeek V4.1 Flash,或任意 OpenAI 兼容 LLM

跨平台共享大部分代码,只有全局热键监听和粘贴键合成需要平台分支。

## License

MIT
