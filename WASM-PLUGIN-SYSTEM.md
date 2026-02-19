# OpenClaw Rust WASM Plugin System (WASI Preview 2)

> **Status**: Core host modules implemented + 3 plugin crates (Matrix, Zalo, Voice Call) with full test coverage.
> Host-side modules use stubbed WASM calls pending `wasmtime` Cargo dependency wiring.

## 编译环境与工具版本

### 宿主侧（openclaw-gateway）

| 工具 | 版本 | 用途 |
|------|------|------|
| **Rust** | 1.85+ (stable) | 宿主编译 |
| **wasmtime** crate | 28.0 | WASM 运行时（内置 WASI P2 支持）— 待添加 |
| **wasmtime-wasi** crate | 28.0 | WASI Preview 2 标准实现 — 待添加 |
| **wasmtime-wasi-http** crate | 28.0 | `wasi:http` 出站 HTTP 支持 — 待添加 |
| **wit-bindgen** crate (host) | 0.36 | WIT 绑定生成（宿主侧）— 待添加 |
| **cargo-component** | 0.18 | WIT 组件工具链（可选） |

### 插件侧（WASM 组件）

| 工具 | 版本 | 用途 |
|------|------|------|
| **Rust** | 1.85+ (stable) | 插件编译 |
| **wasm32-wasip2** target | rustup 内置 | 编译目标 |
| **wit-bindgen** crate (guest) | 0.36 | WIT 绑定生成（插件侧）— 待添加到插件 Cargo.toml |
| **cargo-component** | 0.18 | 构建 WASM Component |

### 安装步骤

```bash
# 1. 添加 wasm32-wasip2 编译目标
rustup target add wasm32-wasip2

# 2. 安装 cargo-component（构建 WASM Component）
cargo install cargo-component@0.18.0

# 3. 宿主侧 Cargo.toml 添加依赖
# [dependencies]
# wasmtime = "28.0"
# wasmtime-wasi = "28.0"
# wasmtime-wasi-http = "28.0"
```

---

## 架构概览

```
┌──────────────────────────────────────────────┐
│         openclaw-gateway (Rust 宿主)          │
│                                              │
│  ┌─────────────┐  ┌────────────────────────┐ │
│  │ PluginLoader │  │    PluginRegistry      │ │
│  │              │  │                        │ │
│  │ 扫描 extensions/│ │ channels: Vec<...>    │ │
│  │ 加载 .wasm     │ │ tools: Vec<...>       │ │
│  │ 实例化 Component│ │ hooks: Vec<...>       │ │
│  │              │  │ gateway_methods: Map   │ │
│  │              │  │ http_handlers: Vec<...>│ │
│  │              │  │ services: Vec<...>     │ │
│  └──────┬───────┘  └────────────────────────┘ │
│         │                                     │
│         │ wasmtime (WASI P2)                  │
│         ▼                                     │
│  ┌──────────────────────────────────────────┐ │
│  │        WASM Component 沙箱                │ │
│  │  ┌─────────┐ ┌──────┐ ┌──────────────┐  │ │
│  │  │ matrix  │ │ zalo │ │  voice-call  │  │ │
│  │  │ .wasm   │ │.wasm │ │    .wasm     │  │ │
│  │  └─────────┘ └──────┘ └──────────────┘  │ │
│  │                                          │ │
│  │  宿主提供: wasi:http, openclaw:plugin-api │ │
│  └──────────────────────────────────────────┘ │
└──────────────────────────────────────────────┘
```

---

## WIT 接口定义

**文件**: `rustcore/wit/openclaw-plugin.wit`

完整定义见实际文件。关键接口：

- **`host-api`** (imports): 宿主提供给插件的 16 个函数
  - 日志: `log-info`, `log-warn`, `log-error`, `log-debug`
  - 配置: `get-plugin-config`, `get-core-config`
  - 注册: `register-channel`, `register-gateway-method`, `register-tool`, `register-hook`, `register-http-handler`, `register-service`, `register-cli-command`, `register-command`, `register-provider`
  - 运行时: `send-outbound-message`, `http-request`, `resolve-path`

- **`plugin-exports`** (exports): 插件提供给宿主的 9 个函数
  - 元数据: `get-metadata`
  - 生命周期: `register`, `destroy`
  - 处理器: `handle-gateway-method`, `handle-http-request`, `handle-inbound-message`, `handle-hook`, `handle-tool-call`
  - 服务: `start-service`, `stop-service`

---

## 三个扩展插件的 Rust WASM 实现

所有插件已实现为独立 Rust crate，位于 `rustcore/extensions/`。
当前使用 stubbed host 模块；待 `wit-bindgen` 集成后替换为 WIT 生成的绑定。

### 1. Matrix 插件 (`extensions/matrix/`)

**实现文件**: `extensions/matrix/src/lib.rs` (~370 行, 6 tests)
**对应 TS**: `extensions/matrix/` (~58 文件, ~4000 行)

| 能力 | 实现 |
|------|------|
| 通道注册 | `register()` → chatTypes: direct/group/thread, media/polls/reactions/threads |
| Gateway 方法 | `matrix.probe` (whoami API 探测), `matrix.status` |
| HTTP 处理器 | `/matrix/webhook` (POST), appservice transactions (PUT) |
| 入站消息 | 规范化 channel=matrix, 剥离 `matrix:` 前缀 |
| 目标解析 | `normalize_matrix_target()`, `normalize_matrix_allow_entry()` |

### 2. Zalo 插件 (`extensions/zalo/`)

**实现文件**: `extensions/zalo/src/lib.rs` (~310 行, 6 tests)
**对应 TS**: `extensions/zalo/` (~20 文件, ~1500 行)

| 能力 | 实现 |
|------|------|
| 通道注册 | `register()` → chatTypes: direct, media, blockStreaming |
| Gateway 方法 | `zalo.send` (Bot API 发消息), `zalo.status` |
| HTTP Webhook | 可配置路径, 签名验证 (HMAC-SHA256 stub), `user_send_text` 事件解析 |
| 入站消息 | 规范化 channel=zalo |
| API 集成 | Zalo OA Bot API v3.0 (`openapi.zalo.me`) |

### 3. Voice Call 插件 (`extensions/voice-call/`)

**实现文件**: `extensions/voice-call/src/lib.rs` (~590 行, 12 tests)
**对应 TS**: `extensions/voice-call/` (~30 文件, ~3000 行)

| 能力 | 实现 |
|------|------|
| Gateway 方法 | `voicecall.initiate`, `.continue`, `.speak`, `.end`, `.status`, `.start` (6 个) |
| Agent 工具 | `voice_call` (initiate_call, continue_call, speak_to_user, end_call, get_status + legacy mode) |
| 后台服务 | `voicecall` service (start/stop lifecycle) |
| CLI 命令 | `voicecall` (registered) |
| HTTP Webhook | `/voice-call/webhook` (Twilio TwiML / Telnyx JSON) |
| Provider 支持 | Twilio (REST API), Telnyx (v2 API), Mock |
| 配置验证 | `validate_config()` 按 provider 检查必要字段 |
| 兼容性 | `provider:"log"` → `"mock"` 自动迁移, `twilio.from` → `fromNumber` |

**构建（全部三个插件）**:
```bash
# 当前以普通 Rust lib 编译测试:
cd rustcore/extensions/matrix && cargo test
cd rustcore/extensions/zalo && cargo test
cd rustcore/extensions/voice-call && cargo test

# 未来 WASM 构建（待 wit-bindgen 集成）:
# cargo component build --release --target wasm32-wasip2
```

---

## 宿主侧集成

宿主侧代码位于 `rustcore/src/plugins/`：

| 文件 | 功能 | 状态 | 对应 TS |
|------|------|------|---------|
| `mod.rs` | 模块入口 | ✅ 完成 | — |
| `types.rs` | 插件类型定义 (11 structs) | ✅ 完成 | `src/plugins/types.ts` |
| `registry.rs` | 插件注册表 (PluginEntry 15 字段, 5 status) | ✅ 完成 | `src/plugins/registry.ts` |
| `discovery.rs` | 插件发现（扫描 extensions/, ~/.openclaw/extensions/) | ✅ 完成 | `src/plugins/discovery.ts` |
| `loader.rs` | 插件加载器 (PluginStore, PluginRegistrations, load pipeline) | ✅ 完成 | `src/plugins/loader.ts` |
| `wasm_host.rs` | wasmtime 宿主实现 + host-api bindings | ⏳ 待实现 | — (新增) |

### 加载流程

```
1. discovery::discover_plugins(workspace_dir, extra_paths)
   → 扫描 extensions/*/*.wasm + openclaw.plugin.json
   → 返回 PluginCandidate 列表 + 诊断

2. loader::load_openclaw_plugins(options, registry) for each candidate
   → 读取 .wasm 文件 + 解析 manifest
   → (待实现) wasmtime::Engine + Component::from_binary
   → 调用 get_metadata() + register()
   → 收集 PluginRegistrations (channels, tools, hooks, methods, ...)
   → 存储到 PluginStore + PluginRegistry

3. 运行时分发
   → PluginStore.get_by_gateway_method(method) → LoadedPlugin
   → PluginStore.get_by_channel(id) → LoadedPlugin
   → PluginStore.get_by_tool(name) → LoadedPlugin
   → PluginStore.get_by_http_path(path) → LoadedPlugin
```

### 测试统计

| 模块 | 测试数 | 状态 |
|------|--------|------|
| Host: plugins (types + registry + discovery + loader) | 16 | ✅ |
| Plugin: Matrix | 6 | ✅ |
| Plugin: Zalo | 6 | ✅ |
| Plugin: Voice Call | 12 | ✅ |
| **合计** | **40** | **✅** |

---

## 下一步 (Next Steps)

1. **添加 wasmtime 依赖到宿主 Cargo.toml** — `wasmtime = "28.0"`, `wasmtime-wasi = "28.0"`, `wasmtime-wasi-http = "28.0"`
2. **创建 `wasm_host.rs`** — 实现 wasmtime Engine/Linker/Store, 绑定 host-api 函数到实际宿主能力
3. **替换 `loader.rs` 中的 stub** — 用真正的 `Component::from_binary` + `Linker::instantiate` 替换 `load_single_plugin`
4. **插件侧添加 `wit-bindgen`** — 替换 stubbed `mod host` 为 `wit_bindgen::generate!` 生成的绑定
5. **编译 WASM 组件** — `cargo component build --target wasm32-wasip2`
6. **集成测试** — 加载真实 .wasm 插件, 验证端到端注册和调用流程
