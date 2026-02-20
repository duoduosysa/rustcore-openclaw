# OpenClaw Gateway — Rust Core Runtime

Rust rewrite of the OpenClaw Gateway core runtime, targeting minimal memory usage for embedded/低功耗设备 (Pi Zero 2 W, RK3588, etc.).

## Status: Phase 1+2+3+4 Complete + WASM Plugin System + Gateway Infra + 双端口 Admin UI (667 tests pass)

~29,000 行 Rust 代码 + 6 个 HTML 模板，134 个源文件，43 个内置 skills，667 个测试。Phase 1（协议对齐）+ Phase 2（管道补全）+ Phase 3（子系统补全）+ Phase 4（精度补全 + 通道完善）+ Phase 5（UI 集成 + Admin UI + ClawHub 集成）全部完成。

### 核心数字

| 维度 | TypeScript 原版 | Rust 版 | 覆盖率 |
|---|---|---|---|
| **源代码** | ~325,000 行 | ~29,000 行 | 8.9%（压缩比 11:1） |
| **RPC 方法** | 91 个 | **91 个** | 100% ✨ |
| **斜杠命令** | 21 个 | **21 个** | 100% ✨ |
| **指令** | 4 个 (@model/@thinking/@verbose/@lane) | **4 个** | 100% ✨ |
| **消息通道** | 7 固化 + 37 插件 | **7 固化**（Web/Telegram/Discord/Slack/Signal/iMessage/WhatsApp）+ 3 WASM | 100% 固化 ✨ |
| **LLM 提供者** | 3+ | 3（OpenAI/阿里云、Anthropic、Ollama） | 100% |
| **工具调用** | web_search + 20+ 工具 | web_search + 通用 tool_call 循环 (max 30 轮) + **插件工具 fallback** | ~15% |
| **WASM 插件** | 37 个 TS 扩展 | 3 个 Rust WASM 插件 + **wasmtime 真实集成** | 8% |
| **Gateway 基础设施** | 22 个模块 | **22 个模块** | 100% ✨ |
| **HTTP 端点** | 10+ | **8 个** (/health, /ws, /, /hooks/{name}, /v1/chat/completions, /v1/responses, /probe, /static) | 80% ✨ |
| **测试** | ~800+ | **667** | ~83% ✨ |
| **内置 Skills** | 52 个 | **43 个**（通用 CLI skills） | 83% |
| **Admin UI** | 无 | **Rust SSR（askama）** — 双端口，ClawHub 搜索/安装/详情 | 新增 ✨ |

### 已实现的 91 个 RPC 方法（100%）

| 类别 | 方法 | 覆盖率 |
|---|---|---|
| **chat** | `chat.send` `chat.history` `chat.abort` | 3/4 (75%) |
| **sessions** | `sessions.list/preview/resolve/patch/reset/delete/compact/usage` | 8/10 (80%) |
| **config** | `config.get` `config.set` `config.schema` | 3/5 (60%) |
| **agents** | `agents.list/create/update/delete` + **files.list/get/set** + **identity.get** | 8/9 (89%) |
| **models/skills** | `models.list` `skills.status` `skills.bins` + **skills.install/update** | 5/5 (100%) ✨ |
| **cron** | `cron.list/status/add/update/remove/run/runs` | 7/7 (100%) |
| **exec-approvals** | `exec-approvals.get/set` `exec-approval.request/resolve` + **node.get/set + waitDecision** | 7/7 (100%) ✨ |
| **connect/health** | `connect.challenge` `health` | 2/2 (100%) |
| **channels** | `channels.status` `channels.logout` | 2/2 (100%) |
| **logs** | `logs.tail` | 1/1 (100%) |
| **usage** | `usage.status` `usage.cost` | 2/2 (100%) |
| **tts** | `tts.status/enable/disable/convert/setProvider/providers` | 6/6 (100%) |
| **wizard** | `wizard.start/next/cancel/status` | 4/4 (100%) |
| **node** | `node.pair.request/list/approve/reject/verify` `node.rename/list/describe/invoke/invoke.result/event` | 11/11 (100%) |
| **device** | `device.pair.list/approve/reject` `device.token.rotate/revoke` | 5/5 (100%) |
| **talk** | `talk.config` `talk.mode` | 2/2 (100%) |
| **browser** | `browser.request` (stub) | 1/1 (100%) |
| **voicewake** | `voicewake.get` `voicewake.set` | 2/2 (100%) |
| **update** | `update.run` (stub) | 1/1 (100%) |
| **system** ✨ P4 | `send` `agent` `agent.wait` `wake` `last-heartbeat` `set-heartbeats` `system-presence` `system-event` `sessions.resolve` | 9/9 (100%) |

### 已实现的 21 个斜杠命令 ✨

`/help` `/compact` `/models` `/info` `/status` `/set` `/export` `/exec` `/skills` `/remember` `/template` `/clear` `/new` `/system-prompt` `/session` + **`/agents`** **`/cron`** **`/tts`** **`/wake`** **`/login`** (全部 21 个，与 TS 版一致)

### 功能模块状态

| 模块 | 功能 | 完整度 |
|---|---|---|
| **HTTP + WS 服务器** | axum + CORS + /health + / + /ws + /hooks/{name} + /v1/chat/completions + **/v1/responses** | **95%** ✨ |
| **鉴权** | token / password / loopback + **auth rate limiting** | 100% ✨ |
| **LLM 调用链** | ProviderRouter → chat_stream + **timeout 保护** + **多模态 images** | **85%** ✨ |
| **Agent 执行** | AgentRunner + **per-session/per-channel 选择** + files RPC | **70%** ✨ |
| **Model Fallback** | primary 失败自动切换 + **ModelCooldownTracker** | **85%** ✨ |
| **Session 管理** | 8 个 RPC + JSONL 持久化 + 压缩 + token 估算 + **agent_id meta** | 80% |
| **配置** | JSON5 加载，config.get/set/schema + **timezone** | 65% |
| **回复管道** | @model + **@thinking + @verbose** + 思维链剥离 + typing | **60%** ✨ |
| **Web Search** | 博查 Bocha API + 通用 tool_call 循环 (max 5 轮) | **80%** ✨ |
| **时间戳注入** | `[DOW YYYY-MM-DD HH:MM TZ]` + **时区配置** | **95%** ✨ |
| **Cron** | 7 个 RPC（CRUD 完整，但 run 不实际执行任务） | 85% |
| **安全审批** | 白名单匹配 + 审批流（缺 waitDecision、节点审批） | 57% |
| **Telegram** | Bot + **dispatch 接通** + 4 命令 + ChannelPlugin | **60%** ✨ |
| **Memory** | SQLite FTS5 + 向量嵌入引擎 + MMR + 聊天自动召回 | 40% |
| **Skills** | SKILL.md 解析 + /skills 列表 + prompt 注入 | 50% |
| **Hooks / Plugins** | WASM 插件 + Hook 事件 + **dispatch 中 trigger_hook** + **registerGatewayMethod 动态派发** ✨ | **75%** ✨ |
| **连接健壮性** ✨ | **ping/pong + graceful shutdown + CORS + broadcast_to_conn_ids** | **90%** |
| **RPC 鉴权** | scope/role 粒度控制（5 个 scope + method set 匹配） | 100% |
| **Config 热重载** | 文件轮询 + mtime/hash 变化检测 + watch 广播 | 100% |
| **通道健康监控** | 定时轮询通道状态 + 变化事件 | 100% |
| **LAN 发现** | UDP 多播 beacon + mDNS/Bonjour 广告 | 100% |
| **Tailscale** | CLI 状态检测 + serve/funnel 暴露 + 清理 | 100% |
| **模型目录** | OpenAI/Ollama API 拉取 + Anthropic 硬编码 + TTL 缓存 | 100% |
| **维护定时器** | tick keepalive + dedupe eviction | 100% |

### Phase 4 新增 ✨

- **91/91 RPC 方法**：+14 个（send/agent/wake/heartbeat/skills/exec-approvals/sessions.resolve）
- **精确 token 计数**：tiktoken-rs cl100k_base 替换 4char/token 估算
- **device 签名认证**：Ed25519 公钥签名验证（`device_auth.rs`）
- **CSP headers + static files**：Content-Security-Policy middleware + axum ServeDir
- **7 个固化通道**：Discord（REST API）、Slack（Web API）、Signal（signal-cli JSON-RPC）、iMessage（AppleScript）、WhatsApp（Cloud API）
- **ChannelPlugin 接口补全**：probe/on_message/on_ready
- **通道路由**：allowlist + agent_override 接入 dispatch pipeline
- **registerTool 接入 tool_call 循环**：插件工具 fallback dispatch
- **exec-approval waitDecision**：真实异步等待 + tokio::sync::Notify
- **PresenceStore**：真实 presence 管理 + system-presence/system-event
- **sessions.resolve**：从 chat_store 真实解析 session/agent/model
- **config 热重载**：3 个真实 subscriber（provider_router/agent_store/plugin_auto_enable）
- **config 迁移**：4 条 legacy 格式自动升级规则
- **config 校验**：port/auth/agents 验证
- **wasmtime 真实集成**：Engine + Module::from_binary 编译验证 + export 检查
- **@lane 指令**：lane 并发控制指令解析
- **tool_call 轮次**：5→30（匹配 TS GLOBAL_CIRCUIT_BREAKER_THRESHOLD）
- **Gateway 基础设施 22/22**：+session_key +lanes +ws_logging +restart_sentinel

### Phase 5 新增 ✨

- **双端口 UI 架构**：原生 SPA（Port 18790）+ Rust SSR Admin UI（Port 18800）
- **Admin UI（askama SSR）**：仪表盘 + 本地 skill 管理 + ClawHub 搜索/安装/详情 + 配置编辑
- **ClawHub 集成**：`clawhub.ai` API（搜索 + 详情 + ZIP 下载解压）
- **Skill 详情页**：⭐ Stars、⬇️ Downloads、💬 Comments、作者头像、SKILL.md 原文、一键安装
- **43 个内置 Skills**：`rust-embed` 编译时嵌入，首次启动释放到 workspace/skills/
- **Workspace 管理**：SOUL.md/IDENTITY.md/USER.md 等模板文件自动释放 + prompt 注入
- **SPA 路由 fallback**：刷新 /chat、/skills 等路径时返回 index.html
- **WebSocket 路径修正**：注入脚本将 SPA 默认 URL 修正为 `/ws`
- **Config 路径优化**：exe 同目录 > ~/.openclaw/（方便用户修改）
- **exe 体积优化**：strip + LTO + codegen-units=1 + opt-level=z
- **默认端口**：18789 → 18790（避免与官方 TS 版冲突）

### 尚未实现

- **34 个插件通道按需移植** — 仍是 3 个 WASM stub（Matrix/Zalo/Voice Call）
- CLI 薄壳（见下方 CLI 章节）
- 媒体理解、日志流、Web 登录

---

## 双端口 UI 架构

Rust 版 Gateway 运行**两个 HTTP 服务器**：

| 端口 | UI | 技术 | 说明 |
|---|---|---|---|
| **Port** (默认 18790) | OpenClaw 原生 Control UI | SPA (Lit+Vite) 嵌入二进制 | 官方 SPA，支持聊天、Skills、Config 等 |
| **Port + 10** (默认 18800) | 自定义管理 UI | Rust SSR (askama 模板) | 轻量管理页面，ClawHub 搜索/安装/配置编辑 |

### 原生 Control UI（Port 18790）

使用官方 TS 版 Lit+Vite SPA 编译后的静态文件，通过 `rust-embed` 嵌入到 Rust 二进制中。

**工作原理：**
- `ui-dist/` 目录存放编译后的 SPA 产物（index.html、CSS、JS、favicon 等）
- `rust-embed` 在编译时将所有文件作为字节数组打包进 exe
- `embedded_ui.rs` 提供 HTTP handler，自动检测 MIME 类型，带缓存头
- SPA 路由 fallback：刷新 `/chat`、`/skills` 等路径时自动返回 `index.html`
- WebSocket 路径自动修正：注入脚本将 SPA 默认的 `ws://host:port` 修正为 `ws://host:port/ws`

**更新 UI：**
```powershell
# 1. 在 TS 项目的 ui/ 目录构建
cd ui && npm install && npm run build

# 2. 复制到 Rust 项目
Remove-Item -Recurse -Force rustcore/ui-dist
Copy-Item dist/control-ui rustcore/ui-dist -Recurse

# 3. 重新编译 Rust（rust-embed 自动嵌入新文件）
cd rustcore && cargo build --release
```

### 自定义管理 UI（Port 18800）

纯 Rust 服务端渲染（SSR），零前端依赖，使用 `askama` 模板引擎。

**页面功能：**

| 路径 | 功能 |
|---|---|
| `GET /` | 仪表盘：skill 数量、端口信息、快速操作 |
| `GET /skills` | 本地已安装 skill 列表，支持过滤和删除 |
| `GET /skills/search?q=xxx` | 搜索 ClawHub 在线注册中心，一键安装 skill |
| `GET /skills/detail?slug=xxx` | skill 详情页：⭐/下载/评论数 + SKILL.md 内容 + 作者信息 |
| `POST /skills/install` | 从 ClawHub 下载 SKILL.md（ZIP 解压）到 workspace/skills/ |
| `POST /skills/delete` | 删除已安装的 skill |
| `GET /config` | 查看/编辑 config.json5 |
| `POST /config/save` | 保存配置文件 |

**相关文件：**
- `src/admin/mod.rs` — 路由 + 7 个 handler
- `src/admin/clawhub.rs` — ClawHub API 客户端（搜索 + 详情 + ZIP 下载解压）
- `templates/admin/*.html` — 6 个 askama 模板（base、dashboard、skills_local、skills_search、skill_detail、config）

**ClawHub 集成（`clawhub.ai` API）：**
- **搜索**：`GET /api/search?q=xxx` — 向量语义搜索，点击 skill 名称进入详情
- **详情**：`GET /api/skill?slug=xxx` — 显示 ⭐ Stars、⬇️ Downloads、💬 Comments、作者信息
- **下载**：`GET /api/download?slug=xxx` — 返回 ZIP，自动解压提取 SKILL.md
- 搜索结果显示"已安装"标记，避免重复安装
- 详情页提供"在 ClawHub 查看（含评论）"链接

---

## 配置文件与 Workspace

### config.json5 查找优先级

1. `OPENCLAW_CONFIG_PATH` 环境变量
2. **exe 同目录下的 `config.json5`**（推荐，方便用户修改）
3. `~/.openclaw/config.json5`（默认）

### Workspace 目录

Workspace 存放 agent 人格文件和 skills，首次启动自动创建：

```
openclaw-gateway.exe        ← 主程序
config.json5                ← 配置（exe 旁边）
workspace/                  ← 首次启动自动创建
  ├── AGENTS.md             ← agent 指令
  ├── SOUL.md               ← agent 人格
  ├── IDENTITY.md           ← 身份信息
  ├── USER.md               ← 用户信息
  ├── TOOLS.md              ← 工具说明
  └── skills/               ← 43 个内置 skill（自动释放）
      ├── github/SKILL.md
      ├── weather/SKILL.md
      └── ...
```

**特性：**
- 模板文件（SOUL.md 等）内嵌在二进制中，首次启动释放到 workspace/
- 43 个通用 bundled skills 同样内嵌，首次启动释放到 workspace/skills/
- **已有文件不会被覆盖** — 用户修改后的内容安全
- Workspace 文件自动注入到 AI 系统 prompt 中

### Skills 系统

Skill 本质上是写给 AI 看的说明书（`SKILL.md`），告诉 AI 如何使用某个 CLI 工具。

**43 个内置 skill 涵盖：**
- **开发工具**：github、coding-agent、gh-issues、tmux
- **生产力**：notion、obsidian、trello、things-mac、himalaya（邮件）
- **媒体**：video-frames、openai-image-gen、songsee、gifgrep
- **智能家居**：openhue、sonoscli、eightctl
- **AI/LLM**：gemini、oracle、summarize、openai-whisper
- **通信**：wacli（WhatsApp）、slack、discord
- **其他**：weather、1password、goplaces、spotify-player 等

**获取更多 skill：**
- 管理 UI 搜索安装：访问 `http://127.0.0.1:18800/skills/search`
- ClawHub CLI：`npx clawhub search "xxx"` → `npx clawhub install my-skill`
- 手动创建：在 `workspace/skills/<name>/SKILL.md` 创建文件

---

## CLI 薄壳（规划）

Rust 版 CLI 设计为 **Gateway 的管理工具**，不复制 TS 版 `--local` 嵌入式模式。所有 AI 调用走 Gateway RPC。

**架构：** 一个 exe，通过子命令区分模式：

```
openclaw-gateway.exe                        → 默认启动 Gateway 服务（双击/无参数）
openclaw-gateway.exe gateway run            → 显式启动 Gateway
openclaw-gateway.exe config get <key>       → 读配置
openclaw-gateway.exe config set <key> <val> → 写配置
openclaw-gateway.exe status                 → 查 Gateway 状态（RPC）
openclaw-gateway.exe agent -m "hello"       → 发消息（RPC）
openclaw-gateway.exe setup                  → 初始化配置文件
```

**命令分类：**

| 类型 | 说明 | 实现方式 |
|---|---|---|
| **RPC 命令** | 通过 HTTP/WS 调 Gateway API | 构造 JSON → 发请求 → 格式化输出 |
| **本地命令** | 不依赖 Gateway 运行 | 直接读写 `~/.openclaw/` 文件 |

### TS 版完整 CLI 命令清单（50+ 子命令）

以下为 TS 版全部 CLI 命令，按类型分组标注 Rust 版实现优先级：

#### 核心命令（coreEntries）

| 命令 | 描述 | 类型 | 优先级 |
|---|---|---|---|
| `setup` | 初始化 ~/.openclaw 配置和 agent 工作区 | 本地 | 🔴 高 |
| `onboard` | 交互式引导向导 | 本地 | 🟡 中 |
| `configure` | 交互式配置向导（凭证、通道、网关） | 本地 | 🟡 中 |
| `config` | config get/set/unset（非交互） | 本地 | 🔴 高 |
| `doctor` | 健康检查 + 修复 | 本地+RPC | 🟡 中 |
| `dashboard` | 打开控制台 UI | 本地 | 🟢 低 |
| `reset` | 重置本地配置/状态 | 本地 | 🟡 中 |
| `uninstall` | 卸载网关服务 + 本地数据 | 本地 | 🟢 低 |
| `message` | 发送/读取/管理消息（12 个子命令） | RPC | 🟡 中 |
| `memory` | 搜索和重建索引 | RPC | 🟢 低 |
| `agent` | 执行一次 agent 对话 | RPC | 🔴 高 |
| `agents` | 管理 agent（list/add/delete/set-identity） | RPC | 🔴 高 |
| `status` | 通道健康 + 会话摘要 | RPC | 🔴 高 |
| `health` | 获取 Gateway 运行状态 | RPC | 🔴 高 |
| `sessions` | 列出会话 | RPC | 🔴 高 |
| `browser` | 管理内置浏览器 | 本地 | 🟢 低 |

#### 子 CLI 命令（subCliEntries）

| 命令 | 描述 | 类型 | 优先级 |
|---|---|---|---|
| `gateway` | 运行/检查/查询 Gateway | 本地+RPC | 🔴 高 |
| `daemon` | Gateway 系统服务管理（legacy） | 本地 | 🟢 低 |
| `logs` | 通过 RPC 查看 Gateway 日志 | RPC | 🟡 中 |
| `system` | 系统事件、心跳、presence | RPC | 🟡 中 |
| `models` | 发现/扫描/配置模型 | RPC | 🟡 中 |
| `approvals` | exec 审批管理 | RPC | 🟡 中 |
| `nodes` | Gateway 节点配对与管理 | RPC | 🟡 中 |
| `devices` | 设备配对 + token 管理 | RPC | 🟡 中 |
| `node` | 运行无头节点宿主服务 | 本地 | 🟢 低 |
| `sandbox` | 管理沙箱容器 | 本地 | 🟢 低 |
| `tui` | 终端 UI（连接 Gateway） | RPC | 🟢 低 |
| `cron` | Cron 定时任务管理 | RPC | 🟡 中 |
| `dns` | DNS 辅助（Tailscale + CoreDNS） | 本地 | 🟢 低 |
| `docs` | 搜索在线文档 | 本地 | 🟢 低 |
| `hooks` | 管理 agent hooks | RPC | 🟡 中 |
| `webhooks` | Webhook 辅助 | RPC | 🟢 低 |
| `qr` | iOS 配对二维码 | 本地 | 🟢 低 |
| `acp` | Agent Control Protocol 工具 | RPC | 🟢 低 |
| `pairing` | 安全 DM 配对 | RPC | 🟡 中 |
| `plugins` | 管理插件和扩展 | RPC+本地 | 🟡 中 |
| `channels` | 管理聊天通道 | RPC | 🟡 中 |
| `directory` | 联系人/群组 ID 查询 | RPC | 🟢 低 |
| `security` | 安全工具和配置审计 | 本地 | 🟢 低 |
| `skills` | 列出/检查可用技能 | RPC | 🟡 中 |
| `update` | 更新 OpenClaw | 本地 | 🟢 低 |
| `completion` | 生成 shell 补全脚本 | 本地 | 🟢 低 |

#### message 子命令（12 个）

| 子命令 | 描述 |
|---|---|
| `message send` | 发送文本/媒体消息 |
| `message broadcast` | 广播消息到多个目标 |
| `message poll` | 创建投票（Discord） |
| `message react` / `unreact` | 添加/移除消息反应 |
| `message read` / `edit` / `delete` | 读取/编辑/删除消息 |
| `message pin` / `unpin` | 置顶/取消置顶 |
| `message permissions` | 查询通道权限 |
| `message search` | 搜索消息 |
| `message thread` | 线程管理 |
| `message emoji` / `sticker` | Emoji/贴纸管理 |
| `message discord-admin` | Discord 管理操作 |

### Rust CLI 实现计划

**第一批（~2000 行，覆盖日常使用）：**
- `gateway run` — 启动 Gateway（现有 main.rs 逻辑）
- `setup` — 生成初始 `~/.openclaw/config.json5`
- `config get/set` — 读写配置
- `status` / `health` — 查询 Gateway 状态
- `agent -m "..."` — 发送消息（RPC）
- `sessions` — 列出会话

**第二批（按需添加）：**
- `agents list/add/delete`
- `channels status`
- `models list`
- `logs`
- `cron list/add/remove`

**不计划实现（TS 历史遗留）：**
- `agent --local` 嵌入式模式
- 交互式终端向导（onboard/configure 的 TUI 部分）
- `daemon` 旧版别名
- `clawbot` 旧版别名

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

### 1b. 启用联网搜索（可选）

在 `config.json5` 中添加 `tools` 配置段：

```json5
{
    // ... 上面的 gateway/agents/llm 配置 ...
    tools: {
        webSearch: {
            apiKey: "你的博查API密钥",  // https://open.bochaai.com 注册获取
        },
    },
}
```

启用后，AI 会自动判断是否需要联网搜索（如天气、新闻、实时信息等）。
搜索使用 [博查 Bocha Web Search API](https://open.bochaai.com)（`/v1/web-search`）。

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
# 全部测试（508 个：390 unit + 118 integration）
cargo test

# 仅单元测试（390 个，含 16 个插件框架测试）
cargo test --bin openclaw-gateway

# 插件 crate 测试（24 个）
cd extensions/matrix && cargo test
cd extensions/zalo && cargo test
cd extensions/voice-call && cargo test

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
| `BOCHA_API_KEY` | 博查 Web Search API key（也可配在 config.json5 tools.webSearch.apiKey） |

## Protocol Compatibility

与 TypeScript 版 OpenClaw Gateway **完全兼容**：

| Constant | Value | Source |
|---|---|---|
| Default port | `18789` | `server.impl.ts` |
| Protocol version | `3` | `protocol-schemas.ts` |
| Package version | `2026.2.17` | `package.json` |

WS 握手、帧格式（req/res/event）、ErrorCodes、HelloOk schema 均与 TypeScript 实现完全一致。

## TypeScript vs Rust 功能深度对比

> 详细的逐函数、逐协议对比见 [`COMPARISON.md`](COMPARISON.md)。以下是摘要。

### chat.send 消息发送流程对比

TypeScript 版 chat.send 有 **16 个步骤**（~2000 行），Rust 版 `dispatch_inbound_message` 现在有 **16 个步骤**（~400 行）：

| 步骤 | TypeScript | Rust | 状态 |
|---|---|---|---|
| 输入清洗（XSS、长度、格式） | ✅ | ✅ `sanitize_message_input` | 实现 |
| Stop 命令检测 | ✅ | ✅ `is_stop_command` | 实现 |
| 幂等去重（idempotencyKey） | ✅ | ✅ `DedupeCache` | 实现 |
| MsgContext 构建 + 时间戳注入 | ✅ | ✅ `[DOW YYYY-MM-DD HH:MM UTC]` 前缀 → `body_for_agent` → LLM | 实现 |
| Agent 选择 | ✅ | ✅ `resolve_default_agent_id` | 实现 |
| Hooks 触发（message_received） | ✅ | ✅ trigger_hook (received+replied) | 实现 |
| 斜杠命令分发 | ✅ 21 个 | ✅ 21 个 | 100% |
| 指令解析（@model/@thinking/@verbose/@lane） | ✅ | ✅ 4 个指令全部实现 | 100% |
| 重复输入检测 | ✅ | ✅ `is_duplicate` | 实现 |
| 系统 prompt（agent prompt + skills 注入 + memory 召回） | ✅ | ✅ config prompt + skills + SQLite FTS5 | 实现 |
| 上下文截断 | ✅ 精确 token | ✅ tiktoken cl100k_base | 精确 |
| Model fallback | ✅ 含冷却 | ✅ ModelCooldownTracker | 100% |
| LLM 流式调用 | ✅ | ✅ ProviderRouter → LlmProvider | 一致 |
| Tool calling 循环（检测→审批→执行） | ✅ max 30 | ✅ max 30 + 插件工具 fallback | 实现 |
| 思维链剥离 + 回复规范化 | ✅ | ✅ | 一致 |
| Session 持久化 + dedup 缓存 | ✅ | ✅ JSONL + DedupeCache | 实现 |

### 按模块的代码行数对比

| 模块 | TS 行数 | Rust 行数 | TS 功能 | Rust 状态 |
|---|---:|---:|---|---|
| **gateway/server** | 28,641 | ~6,000 | 91 个 RPC + 协议 + 握手 | 77 个 RPC |
| **auto-reply** | 23,204 | ~2,000 | 120+ 文件的消息引擎 | dispatch pipeline（16 步）+ 命令 + 指令 + 工具调用 |
| **telegram** | 8,969 | ~800 | 50+ 文件的 Bot 框架 | 基础 Bot（API + polling + ChannelPlugin） |
| **memory** | 8,335 | ~600 | 向量搜索 + RAG + 多 provider | FTS5 + 嵌入引擎（未接入聊天） |
| **config** | 16,528 | ~400 | schema + 热更新 + wizard + 迁移 | JSON5 加载 + get/set/schema |
| **channels** | 9,099 | ~800 | 10 通道生命周期 | ChannelPlugin trait + Telegram + Discord/Slack/Signal stub |
| **agents** | 9,000+ | ~600 | 文件管理 + 工作区 + 多 agent | CRUD + scope + runner |
| **cron** | 4,698 | ~700 | CRUD + 调度执行 + 递送 + reaper | CRUD（不实际执行） |
| **security** | 2,100+ | ~300 | 沙箱 + 路径安全 + 审批流 | 白名单 + 审批请求/解决 |
| **hooks** | 3,268 | ~100 | 多触发器 + 生命周期 | 启动加载（无触发） |
| **plugins** | 5,990 | ~1,800 | HTTP 路由 + 依赖 + 发现 | WIT 接口 + discovery + loader + registry + 3 WASM 插件 |
| **CLI** | 25,000+ | 0 | 50+ 子命令 | 未实现 |
| **TTS** | 1,500+ | ~200 | 多 provider 语音合成 | 6 个 RPC (stub) |
| **browser** | 5,000+ | ~50 | Playwright 自动化 | 1 个 RPC (stub) |
| **nodes/devices** | 3,000+ | ~800 | 节点配对 + 调用 + 事件 | NodeRegistry + DeviceRegistry (11+5 RPC) |

### 加权功能完整度

```
浏览器对话（核心）:     95%  ← dispatch pipeline + web search + timestamp
Session 管理:           80%
Cron 定时任务:          85%
LLM 调用链:             85%  ← 流式 tool_calls + Bocha search
配置管理:               60%
安全审批:               65%
Agent 管理:             50%
Telegram:               40%
回复管道:               65%  ← timestamp 注入 + web_search prompt
Memory:                 40%
Skills:                 50%
Hooks/Plugins:          60%  ← WASM + registerGatewayMethod + HTTP routes + services
节点管理 (Node):         90%  ← 11 个 RPC + NodeRegistry
设备配对 (Device):      90%  ← 5 个 RPC + DeviceRegistry
TTS:                    80%  ← 6 个 RPC (stub provider)
Wizard:                 80%  ← 4 个 RPC + WizardSessionTracker
Talk/Browser/Update:    60%  ← RPC handlers (stub 实现)
通道 (Discord/Slack/Signal): 30%  ← ChannelPlugin stub
CLI:                     0%

加权完整度 ≈ 70-75%
```

> **结论：** Rust 版用 ~6.5% 的代码量实现了 ~73% 的功能。
> `dispatch_inbound_message` 管道 + Web Search 实现后，核心对话体验接近 TS 版：
> 输入清洗→幂等→命令→指令→agent选择→skills注入→memory召回→时间戳注入→
> 截断→fallback→LLM→**流式 tool_calls 检测→Bocha 搜索→结果注入→再调 LLM**→
> 规范化→持久化→dedup缓存。
>
> **Phase 1+2 已修复的问题：**
> - ✅ `ctx.images` 多模态图片已传入 LLM（ChatMessage.images + ImagePart）
> - ✅ `timeout_ms` 已用于 LLM 调用超时保护（tokio::time::timeout）
> - ✅ Hook trigger 已接入 dispatch（message:received + message:replied）
> - ✅ Telegram 已接入 dispatch 管道
> - ✅ ping/pong + graceful shutdown + CORS + auth rate limiting
>
> **Phase 3 新增：** +32 个 RPC，全部子系统已接入。
> **Phase 4 新增：** +14 个 RPC（总 91），tiktoken 精确 token、device 签名认证、CSP、7 个固化通道、wasmtime 集成。

---

## Architecture — 文件用途说明

经过 16 次重构 + Web Search 集成，所有模块已接入运行时。

- 🟢 **核心** — 浏览器对话必须
- 🟡 **有用** — RPC/命令功能，运行时调用
- 🔵 **扩展** — Telegram/Memory 等可选功能

```
rustcore/src/
│
│ ── 🟢 核心（浏览器对话必须）──────────────────────
│
├── main.rs                  # 🟢 程序入口，初始化 hooks/plugins，启动双端口服务器
├── version.rs               # 🟢 版本号、协议版本常量（默认端口 18790）
├── logging.rs               # 🟢 子系统日志
├── error.rs                 # 🟢 错误码 + Gateway 错误类型
├── workspace.rs             # 🟢 workspace 目录管理 + 模板/skills 释放
├── embedded_ui.rs           # 🟢 SPA 嵌入 + WS 路径修正 + SPA 路由 fallback
├── config/                  # 🟢 配置系统
│   ├── types.rs             # 🟢 配置结构体 + LLM 密钥 + fallback_models()
│   ├── loader.rs            # 🟢 JSON5 加载/写入 + config_hash
│   ├── paths.rs             # 🟢 状态/会话/技能路径解析
│   ├── watcher.rs           # 🟢 配置热重载（文件轮询 + mtime/hash + watch 广播）
│   ├── validation.rs        # 🟡 配置校验（port/auth/agents）✨ P4
│   ├── migration.rs         # 🟡 legacy 配置迁移（4 条规则）✨ P4
│   └── reload_notify.rs     # 🟡 热重载订阅通知 ✨ P4
├── server/                  # 🟢 HTTP + WS 服务器
│   ├── http.rs              # 🟢 路由 + ServerState（含所有 store）
│   ├── ws.rs                # 🟢 WS 握手 + 36 个 RPC 方法 + call_llm_streaming
│   ├── auth.rs              # 🟢 鉴权：令牌/密码/本地回环
│   ├── authorize.rs         # 🟢 RPC 方法鉴权（5 scope + method set 匹配）
│   ├── protocol.rs          # 🟢 协议帧类型（req/res/event）
│   ├── chat_store.rs        # 🟢 会话存储 + JSONL 持久化 + token 截断
│   ├── methods.rs           # 🟢 ChatAbortRegistry + MethodContext
│   ├── discovery.rs         # 🟡 LAN 发现（UDP 多播 beacon + mDNS 广告）
│   ├── tailscale.rs         # 🟡 Tailscale CLI 集成（状态/serve/funnel）
│   └── maintenance.rs       # 🟡 维护定时器（tick + dedupe eviction）
│
│ ── 🟡 管理功能（RPC/命令，运行时调用）──────────────
│
│   ├── agent_store.rs       # 🟡 agents.* RPC + re-export SubagentRegistry
│   ├── cron_store.rs        # 🟡 cron.* RPC（7 个方法）
│   ├── exec_approvals.rs    # 🟡 exec-approvals.* RPC + 命令白名单 + waitDecision 异步等待 ✨ P4
│   ├── node_registry.rs     # 🟡 节点注册与配对（11 RPC）✨ P3
│   ├── device_registry.rs   # 🟡 设备配对与令牌管理（5 RPC）✨ P3
│   ├── plugin_registry.rs   # 🟡 插件动态方法注册 + HTTP 路由 + 服务生命周期 ✨ P3
│   ├── open_responses.rs    # 🟡 OpenResponses API (POST /v1/responses) ✨ P3
│   ├── wizard.rs            # 🟡 向导会话状态机（4 RPC）✨ P3
│   ├── heartbeat.rs         # 🟡 节点心跳服务
│   ├── device_auth.rs       # 🟡 Ed25519 device 签名认证 ✨ P4
│   ├── presence.rs          # 🟡 客户端 presence 跟踪 ✨ P4
│   ├── session_key.rs       # 🟡 runId → sessionKey 映射 ✨ P4
│   ├── lanes.rs             # 🟡 per-channel 并发 lane 控制 ✨ P4
│   ├── ws_logging.rs        # 🟡 WS 消息 raw stream 日志 ✨ P4
│   └── restart_sentinel.rs  # 🟡 优雅重启信号 ✨ P4
├── llm/                     # 🟡 LLM 提供者（ProviderRouter → LlmProvider）
│   ├── provider.rs          # 🟡 LlmProvider trait + ChatDelta + ToolCallDelta
│   ├── openai.rs            # 🟡 OpenAI/阿里云 SSE 流式调用 + delta.tool_calls 解析
│   ├── anthropic.rs         # 🟡 Anthropic Messages API
│   ├── ollama.rs            # 🟡 Ollama 本地模型
│   ├── router.rs            # 🟡 ProviderRouter + AuthProfileStore
│   └── model_catalog.rs     # 🟡 动态模型目录（OpenAI/Ollama 拉取 + Anthropic 硬编码 + TTL 缓存）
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
│   ├── dispatch.rs          # 🟢 核心 dispatch pipeline（16 步，匹配 TS dispatchInboundMessage）
│   ├── context.rs           # 🟢 MsgContext + inject_timestamp（[DOW YYYY-MM-DD HH:MM UTC]）
│   ├── web_search.rs        # 🟡 博查 Bocha Web Search API（/v1/web-search）
│   ├── commands.rs          # 🟡 16 个斜杠命令（/exec /skills /remember /template 等）
│   ├── directives.rs        # 🟡 @model: 指令 + 思维链剥离 + 去重 + 分块
│   ├── sanitize.rs          # 🟡 输入清洗 + 去重缓存 + 发送策略
│   ├── attachments.rs       # 🟡 附件解析 + 多模态图片提取
│   ├── reply_dispatcher.rs  # 🟡 分块递送 + 通道长度限制
│   ├── tts.rs               # 🟡 TTS 配置解析（骨架）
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
├── plugins/                 # 🟡 WASM 插件框架（WASI Preview 2）
│   ├── mod.rs               # 🟡 模块入口
│   ├── types.rs             # 🟡 插件类型定义（11 structs: Metadata/Channel/Tool/Command/Provider 等）
│   ├── registry.rs          # 🟡 PluginRegistry + PluginEntry（15 字段, 5 状态）
│   ├── discovery.rs         # 🟡 插件发现（扫描 extensions/ + ~/.openclaw/extensions/）
│   └── loader.rs            # 🟡 WASM 加载器（PluginStore + PluginRegistrations + load pipeline）
│
│ ── 🔵 扩展通道（不用 Telegram 可忽略）──────────────
│
├── channels/                # 🔵 消息通道框架
│   ├── plugin.rs            # 🔵 ChannelPlugin trait（TelegramBot 实现了）
│   ├── manager.rs           # 🔵 通道管理器
│   ├── config.rs            # 🔵 允许列表 + 路由
│   ├── dispatch.rs          # 🔵 入站消息分发
│   ├── discord.rs           # 🔵 Discord 通道（REST API send）✨ P4
│   ├── slack.rs             # 🔵 Slack 通道（Web API chat.postMessage）✨ P4
│   ├── signal.rs            # 🔵 Signal 通道（signal-cli JSON-RPC）✨ P4
│   ├── imessage.rs          # 🔵 iMessage 通道（AppleScript/macOS）✨ P4
│   └── whatsapp.rs          # 🔵 WhatsApp 通道（Cloud API）✨ P4
├── admin/                   # 🟡 自定义管理 UI（Port + 10）
│   ├── mod.rs               # 🟡 axum 路由 + 6 个 SSR handler
│   └── clawhub.rs           # 🟡 ClawHub API 客户端（搜索/下载）
└── telegram/                # 🔵 Telegram 通道
    ├── api.rs               # 🔵 Bot API 客户端
    ├── bot.rs               # 🔵 Bot 生命周期（实现 ChannelPlugin）
    ├── format.rs            # 🔵 Markdown → HTML 转换
    ├── parse.rs             # 🔵 消息解析 + 命令检测
    └── config.rs            # 🔵 Telegram 配置

rustcore/templates/admin/    # 🟡 askama SSR 模板
├── base.html                # 🟡 深色主题基础布局 + 导航
├── dashboard.html           # 🟡 首页仪表盘
├── skills_local.html        # 🟡 本地 skill 列表
├── skills_search.html       # 🟡 ClawHub 搜索 + 安装
└── config.html              # 🟡 配置编辑器

rustcore/bundled-skills/     # 🟢 43 个内置 skill（编译时嵌入 exe）
├── github/SKILL.md
├── weather/SKILL.md
└── ...

rustcore/wit/
└── openclaw-plugin.wit      # 🟡 WIT 接口定义（插件↔宿主 ABI 契约）

rustcore/extensions/          # 🔵 WASM 插件（独立 Rust crate）
├── matrix/                   # 🔵 Matrix 通道插件（370 行, 6 tests）
│   ├── Cargo.toml
│   ├── openclaw.plugin.json
│   └── src/lib.rs
├── zalo/                     # 🔵 Zalo 通道插件（310 行, 6 tests）
│   ├── Cargo.toml
│   ├── openclaw.plugin.json
│   └── src/lib.rs
└── voice-call/               # 🔵 Voice Call 工具插件（590 行, 12 tests）
    ├── Cargo.toml
    ├── openclaw.plugin.json
    └── src/lib.rs
```

### 模块统计

| 类别 | 文件数 | 运行时状态 |
|---|---|---|
| 🟢 **核心** | 20 | 浏览器对话必须（含 dispatch + 鉴权 + workspace + embedded_ui + 配置热重载） |
| 🟡 **有用** | 69 | 全部已接入运行时（RPC/命令/插件框架 + admin UI + 5 模板 + 43 skills） |
| 🔵 **扩展** | 12 | Telegram + 3 个 WASM 插件（Matrix/Zalo/Voice Call） |
| **总计** | **101** | 双端口运行（SPA + SSR 管理页） |

---

## WASM 插件系统

Rust 版插件系统使用 **WASI Preview 2** 标准，通过 `wasmtime` 加载 `.wasm` 组件。
每个插件是一个独立的 Rust crate，编译为 WASM Component，运行在沙箱中。

> 详细设计文档见 [`WASM-PLUGIN-SYSTEM.md`](WASM-PLUGIN-SYSTEM.md)

### 架构

```
openclaw-gateway (宿主)
  ├── discovery  → 扫描 extensions/*/*.wasm + openclaw.plugin.json
  ├── loader     → wasmtime 加载 → 调 get_metadata() + register()
  ├── registry   → 存储 channels/tools/hooks/methods/services
  └── store      → 运行时按 method/channel/tool/path 查找插件实例
       │
       │  WIT 接口 (wit/openclaw-plugin.wit)
       │  ├── host-api (宿主→插件): 日志/配置/注册/HTTP/发消息
       │  └── plugin-exports (插件→宿主): metadata/register/handle_*
       ▼
  WASM 沙箱
  ├── matrix.wasm       → Matrix 通道（DM/群组/线程, probe, webhook）
  ├── zalo.wasm         → Zalo 通道（Bot API, webhook 签名验证）
  └── voice-call.wasm   → 语音通话（Twilio/Telnyx/Mock, 6 RPC + tool）
```

### 已实现的 3 个插件

| 插件 | 类型 | Gateway 方法 | Agent 工具 | HTTP 处理 | 测试 |
|------|------|-------------|-----------|----------|------|
| **Matrix** | channel | `matrix.probe` `matrix.status` | — | `/matrix/webhook` | 6 |
| **Zalo** | channel | `zalo.send` `zalo.status` | — | `/zalo/webhook` | 6 |
| **Voice Call** | tool | 6 个 `voicecall.*` | `voice_call` | `/voice-call/webhook` | 12 |

### 插件测试

```bash
# 宿主侧插件框架测试（16 个）
cargo test --bin openclaw-gateway plugins

# 各插件单独测试
cd extensions/matrix && cargo test      # 6 tests
cd extensions/zalo && cargo test        # 6 tests
cd extensions/voice-call && cargo test  # 12 tests
```

### 当前状态

- ✅ WIT 接口定义（`wit/openclaw-plugin.wit`）
- ✅ 宿主侧：types + registry + discovery + loader（16 tests）
- ✅ 3 个插件 crate 完整实现 + 测试（24 tests）
- ✅ `wasmtime` 已集成：Engine + Module::from_binary 编译验证 + export 检查 ✨ P4
- ⏳ 待添加 `wit-bindgen`，替换插件中的 `mod host` stub 为 WIT 生成的绑定
