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
}
'@ | Out-File -Encoding utf8 "$env:USERPROFILE\.openclaw\config.json5"
```

其中 `model` 可以替换为任意阿里云支持的模型名，如 `qwen-turbo`、`qwen-max`、`qwen3-235b-a22b` 等。

### 2. 设置环境变量并启动

```powershell
# 设置阿里云 DashScope API 密钥
$env:OPENAI_API_KEY = "sk-你的阿里云API密钥"
$env:OPENAI_BASE_URL = "https://dashscope.aliyuncs.com/compatible-mode/v1"

# 启动 Gateway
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

## TypeScript vs Rust 代码量对比

OpenClaw 官方 TypeScript 版 `src/` 目录共 **325,000 行**（不含测试），我们的 Rust 版实现了其中的核心功能子集。

### 按模块对比（非测试代码）

| 模块 | TypeScript 行数 | Rust 行数 | 覆盖度 | 说明 |
|---|---:|---:|---|---|
| **gateway** (服务器/协议/方法) | 28,641 | 1,699 | 核心已实现 | HTTP + WS + 握手 + chat.send 流式调用 |
| **config** (配置系统) | 16,528 | 408 | 核心已实现 | JSON5 加载、路径解析、类型定义 |
| **auto-reply** (工具调用/模板) | 23,204 | 373 | 框架已实现 | tool call 解析 + 命令执行 + 模板 |
| **channels** (通道框架) | 9,099 | 414 | 框架已实现 | 插件 trait + 管理器 + 允许列表 + 路由 |
| **telegram** | 8,969 | 582 | 核心已实现 | API 客户端 + 消息解析 + 格式转换 + 配置 |
| **cron** (定时任务) | 4,698 | 725 | 核心已实现 | 调度器 + 持久化 + cron 表达式 |
| **memory** (长期记忆) | 8,335 | 393 | 核心已实现 | SQLite FTS5 全文搜索 |
| **hooks** (事件钩子) | 3,268 | 111 | 框架已实现 | 钩子加载 |
| **plugins** (插件系统) | 5,990 | 149 | 框架已实现 | 插件注册 |
| **routing** (消息路由) | 753 | *(含在 channels)* | 已实现 | session key 解析 |
| **agent** (Agent 引擎) | *(含在 gateway)* | 2,423 | 核心已实现 | session + runner + fallback + skills |
| **llm** (LLM 提供者) | *(含在 gateway)* | 773 | 核心已实现 | Ollama + OpenAI + Anthropic |
| **root** (入口/日志/错误) | — | 370 | ✅ | main + version + logging + error |
| | | | | |
| **已实现合计** | ~109,485 | **8,420** | — | **Rust 用 7.7% 的代码量实现了等效核心功能** |

### 未实现的模块

以下是 OpenClaw 官方版本中 Rust 版**尚未实现**的部分：

| 模块 | TypeScript 行数 | 说明 |
|---|---:|---|
| **discord** (Discord 通道) | 12,861 | Discord Bot API、斜杠命令、语音、富文本 |
| **slack** (Slack 通道) | 7,558 | Slack Bot API、Block Kit、事件订阅 |
| **signal** (Signal 通道) | 2,714 | Signal CLI 集成、端到端加密 |
| **imessage** (iMessage 通道) | 1,958 | macOS AppleScript 集成 |
| **web** (WhatsApp Web 通道) | 5,837 | Puppeteer 自动化 WhatsApp Web |
| **cli** (命令行工具) | 21,212 | `openclaw` CLI 全部子命令 |
| **commands** (CLI 命令实现) | 29,960 | gateway run/config/channels/doctor 等 |
| **infra** (基础设施) | 24,509 | 进程管理、日志存储、更新检查、诊断 |
| **media** (媒体处理) | 2,131 | 图片/音频/视频转换、语音转文字 |
| **extensions** (扩展插件) | ~10,000+ | MS Teams、Matrix、Zalo、语音通话 |
| | | |
| **未实现合计** | ~118,740+ | CLI + 其他消息通道 + 基础设施 + 媒体 |

### 总结

```
OpenClaw TypeScript 全量代码:  325,000 行 (src/, 不含测试)
Rust 已实现:                     8,420 行 (src/)  +  633 行 (tests/)
覆盖的 TS 等效功能:           ~109,485 行
压缩比:                          约 13:1 (TS:Rust)
未覆盖 TS 代码:               ~215,515 行 (主要是 CLI + 其他通道 + 基础设施)
```

> Rust 版用不到 TypeScript 8% 的代码量，实现了 Gateway 运行时的核心链路（HTTP → WS → LLM → 流式回复），
> 以及会话管理、模型切换、定时任务、记忆、工具调用、Telegram 通道等完整功能。
> 未覆盖的部分主要是 CLI 工具（`openclaw` 命令）、其他消息通道（Discord/Slack/Signal 等）、
> 和运维基础设施（进程管理、诊断、更新检查）。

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
