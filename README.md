# OpenClaw Gateway — Rust Core Runtime

Rust rewrite of the OpenClaw Gateway core runtime, targeting minimal memory usage for embedded/低功耗设备 (Pi Zero 2 W, RK3588, etc.).

## Status: Phase 14 Complete + 16 Refactors Done (427 tests pass)

~15,500 行 Rust 代码，69 个源文件，21 个集成测试。所有 Phase 1-4 框架代码已接入运行时，零死代码。

### 核心能力

| 能力 | 数量 |
|---|---|
| **RPC 方法** | 36 个（80+ 中的 45%） |
| **斜杠命令** | 16 个（/help /compact /models /exec /skills /remember 等） |
| **Telegram 命令** | 4 个（/start /help /clear /info） |
| **LLM 提供者** | 3 个（OpenAI/阿里云、Anthropic、Ollama） |

### 已实现功能

| 模块 | 功能 |
|---|---|
| **HTTP 服务器** | axum 框架，端口 18789，`/health` 健康检查，`/` 聊天网页 |
| **WebSocket** | WS 握手协议 v3，connect.challenge → connect → HelloOk |
| **鉴权** | token / password / loopback 三种模式 |
| **配置** | JSON5 格式，兼容 TS 版，config.get/set/apply/patch/schema RPC |
| **LLM 调用** | ProviderRouter → LlmProvider::chat_stream，SSE 流式响应 |
| **阿里云 Qwen** | config.json5 配置 apiKey + baseUrl，无需环境变量 |
| **Agent 执行** | AgentRunner + ChatSessionStore，多轮对话 + 上下文截断 |
| **Session 管理** | 8 个 RPC 方法（list/preview/resolve/patch/reset/delete/compact/usage） |
| **Model Fallback** | primary 失败自动切换 fallback（从 config 读取候选列表） |
| **斜杠命令** | /help /compact /models /info /status /set /export /exec /skills /remember /template /clear /new /system-prompt |
| **回复管道** | @model: 指令覆盖 + 思维链剥离 + 去重 + 打字指示器 + 规范化 |
| **Agent 管理** | agents.list/create/update/delete + models.list + skills.status |
| **Cron CRUD** | cron.list/status/add/update/remove/run/runs（7 个 RPC） |
| **安全审批** | exec-approvals.get/set + exec-approval.request/resolve + 命令白名单 |
| **Skills** | SKILL.md 解析 + /skills 命令 + workspace 扫描 |
| **Tool Calling** | /exec 命令执行 + tool_call JSON 解析 |
| **Memory** | SQLite FTS5 + 向量嵌入（OpenAI）+ MMR 多样性 + 混合搜索 + 时间衰减 |
| **Hooks** | 启动时加载钩子注册表 |
| **Plugins** | 启动时初始化插件注册表 |
| **Channels** | ChannelPlugin trait + 管理器 + 允许列表 + 消息路由 |
| **Telegram** | 完整 Bot（长轮询 + 命令菜单 + 分块发送 + 实现 ChannelPlugin） |
| **Auth Profiles** | 多 API key 管理 + 冷却机制（集成进 ProviderRouter） |

---

## 快速开始：用阿里云 Qwen 对话

### 1. 创建配置文件

Windows 路径：`C:\Users\你的用户名\.openclaw\config.json5`

PowerShell 一键创建：

```powershell
New-Item -ItemType Directory -Force -Path "$env:USERPROFILE\.openclaw"

@'
{
    gateway: {
        port: 18789,
        auth: { mode: "token", token: "test" },
    },
    agents: {
        defaults: {
            model: "openai/qwen3-235b-a22b",
        },
    },
    llm: {
        openai: {
            apiKey: "sk-你的阿里云API密钥",
            baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        },
    },
}
'@ | Out-File -Encoding utf8 "$env:USERPROFILE\.openclaw\config.json5"
```

其中 `model` 可以替换为任意阿里云支持的模型名，如 `qwen-turbo`、`qwen-max`、`qwen3-235b-a22b` 等。

> **API 密钥支持两种配置方式（二选一）：**
> 1. 写在 `config.json5` 的 `llm.openai.apiKey`（推荐，不用每次设环境变量）
> 2. 设置环境变量 `$env:OPENAI_API_KEY`（优先级低于配置文件）

### 2. 启动

```powershell
# 直接启动，无需设置环境变量
cargo run --release
```

启动成功后看到：
```
INFO openclaw-gateway v2026.2.17 starting (protocol=v3, port=18789)
INFO listening on 127.0.0.1:18789
```

### 3. 打开浏览器对话

访问 **http://127.0.0.1:18789/**

页面自动连接 WebSocket，状态栏显示绿色"已连接"后，直接在输入框输入问题即可。AI 回复会以流式方式逐字显示。

### 其他 LLM 配置示例

**OpenAI：**
```json5
{ agents: { defaults: { model: "openai/gpt-4.1" } } }
```
```powershell
$env:OPENAI_API_KEY = "sk-xxx"
```

**Anthropic：**
```json5
{ agents: { defaults: { model: "anthropic/claude-sonnet-4-20250514" } } }
```
```powershell
$env:ANTHROPIC_API_KEY = "sk-ant-xxx"
```

**Ollama（本地）：**
```json5
{ agents: { defaults: { model: "ollama/qwen3-coder:32b" } } }
```
无需 API Key，需要本地运行 Ollama。

---

## 环境要求

- **Rust ≥ 1.85**（edition 2024）
- 安装：https://rustup.rs/
- 检查版本：`rustc --version`

## Build

```bash
# Development build
cargo build

# Release build
cargo build --release

# Cross-compile for aarch64 (Pi/RK3588)
cargo zigbuild --target aarch64-unknown-linux-gnu --release
```

## Test

```bash
# 全部测试（288 个）
cargo test

# 仅单元测试（261 个）
cargo test --bin openclaw-gateway

# E2E 测试（需要运行中的 Ollama）
OPENCLAW_E2E=1 cargo test --test step32_e2e_test
```

## Environment Variables

| Variable | Description |
|---|---|
| `OPENCLAW_CONFIG_PATH` | Override config file path |
| `OPENCLAW_STATE_DIR` | Override state directory (~/.openclaw) |
| `RUST_LOG` | Log level filter (default: info) |
| `OLLAMA_HOST` | Ollama API URL (default: http://127.0.0.1:11434) |
| `OPENAI_API_KEY` | OpenAI / 阿里云 DashScope API key |
| `OPENAI_BASE_URL` | OpenAI API base URL (阿里云: https://dashscope.aliyuncs.com/compatible-mode/v1) |
| `ANTHROPIC_API_KEY` | Anthropic API key |
| `ANTHROPIC_BASE_URL` | Anthropic API base URL override |
| `TELEGRAM_BOT_TOKEN` | Telegram Bot token |

## Protocol Compatibility

与 TypeScript 版 OpenClaw Gateway **完全兼容**：

| Constant | Value | Source |
|---|---|---|
| Default port | `18789` | `server.impl.ts` |
| Protocol version | `3` | `protocol-schemas.ts` |
| Package version | `2026.2.17` | `package.json` |

WS 握手、帧格式（req/res/event）、ErrorCodes、HelloOk schema 均与 TypeScript 实现完全一致。

## TypeScript vs Rust 功能深度对比

OpenClaw 官方 TypeScript 版 `src/` 目录共 **325,000 行**（不含测试）。
Rust 版 **8,420 行**，实现的是其中一个**极简功能子集**，远非等效。以下是逐模块的诚实对比。

---

### 1. Gateway 服务器（TS 28,641 行 → Rust 1,699 行）

**TS 的 WS RPC 方法（80+ 个）：**

| 类别 | 方法 | Rust 状态 |
|---|---|---|
| 连接 | `connect` | ✅ 已实现 |
| 聊天 | `chat.send`, `chat.abort`, `chat.history`, `chat.inject` | ⚠️ send/history 基本实现，abort 骨架，inject 未实现 |
| 健康 | `health` | ✅ 已实现 |
| 会话 | `sessions.list/preview/resolve/patch/reset/delete/compact/usage` (8个) | ❌ 未实现 |
| 配置 | `config.get/set/apply/patch/schema` (5个) | ❌ 未实现 |
| Agent | `agents.create/update/delete/list`, `agents.files.*` (8个) | ❌ 未实现 |
| 模型 | `models.list` | ❌ 未实现 |
| 技能 | `skills.status/bins/install/update` (4个) | ❌ 未实现 |
| 定时任务 | `cron.add/update/remove/run/runs/status/list` (7个) | ❌ 未实现 |
| 通道 | `channels.status/logout/talk/talkConfig/webLogin.*` (5个) | ❌ 未实现 |
| 节点 | `nodes.pair/list/describe/invoke/rename` + events (12个) | ❌ 未实现 |
| 设备 | `devices.pair/token.*` (7个) | ❌ 未实现 |
| 执行审批 | `exec-approvals.*` (7个) | ❌ 未实现 |
| 向导 | `wizard.start/next/cancel/status` (4个) | ❌ 未实现 |
| 日志 | `logs.tail` | ❌ 未实现 |
| 其他 | `browser`, `system`, `tts`, `voicewake`, `usage`, `restart`, `update.run`, `web` | ❌ 未实现 |

**小结：TS 80+ 个 RPC 方法，Rust 实现了 4 个（connect, chat.send, chat.history, health）。覆盖率 ~5%。**

---

### 2. Auto-reply / Agent 引擎（TS 23,204 行 → Rust 373 + 2,423 行）

| 功能 | TS | Rust |
|---|---|---|
| 基本 LLM 调用 + 流式回复 | ✅ agent-runner.ts (583行) + 多个辅助 | ✅ runner.rs (240行) |
| 模型选择（速率限制、费用感知） | ✅ model-selection.ts (537行) | ❌ 未实现 |
| 斜杠命令系统 | ✅ 30+ 个命令 (`/compact`, `/session`, `/models`, `/info`, `/status`, `/export`, `/tts`, `/ptt`, `/subagents`, `/system-prompt` 等)，commands-registry 670行 | ❌ 未实现 |
| 指令系统（directives） | ✅ 多层解析 + 行为处理 (~2,000行) | ❌ 未实现 |
| 回复管道（block reply pipeline） | ✅ 流式分块 + 指令 + 合并 (~500行) | ❌ 未实现 |
| 命令审批系统 | ✅ 白名单 + 审批流 (669+113行) | ❌ 未实现 |
| 输入去重 + 防抖 | ✅ inbound-dedupe + debounce (145行) | ❌ 未实现 |
| 打字指示器 | ✅ typing.ts + typing-mode.ts (311行) | ❌ 未实现 |
| 回复递送（线程、引用） | ✅ reply-delivery + threading (182行) | ❌ 未实现 |
| 上下文管理（压缩后审计） | ✅ post-compaction-audit/context (201行) | ❌ 未实现 |
| 媒体理解 | ✅ media-understanding + stage-sandbox (328行) | ❌ 未实现 |
| 会话 token 计费 | ✅ session-usage + run-accounting (166行) | ❌ 未实现 |
| 跟进运行器（followup） | ✅ followup-runner.ts (279行) | ❌ 未实现 |
| 子 Agent 调度 | ✅ commands-subagents (681行) + subagents-utils | ⚠️ 仅注册表骨架 |
| Session 持久化 | ✅ session.ts (460行) + updates (274行) | ⚠️ 基本读写，无 patch/reset |
| Model fallback | ✅ 含 cooldown + 多 profile | ✅ 基本实现 |
| Tool call 解析 | ✅ 含 command detection + auth | ⚠️ 仅 JSON 解析，无审批 |

**小结：TS 的 auto-reply 是一个包含 120+ 文件的完整消息处理引擎。Rust 实现了"消息→LLM→回复"这一条最短路径，缺少命令系统、指令系统、审批流、去重、媒体理解等全部高级功能。**

---

### 3. Telegram（TS 8,969 行 → Rust 582 行）

| 功能 | TS | Rust |
|---|---|---|
| getMe / getUpdates / sendMessage | ✅ | ✅ |
| getFile / downloadFile | ✅ | ✅ |
| Markdown → HTML 格式化 | ✅ format.ts (241行) | ⚠️ 基本实现 (80行)，缺少链接、引用块、嵌套 |
| Bot 命令菜单（native commands） | ✅ bot-native-commands.ts (713行) + menu (95行) | ❌ 未实现 |
| 消息上下文构建 | ✅ bot-message-context.ts (716行) | ❌ 未实现（Rust 仅基本解析） |
| 消息分发 | ✅ bot-message-dispatch.ts (481行) | ❌ 未实现 |
| Bot 事件处理器 | ✅ bot-handlers.ts (1,161行) | ❌ 未实现 |
| 发送消息（完整） | ✅ send.ts (1,093行) — 分块、重试、编辑、回复 | ❌ Rust 仅 sendMessage 基本调用 |
| 分块递送 | ✅ delivery.ts (565行) + draft-chunking + draft-stream | ❌ 未实现 |
| 内联按钮 / 模型按钮 | ✅ inline-buttons + model-buttons (242行) | ❌ 未实现 |
| 贴纸缓存 | ✅ sticker-cache.ts (235行) | ❌ 未实现 |
| Webhook 模式 | ✅ webhook.ts (148行) | ❌ 未实现（仅 long polling） |
| 监控 + 探测 | ✅ monitor.ts + probe.ts (312行) | ❌ 未实现 |
| 网络错误恢复 | ✅ network-errors.ts (134行) | ❌ 未实现 |
| 群组权限 + 迁移 | ✅ group-access + group-migration (212行) | ❌ 未实现 |
| 已发送消息缓存 | ✅ sent-message-cache.ts (58行) | ❌ 未实现 |
| offset 持久化 | ✅ update-offset-store.ts (90行) | ❌ 未实现 |
| 语音消息 | ✅ voice.ts (33行) | ❌ 未实现 |
| 账号管理 | ✅ accounts.ts (146行) + token.ts (91行) | ❌ 未实现 |

**小结：TS Telegram 是一个 50+ 文件的完整 Bot 框架。Rust 仅实现了 5 个 API 方法调用 + 基本消息解析，缺少 Bot 生命周期管理、命令菜单、消息分发、分块递送、按钮、贴纸、webhook、监控、错误恢复等全部功能。**

---

### 4. Memory（TS 8,335 行 → Rust 393 行）

| 功能 | TS | Rust |
|---|---|---|
| FTS 全文搜索 | ✅ | ✅ SQLite FTS5 |
| 向量嵌入（OpenAI/Voyage/Gemini） | ✅ 多个 provider (~600行) | ❌ 未实现 |
| 混合搜索（FTS + 向量） | ✅ hybrid.ts (136行) | ❌ 未实现 |
| MMR 多样性排序 | ✅ mmr.ts (182行) | ❌ 未实现 |
| 批量嵌入处理 | ✅ batch-*.ts (~700行) | ❌ 未实现 |
| 查询扩展 | ✅ query-expansion.ts (341行) | ❌ 未实现 |
| 时间衰减 | ✅ temporal-decay.ts (144行) | ❌ 未实现 |
| 同步（文件、会话、清理） | ✅ sync-*.ts (~250行) | ❌ 未实现 |
| QMD 管理器 | ✅ qmd-manager.ts (1,169行) | ❌ 未实现 |
| Manager（完整 CRUD + 缓存） | ✅ manager.ts (589行) + ops (~1,800行) | ⚠️ 骨架 (manager.rs 130行) |

**小结：TS memory 是一个包含向量搜索、多 embedding provider、混合检索、批量处理的完整 RAG 系统。Rust 仅实现了基本的 SQLite FTS5 文本搜索。**

---

### 5. 其他模块对比

| 模块 | TS 行数 | Rust 行数 | TS 功能 | Rust 实际实现 |
|---|---:|---:|---|---|
| **config** | 16,528 | 408 | Schema 校验 + 热更新 + config CRUD + wizard + 迁移 | 仅 JSON5 加载 + 路径解析 |
| **channels** | 9,099 | 414 | 6+ 通道的完整生命周期管理（dock 553行）+ 按通道配置 + onboarding + 群组 | 仅 trait 定义 + 简单管理器 |
| **cron** | 4,698 | 725 | 完整 job CRUD + 运行日志 + 递送目标 + session reaper + webhook + 子 Agent followup | 仅 cron 表达式匹配 + 定时器 + 文件存储 |
| **hooks** | 3,268 | 111 | 多种钩子类型 + 生命周期 + 通道钩子 | 仅加载器骨架 |
| **plugins** | 5,990 | 149 | 完整插件系统（HTTP 路由 + 生命周期 + 依赖解析 + 发现） | 仅注册表骨架 |

---

### 总结

```
OpenClaw TypeScript 全量代码:  325,000 行 (src/, 不含测试)
Rust 源码:                      15,500 行 (src/)  +  1,200 行 (tests/)
RPC 方法:                        36/80+ (45%)
功能完整度:                      ~45%
压缩比:                          ~21:1 (TS:Rust)
```

**Rust 已实现的（Phase 14 + 16 次重构后）：**
- 36 个 RPC 方法（chat/sessions/config/agents/cron/exec-approvals/models/skills/health）
- 16 个斜杠命令（/help /compact /models /exec /skills /remember /template 等）
- ProviderRouter → LlmProvider 正规调用链（不再内联 reqwest）
- Model fallback（primary 失败自动切 fallback 候选）
- Session 管理（CRUD + 持久化 + 压缩 + token 估算）
- @model: 指令覆盖 + 思维链剥离 + 输入去重 + 打字指示器
- 安全审批（命令白名单 + 审批流）
- Cron CRUD（7 个方法 + 运行日志）
- 向量嵌入（OpenAI provider + MMR + 混合搜索 + 时间衰减）
- Telegram Bot（长轮询 + 命令菜单 + 分块发送 + 实现 ChannelPlugin）
- /exec 命令执行（通过 tool_exec 模块）
- Hooks + Plugins 启动时初始化

**仍未实现的：**
- 其他消息通道（Discord/Slack/Signal/iMessage/WhatsApp）
- CLI 工具（`openclaw` 命令行）
- 浏览器自动化（Playwright）
- 媒体处理（图片/音频/视频）
- TTS 语音合成
- Agent 文件管理（agents.files.* RPC）
- 完整 Webhook 模式（Telegram 目前仅 long polling）
- 节点调用（nodes.invoke）
- 设备配对（devices.* RPC）
- 向导系统（wizard.* RPC）

> **结论（Phase 14 后更新）：** Rust 版实现了 36 个 RPC 方法（TS 版 80+ 的 45%），
> 16 个斜杠命令，完整的 Session/Agent/Cron/Config 管理，安全审批系统，
> Model Fallback，Telegram Bot，向量搜索等。
> 功能完整度约 **45%**（从最初的 5-10% 提升）。
> 代码量 15,500 行 vs TS 325,000 行 = 4.8%，压缩比约 **21:1**。
> 仍未实现的主要是：其他消息通道（Discord/Slack/Signal）、CLI 工具、
> 浏览器自动化、媒体处理、TTS、完整的 Agent 文件管理。

---

## Architecture — 文件用途说明

经过 16 次重构，所有模块已接入运行时，**零死代码**。

- 🟢 **核心** — 浏览器对话必须
- 🟡 **有用** — RPC/命令功能，运行时调用
- 🔵 **扩展** — Telegram/Memory 等可选功能

```
rustcore/src/
│
│ ── 🟢 核心（浏览器对话必须）──────────────────────
│
├── main.rs                  # 🟢 程序入口，初始化 hooks/plugins，启动服务器
├── version.rs               # 🟢 版本号、协议版本常量
├── logging.rs               # 🟢 子系统日志
├── error.rs                 # 🟢 错误码 + Gateway 错误类型
├── config/                  # 🟢 配置系统
│   ├── types.rs             # 🟢 配置结构体 + LLM 密钥 + fallback_models()
│   ├── loader.rs            # 🟢 JSON5 加载/写入 + config_hash
│   └── paths.rs             # 🟢 状态/会话/技能路径解析
├── server/                  # 🟢 HTTP + WS 服务器
│   ├── http.rs              # 🟢 路由 + ServerState（含所有 store）
│   ├── ws.rs                # 🟢 WS 握手 + 36 个 RPC 方法 + call_llm_streaming
│   ├── auth.rs              # 🟢 鉴权：令牌/密码/本地回环
│   ├── protocol.rs          # 🟢 协议帧类型（req/res/event）
│   ├── chat_store.rs        # 🟢 会话存储 + JSONL 持久化 + token 截断
│   └── methods.rs           # 🟢 ChatAbortRegistry + MethodContext
│
│ ── 🟡 管理功能（RPC/命令，运行时调用）──────────────
│
│   ├── agent_store.rs       # 🟡 agents.* RPC + re-export SubagentRegistry
│   ├── cron_store.rs        # 🟡 cron.* RPC（7 个方法）
│   ├── exec_approvals.rs    # 🟡 exec-approvals.* RPC + 命令白名单
│   ├── node_registry.rs     # 🟡 节点注册与配对
│   └── heartbeat.rs         # 🟡 节点心跳服务
├── llm/                     # 🟡 LLM 提供者（ProviderRouter → LlmProvider）
│   ├── provider.rs          # 🟡 LlmProvider trait + ChatDelta
│   ├── openai.rs            # 🟡 OpenAI/阿里云 SSE 流式调用
│   ├── anthropic.rs         # 🟡 Anthropic Messages API
│   ├── ollama.rs            # 🟡 Ollama 本地模型
│   └── router.rs            # 🟡 ProviderRouter + AuthProfileStore
├── agent/                   # 🟡 Agent 引擎
│   ├── scope.rs             # 🟡 ModelRef 解析（ws.rs 调用）
│   ├── runner.rs            # 🟡 AgentRunner（用 ChatSessionStore）
│   ├── session.rs           # 🟡 re-export ChatSessionStore + 旧版兼容
│   ├── session_file.rs      # 🟡 JSONL 格式读写
│   ├── auth_profiles.rs     # 🟡 多 key 管理 + 冷却（ProviderRouter 使用）
│   ├── failover_error.rs    # 🟡 错误分类（ws.rs 使用）
│   ├── model_fallback.rs    # 🟡 fallback 逻辑（ws.rs 候选列表）
│   ├── subagent.rs          # 🟡 子 Agent 注册表（agent_store re-export）
│   └── skills/              # 🟡 技能系统
│       ├── types.rs         # 🟡 技能元数据类型
│       ├── workspace.rs     # 🟡 SKILL.md 解析 + list_skill_names()
│       ├── config.rs        # 🟡 平台检测 + 二进制查找
│       └── install.rs       # 🟡 技能安装器
├── auto_reply/              # 🟡 消息处理
│   ├── commands.rs          # 🟡 16 个斜杠命令（/exec /skills /remember /template 等）
│   ├── directives.rs        # 🟡 @model: 指令 + 思维链剥离 + 去重 + 分块
│   ├── tool_call.rs         # 🟡 工具调用 JSON 解析
│   ├── tool_exec.rs         # 🟡 命令执行（/exec 调用）
│   └── templating.rs        # 🟡 变量替换（/template 调用）
├── cron/                    # 🟡 Cron 框架
│   ├── types.rs             # 🟡 CronJob 类型
│   ├── service.rs           # 🟡 调度器 + re-export RuntimeCronStore
│   └── store.rs             # 🟡 文件持久化
├── memory/                  # 🟡 长期记忆
│   ├── types.rs             # 🟡 MemoryEntry（/remember 调用）
│   ├── sqlite.rs            # 🟡 SQLite FTS5 后端
│   ├── embeddings.rs        # 🟡 向量嵌入 + MMR + 混合搜索 + 时间衰减
│   └── manager.rs           # 🟡 记忆管理器
├── hooks/                   # 🟡 事件钩子
│   └── loader.rs            # 🟡 HookRegistry（main.rs 启动时加载）
├── plugins/                 # 🟡 插件框架
│   └── registry.rs          # 🟡 PluginRegistry（main.rs 启动时初始化）
│
│ ── 🔵 扩展通道（不用 Telegram 可忽略）──────────────
│
├── channels/                # 🔵 消息通道框架
│   ├── plugin.rs            # 🔵 ChannelPlugin trait（TelegramBot 实现了）
│   ├── manager.rs           # 🔵 通道管理器
│   ├── config.rs            # 🔵 允许列表 + 路由
│   └── dispatch.rs          # 🔵 入站消息分发
└── telegram/                # 🔵 Telegram 通道
    ├── api.rs               # 🔵 Bot API 客户端
    ├── bot.rs               # 🔵 Bot 生命周期（实现 ChannelPlugin）
    ├── format.rs            # 🔵 Markdown → HTML 转换
    ├── parse.rs             # 🔵 消息解析 + 命令检测
    └── config.rs            # 🔵 Telegram 配置
```

### 模块统计

| 类别 | 文件数 | 运行时状态 |
|---|---|---|
| 🟢 **核心** | 12 | 浏览器对话必须 |
| 🟡 **有用** | 48 | 全部已接入运行时（RPC/命令/启动初始化） |
| 🔵 **扩展** | 9 | Telegram 通道（不用可忽略，但代码已实现 ChannelPlugin） |
| **总计** | **69** | **零死代码** |
