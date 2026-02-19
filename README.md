# OpenClaw Gateway — Rust Core Runtime

Rust rewrite of the OpenClaw Gateway core runtime, targeting minimal memory usage for embedded/低功耗设备 (Pi Zero 2 W, RK3588, etc.).

## Status: Phase 4 Complete (288 tests pass)

~6,400 行 Rust 代码，45 个源文件，11 个集成测试。

### 已实现功能

| 模块 | 功能 |
|---|---|
| **HTTP 服务器** | axum 框架，端口 18789，`/health` 健康检查，`/` 聊天网页 |
| **WebSocket** | WS 握手协议 v3，connect.challenge → connect → HelloOk |
| **鉴权** | token / password / loopback 三种模式 |
| **配置** | JSON5 格式，兼容 TypeScript 版 |
| **LLM 调用** | Ollama（本地）、OpenAI、Anthropic，支持 SSE 流式响应 |
| **阿里云 Qwen** | 通过 OpenAI 兼容接口调用 DashScope |
| **Agent 执行** | 消息 → LLM → 流式回复，多轮会话 |
| **Session** | 内存 + JSONL 磁盘持久化（兼容 TS 版格式） |
| **Model Fallback** | primary 失败自动切换 fallback，冷却恢复机制 |
| **Skills** | SKILL.md 解析、安装（npm/brew/go/download）、prompt 注入 |
| **Tool Calling** | OpenAI / Anthropic 两种格式解析 + 命令执行 |
| **Cron** | 定时任务（cron 表达式、间隔、一次性） |
| **Memory** | SQLite FTS5 全文搜索长期记忆 |
| **Hooks** | 事件钩子加载 |
| **Plugins** | 插件注册框架 |
| **Channels** | 通道插件抽象 + 管理器 + 允许列表 + 消息路由 |
| **Telegram** | Bot API 客户端、消息解析、Markdown→HTML、配置 |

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
Rust 源码:                       8,420 行 (src/)  +  633 行 (tests/)
```

**Rust 实际实现了什么：**
- HTTP 服务器 + `/health` + 聊天网页
- WebSocket 握手（协议兼容）
- `chat.send` → 调用 OpenAI 兼容 API → 流式回复（**这是唯一真正端到端可用的功能**）
- 会话内存存储 + JSONL 持久化格式
- Model fallback 基本逻辑
- 各模块的类型定义和骨架代码

**Rust 没有实现的（即使在"已覆盖"的模块内）：**
- 80 个 RPC 方法中的 76 个
- 全部斜杠命令（/compact, /session, /models 等 30+ 个）
- 全部指令系统和回复管道
- 命令审批流
- 向量嵌入和混合搜索
- Telegram Bot 完整生命周期（命令菜单、分块递送、按钮、webhook、监控、错误恢复）
- 配置热更新和 Schema 校验
- 通道生命周期管理
- Cron 完整 CRUD 和运行日志
- 打字指示器、去重、防抖
- 媒体理解和 TTS
- 使用量计费

> **结论：** Rust 版实现了从"用户输入 → LLM 回复"这一条最短路径，
> 约占 TypeScript 版**功能完整度的 5-10%**。
> 代码行数比（8,420 vs 325,000 = 2.6%）看起来压缩了很多，
> 但主要原因是**大量功能根本没有实现**，而非 Rust 语言本身的压缩效果。
> 真正对等实现同样功能时，Rust 预计需要 TypeScript 行数的 50-70%（因为 Rust 更紧凑但类型系统更冗长）。

---

## Architecture

```
rustcore/src/
├── main.rs                  # Entry point + tokio runtime  程序入口，启动 tokio 异步运行时
├── version.rs               # Version constants  版本号、协议版本等常量
├── logging.rs               # Subsystem logger (tracing)  子系统日志，基于 tracing
├── error.rs                 # ErrorCodes + GatewayError  错误码 + Gateway 错误类型
├── config/                  # JSON5 config loader + types  配置加载与类型定义
│   ├── types.rs             # OpenClawConfig struct  配置结构体
│   ├── loader.rs            # JSON5 parsing + load_config()  JSON5 解析与加载
│   └── paths.rs             # State/session/workspace paths  状态/会话/工作区路径解析
├── server/                  # HTTP + WS server  HTTP 与 WebSocket 服务器
│   ├── http.rs              # Axum router + /health + / (chat UI) + /ws  路由：健康检查 + 聊天页面 + WS
│   ├── ws.rs                # WS handler + handshake + LLM streaming  WS 连接处理、握手、LLM 流式调用
│   ├── auth.rs              # Token/password/loopback auth  鉴权：令牌/密码/本地回环
│   ├── protocol.rs          # Frame types (req/res/event)  协议帧类型定义
│   ├── methods.rs           # RPC method handlers  RPC 方法处理器
│   ├── node_registry.rs     # Node registration + pairing  节点注册与配对
│   └── heartbeat.rs         # Node heartbeat service  节点心跳服务
├── agent/                   # Agent execution  Agent 执行引擎
│   ├── scope.rs             # ModelRef parsing + agent ID  模型引用解析与 Agent ID
│   ├── session.rs           # In-memory session store  内存会话存储
│   ├── session_file.rs      # JSONL session persistence  JSONL 会话持久化
│   ├── runner.rs            # Agent runner (LLM + session)  Agent 运行器（调用 LLM + 管理会话）
│   ├── auth_profiles.rs     # Multi-key management + cooldown  多密钥管理与冷却
│   ├── failover_error.rs    # Error classification for retry  错误分类（重试/切换/放弃）
│   ├── model_fallback.rs    # Model fallback with cooldown  模型自动降级与冷却恢复
│   ├── subagent.rs          # Subagent registry  子 Agent 注册表
│   └── skills/              # Skills system  技能系统
│       ├── types.rs         # Skill metadata types  技能元数据类型
│       ├── workspace.rs     # SKILL.md parser + prompt builder  SKILL.md 解析 + prompt 构建
│       ├── config.rs        # Platform detection + binary lookup  平台检测 + 二进制查找
│       └── install.rs       # Skill installer (npm/brew/go/download)  技能安装器
├── llm/                     # LLM providers  大模型提供者
│   ├── provider.rs          # LlmProvider trait + types  LLM 提供者 trait 与类型
│   ├── ollama.rs            # Ollama HTTP API  Ollama 本地模型接口
│   ├── openai.rs            # OpenAI Chat Completions  OpenAI / 阿里云兼容接口
│   ├── anthropic.rs         # Anthropic Messages API  Anthropic Claude 接口
│   └── router.rs            # Provider routing by model ref  按模型引用路由到提供者
├── auto_reply/              # Tool calling + templating  工具调用与模板引擎
│   ├── tool_call.rs         # OpenAI/Anthropic tool call parsing  工具调用 JSON 解析
│   ├── tool_exec.rs         # Command execution with timeout  命令执行（带超时）
│   └── templating.rs        # Variable replacement + reply prefix  变量替换与回复前缀
├── cron/                    # Scheduled tasks  定时任务
│   ├── types.rs             # CronEntry, schedule types  定时任务类型定义
│   ├── service.rs           # Cron scheduler + timer  调度器与定时器
│   └── store.rs             # Cron persistence  定时任务持久化
├── memory/                  # Long-term memory  长期记忆
│   ├── types.rs             # MemoryEntry, search types  记忆条目与搜索类型
│   ├── sqlite.rs            # SQLite FTS5 backend  SQLite 全文搜索后端
│   └── manager.rs           # Memory manager  记忆管理器
├── hooks/                   # Event hooks  事件钩子
│   └── loader.rs            # Hook loader  钩子加载器
├── plugins/                 # Plugin framework  插件框架
│   └── registry.rs          # Plugin registry  插件注册表
├── channels/                # Messaging channel framework  消息通道框架
│   ├── plugin.rs            # ChannelPlugin trait + ChannelId  通道插件 trait 与通道 ID
│   ├── manager.rs           # Channel manager (register/start/stop)  通道管理器
│   ├── config.rs            # Allowlist + routing + reply prefix  允许列表 + 路由 + 回复前缀
│   └── dispatch.rs          # Inbound message dispatch  入站消息分发
└── telegram/                # Telegram channel  Telegram 通道
    ├── api.rs               # Bot API client (getMe/getUpdates/sendMessage)  Telegram Bot API 客户端
    ├── format.rs            # Markdown → Telegram HTML converter  Markdown 转 Telegram HTML
    ├── parse.rs             # Update parsing + command detection  消息解析与命令检测
    └── config.rs            # Telegram config + allowlist  Telegram 配置与允许列表
```
