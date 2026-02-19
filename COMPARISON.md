# TypeScript vs Rust 完整对比

> 基于函数级别、接口协议、功能流程的逐项对比。
> 生成日期：2026-02-19

---

## 一、RPC 方法对比（TypeScript 91 个 vs Rust 36 个 = 39.6%）

### 1. chat.* — 聊天核心

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `chat.send` | ✅ 完整（消息清洗、附件解析、幂等去重、stop命令、thinking level、deliver 模式、超时、输入溯源） | ✅ 基础（消息发送、@model: 覆盖、打字指示器、思维链剥离） | Rust 缺：附件、幂等去重、deliver模式、thinking level、输入溯源 |
| `chat.history` | ✅ 完整（limit、oversized 替换、placeholder、thinkingLevel、verboseLevel） | ✅ 基础（返回消息列表 + count） | Rust 缺：limit 截断、oversized 替换、thinking/verbose level |
| `chat.abort` | ✅ 完整（runId 或 sessionKey 维度、partial 持久化、abort origin） | ✅ 基础（runId 或 session 维度中断） | Rust 缺：partial 文本持久化、abort origin 追踪 |
| `chat.inject` | ✅ 注入消息到会话（不触发 LLM） | ❌ | 未实现 |

### 2. sessions.* — 会话管理

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `sessions.list` | ✅ | ✅ | 基本一致 |
| `sessions.preview` | ✅ | ✅ | 基本一致 |
| `sessions.resolve` | ✅ | ✅ | 基本一致 |
| `sessions.patch` | ✅ | ✅ | Rust 简化版 |
| `sessions.reset` | ✅ | ✅ | 基本一致 |
| `sessions.delete` | ✅ | ✅ | 基本一致 |
| `sessions.compact` | ✅ | ✅ | 基本一致 |
| `sessions.usage` | ✅ 含 token 统计 | ✅ 简化版（估算） | Rust 缺精确 token 计数 |
| `sessions.usage.logs` | ✅ 使用日志 | ❌ | 未实现 |
| `sessions.usage.timeseries` | ✅ 时间序列 | ❌ | 未实现 |

### 3. config.* — 配置管理

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `config.get` | ✅ | ✅ | 基本一致 |
| `config.set` | ✅ | ✅ | 基本一致 |
| `config.schema` | ✅ | ✅ | Rust 返回简化 schema |
| `config.apply` | ✅ 合并 + 校验 + 重启 | ❌ | 未实现 |
| `config.patch` | ✅ JSON Merge Patch | ❌ | 未实现 |

### 4. agents.* — Agent 管理

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `agents.list` | ✅ | ✅ | 基本一致 |
| `agents.create` | ✅ 含工作区创建 | ✅ | Rust 无工作区创建 |
| `agents.update` | ✅ | ✅ | 基本一致 |
| `agents.delete` | ✅ 含工作区清理 | ✅ | Rust 无工作区清理 |
| `agents.files.list` | ✅ 列出 Agent 文件 | ❌ | 未实现 |
| `agents.files.get` | ✅ 读取文件内容 | ❌ | 未实现 |
| `agents.files.set` | ✅ 写入文件 | ❌ | 未实现 |
| `agent` (legacy) | ✅ 旧版发送接口 | ❌ | 未实现（用 chat.send 替代） |
| `agent.identity.get` | ✅ | ❌ | 未实现 |
| `agent.wait` | ✅ | ❌ | 未实现 |

### 5. models.* / skills.*

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `models.list` | ✅ 含 catalog + pricing | ✅ 简化（只列注册的提供者） | Rust 缺 catalog 和 pricing |
| `skills.status` | ✅ | ✅ | 基本一致 |
| `skills.bins` | ✅ | ✅ | 基本一致 |
| `skills.install` | ✅ 含 npm/brew/go | ❌ | 未实现 |
| `skills.update` | ✅ | ❌ | 未实现 |

### 6. cron.* — 定时任务

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `cron.list` | ✅ | ✅ | 基本一致 |
| `cron.status` | ✅ | ✅ | 基本一致 |
| `cron.add` | ✅ 含递送目标 | ✅ | Rust 缺递送目标 |
| `cron.update` | ✅ | ✅ | 基本一致 |
| `cron.remove` | ✅ | ✅ | 基本一致 |
| `cron.run` | ✅ 实际触发执行 | ✅ 仅标记为运行 | Rust 不实际执行 |
| `cron.runs` | ✅ 含完整运行日志 | ✅ 简化版 | Rust 缺运行输出 |

### 7. exec.approval(s).* — 安全审批

| 方法 | TypeScript | Rust | 差异 |
|---|---|---|---|
| `exec.approvals.get` | ✅ | ✅ | 基本一致 |
| `exec.approvals.set` | ✅ 含 baseHash 校验 | ✅ | Rust 缺 baseHash 校验 |
| `exec.approval.request` | ✅ | ✅ | 基本一致 |
| `exec.approval.resolve` | ✅ | ✅ | 基本一致 |
| `exec.approval.waitDecision` | ✅ 长轮询等待 | ❌ | 未实现 |
| `exec.approvals.node.get` | ✅ 节点审批 | ❌ | 未实现 |
| `exec.approvals.node.set` | ✅ 节点审批 | ❌ | 未实现 |

### 8. node.* — 节点管理（全部未实现）

| 方法 | TypeScript | Rust |
|---|---|---|
| `node.pair.request` | ✅ | ❌ |
| `node.pair.list` | ✅ | ❌ |
| `node.pair.approve` | ✅ | ❌ |
| `node.pair.reject` | ✅ | ❌ |
| `node.pair.verify` | ✅ | ❌ |
| `node.rename` | ✅ | ❌ |
| `node.list` | ✅ | ❌ |
| `node.describe` | ✅ | ❌ |
| `node.invoke` | ✅ | ❌ |
| `node.invoke.result` | ✅ | ❌ |
| `node.event` | ✅ | ❌ |

### 9. device.* — 设备配对（全部未实现）

| 方法 | TypeScript | Rust |
|---|---|---|
| `device.pair.list` | ✅ | ❌ |
| `device.pair.approve` | ✅ | ❌ |
| `device.pair.reject` | ✅ | ❌ |
| `device.token.revoke` | ✅ | ❌ |
| `device.token.rotate` | ✅ | ❌ |

### 10. channels.* — 通道管理

| 方法 | TypeScript | Rust |
|---|---|---|
| `channels.status` | ✅ 所有通道状态 | ❌ |
| `channels.logout` | ✅ | ❌ |

### 11. tts.* — 语音合成（全部未实现）

| 方法 | TypeScript | Rust |
|---|---|---|
| `tts.status` | ✅ | ❌ |
| `tts.enable` | ✅ | ❌ |
| `tts.disable` | ✅ | ❌ |
| `tts.convert` | ✅ | ❌ |
| `tts.providers` | ✅ | ❌ |
| `tts.setProvider` | ✅ | ❌ |

### 12. 其他

| 方法 | TypeScript | Rust |
|---|---|---|
| `talk.config` | ✅ 语音对话配置 | ❌ |
| `talk.mode` | ✅ | ❌ |
| `voicewake.get` | ✅ | ❌ |
| `voicewake.set` | ✅ | ❌ |
| `browser.request` | ✅ 浏览器自动化 | ❌ |
| `logs.tail` | ✅ 日志流 | ❌ |
| `update.run` | ✅ 在线更新 | ❌ |
| `usage.cost` | ✅ 费用统计 | ❌ |
| `usage.status` | ✅ 使用状态 | ❌ |
| `web.login.start` | ✅ Web 登录 | ❌ |
| `web.login.wait` | ✅ | ❌ |
| `wizard.start` | ✅ 向导系统 | ❌ |
| `wizard.next` | ✅ | ❌ |
| `wizard.cancel` | ✅ | ❌ |
| `wizard.status` | ✅ | ❌ |
| `last-heartbeat` | ✅ 心跳 | ❌ |
| `set-heartbeats` | ✅ | ❌ |
| `system-event` | ✅ 系统事件 | ❌ |
| `system-presence` | ✅ 在线状态 | ❌ |
| `brave-search` | ✅ 搜索 | ❌ |
| `send` (legacy) | ✅ 旧版发送 | ❌ |

### RPC 方法统计

| 类别 | TS 数量 | Rust 数量 | 覆盖率 |
|---|---|---|---|
| chat.* | 4 | 3 | 75% |
| sessions.* | 10 | 8 | 80% |
| config.* | 5 | 3 | 60% |
| agents.* | 9 | 4 | 44% |
| models/skills | 5 | 4 | 80% |
| cron.* | 7 | 7 | 100% |
| exec.approval(s).* | 7 | 4 | 57% |
| node.* | 11 | 0 | 0% |
| device.* | 5 | 0 | 0% |
| channels.* | 2 | 0 | 0% |
| tts.* | 6 | 0 | 0% |
| 其他 | 20 | 3 | 15% |
| **总计** | **91** | **36** | **39.6%** |

---

## 二、斜杠命令对比（TypeScript 21 个 vs Rust 16 个 = 76.2%）

| 命令 | TypeScript 功能 | Rust | 差异 |
|---|---|---|---|
| `/help` | ✅ 列出所有命令 | ✅ | 一致 |
| `/compact` | ✅ 压缩会话 | ✅ | 一致 |
| `/models` | ✅ 列出模型 | ✅ | Rust 简化 |
| `/status` | ✅ 系统状态 | ✅ | Rust 简化 |
| `/export` / `/export-session` | ✅ 导出会话 | ✅ `/export`（提示用 RPC） | 简化 |
| `/bash` | ✅ 执行 bash 命令 | ✅ `/exec`（类似） | 名称不同 |
| `/context` | ✅ 显示上下文信息 | ✅ `/info`（类似） | 名称不同 |
| `/commands` | ✅ 显示可用命令 | ✅ `/help` 覆盖 | 合并 |
| `/whoami` | ✅ 当前身份 | ✅ `/info` 覆盖 | 合并 |
| `/usage` | ✅ 使用统计 | ❌ | 未实现 |
| `/tts` | ✅ 语音切换 | ❌ | 未实现 |
| `/ptt` | ✅ Push-to-talk | ❌ | 未实现 |
| `/stop` | ✅ 停止当前回复 | ❌ | 可用 chat.abort 替代 |
| `/kill` | ✅ 强制终止 | ❌ | 可用 chat.abort 替代 |
| `/restart` | ✅ 重启网关 | ❌ | 未实现 |
| `/steer` | ✅ 引导对话方向 | ❌ | 未实现 |
| `/subagents` | ✅ 列出子 Agent | ❌ | 未实现 |
| `/tell` | ✅ 发送到指定通道 | ❌ | 未实现 |
| `/approve` / `/allowlist` | ✅ 命令审批 | ❌ | 未实现 |
| — | — | ✅ `/remember` | Rust 独有 |
| — | — | ✅ `/template` | Rust 独有 |
| — | — | ✅ `/skills` | Rust 独有 |
| — | — | ✅ `/clear` | Rust 独有 |
| — | — | ✅ `/new` | Rust 独有 |
| — | — | ✅ `/system-prompt` | Rust 独有 |
| — | — | ✅ `/set` | Rust 独有 |

---

## 三、功能流程对比

### A. 消息发送流程（chat.send → LLM 回复）

```
TypeScript 完整流程（~2000 行）:
  1. 输入清洗（sanitizeChatSendMessageInput）
  2. 幂等去重（idempotencyKey 检查）
  3. 附件解析（normalizeRpcAttachments → parseMessageWithAttachments）
  4. 斜杠命令检测（parseSlashCommand → 30+ 命令分发）
  5. 指令解析（@model: @thinking: @verbose: @lane:）
  6. Session 解析（resolveSessionEntry → model ref 解析）
  7. Agent 选择（resolveSessionAgentId → agent config）
  8. 系统 prompt 构建（skills 注入 + hooks + memory recall）
  9. 上下文截断（token budget → truncate）
  10. Model fallback（候选列表 → 逐个尝试 → cooldown）
  11. LLM 调用（streaming SSE → delta 转发）
  12. 回复后处理（strip thinking → normalize → dedup）
  13. 回复分块递送（chunk by channel limit）
  14. Session 持久化（JSONL append + run accounting）
  15. 使用量记录（token count → usage log）
  16. 后续动作（followup runner → memory flush → compaction audit）

Rust 当前流程（~300 行）:
  1. 斜杠命令检测（16 个命令）
  2. 指令解析（@model: 覆盖）
  3. 上下文截断（token 估算 → truncate）
  4. Model fallback（primary + config fallbacks）
  5. ProviderRouter → LlmProvider::chat_stream（SSE）
  6. 回复后处理（strip thinking → normalize）
  7. Session 持久化（JSONL append）
```

| 步骤 | TypeScript | Rust | 状态 |
|---|---|---|---|
| 输入清洗 | ✅ 完整（XSS、长度、格式） | ⚠️ 基础 trim | 简化 |
| 幂等去重 | ✅ idempotencyKey | ❌ | 缺失 |
| 附件解析 | ✅ 图片/文件/base64 | ❌ | 缺失 |
| 斜杠命令 | ✅ 21 个 | ✅ 16 个 | 76% |
| 指令解析 | ✅ @model/@thinking/@verbose/@lane | ✅ @model: | 仅 model |
| Agent 选择 | ✅ 多 agent 路由 | ⚠️ 默认 agent | 简化 |
| 系统 prompt | ✅ skills + hooks + memory | ⚠️ 静态 prompt | 缺 skills/memory 注入 |
| 上下文截断 | ✅ 精确 token 计数 | ✅ 估算（4 char/token） | 近似 |
| Model fallback | ✅ 冷却 + 重试 + 分类 | ✅ 候选列表 | 缺冷却 |
| LLM 流式调用 | ✅ 多提供者 | ✅ ProviderRouter | 一致 |
| 思维链剥离 | ✅ | ✅ | 一致 |
| 回复规范化 | ✅ dedup + normalize | ✅ normalize | 缺 dedup |
| 分块递送 | ✅ 按通道分块 | ❌ | 缺失 |
| 使用量记录 | ✅ token 统计 | ❌ | 缺失 |
| Memory flush | ✅ 自动记忆 | ❌ | 缺失 |

### B. Session 生命周期

| 功能 | TypeScript | Rust | 状态 |
|---|---|---|---|
| 创建会话 | ✅ 自动 | ✅ 自动 | 一致 |
| JSONL 持久化 | ✅ | ✅ | 一致 |
| 磁盘加载 | ✅ 启动时 | ✅ 启动时 | 一致 |
| 压缩（compact） | ✅ | ✅ | 一致 |
| 重置（reset） | ✅ | ✅ | 一致 |
| 删除 | ✅ | ✅ | 一致 |
| Session lock（防并发） | ✅ | ❌ | 缺失 |
| Session reaper（过期清理） | ✅ | ❌ | 缺失 |
| Run accounting | ✅ token/cost 统计 | ❌ | 缺失 |

### C. WS 协议握手

| 步骤 | TypeScript | Rust | 状态 |
|---|---|---|---|
| connect.challenge 生成 | ✅ | ✅ | 一致 |
| connect 验证 | ✅ token/password/loopback | ✅ | 一致 |
| HelloOk 响应 | ✅ 含 gateway info | ✅ | 一致 |
| 客户端注册 | ✅ role/capabilities | ✅ 简化 | 缺 capabilities |
| 心跳 tick 事件 | ✅ 每 30s | ❌ | 缺失 |
| Snapshot 状态事件 | ✅ 定期发送 | ❌ | 缺失 |
| 断线重连 | ✅ 客户端实现 | — | 客户端侧 |

### D. LLM 调用链

| 环节 | TypeScript | Rust | 状态 |
|---|---|---|---|
| 模型解析 | ✅ ModelRef | ✅ ModelRef | 一致 |
| 提供者路由 | ✅ ProviderRegistry | ✅ ProviderRouter | 一致 |
| OpenAI 兼容 | ✅ | ✅ | 一致 |
| Anthropic | ✅ 含 system 特殊处理 | ✅ | 基本一致 |
| Ollama | ✅ | ✅ | 一致 |
| SSE 流解析 | ✅ | ✅ | 一致 |
| 多 key 轮换 | ✅ AuthProfileStore | ✅ 集成但未活跃轮换 | 骨架 |
| 错误分类 | ✅ retry/switch/abort | ✅ classify_failover_reason | 骨架 |
| 冷却恢复 | ✅ 自动恢复 | ❌ | 缺失 |
| Token 计数 | ✅ tiktoken | ✅ 估算 | 近似 |

### E. 消息通道

| 通道 | TypeScript | Rust |
|---|---|---|
| 浏览器（Web Chat） | ✅ | ✅ |
| Telegram | ✅ 完整（webhook + polling + 按钮 + 媒体） | ✅ 基础（long polling + 命令 + 分块） |
| Discord | ✅ | ❌ |
| Slack | ✅ | ❌ |
| Signal | ✅ | ❌ |
| iMessage | ✅ | ❌ |
| WhatsApp（Web） | ✅ | ❌ |
| LINE | ✅ | ❌ |
| IRC | ✅ | ❌ |
| Google Chat | ✅ | ❌ |

### F. 其他功能模块

| 模块 | TypeScript | Rust | 状态 |
|---|---|---|---|
| **CLI 工具** | ✅ `openclaw` 命令（50+ 子命令） | ❌ | 未实现 |
| **浏览器自动化** | ✅ Playwright（截图、DOM、操作） | ❌ | 未实现 |
| **Media Understanding** | ✅ 图片/音频/视频分析 | ❌ | 未实现 |
| **TTS 语音合成** | ✅ 多提供者（OpenAI/ElevenLabs/Azure） | ❌ | 未实现 |
| **Memory** | ✅ 自动记忆 + 向量搜索 + 召回注入 | ⚠️ 有搜索引擎，未接入聊天 | 骨架 |
| **Hooks** | ✅ 多种触发器 + 生命周期 | ⚠️ 启动加载，无触发 | 骨架 |
| **Plugins** | ✅ HTTP 路由 + 生命周期 + 发现 | ⚠️ 启动初始化，无功能 | 骨架 |
| **Link Understanding** | ✅ URL 内容提取 | ❌ | 未实现 |
| **Onboarding** | ✅ 交互式引导 | ❌ | 未实现 |
| **Doctor** | ✅ 诊断工具 | ❌ | 未实现 |
| **Daemon** | ✅ 后台进程管理 | ❌ | 未实现 |
| **Security/Sandbox** | ✅ 命令沙箱 + 路径安全 | ⚠️ 白名单审批 | 简化 |
| **Logging** | ✅ 结构化 + 子系统 + 文件 | ✅ tracing 子系统 | 基本一致 |
| **Config Hot Reload** | ✅ 文件监听 + 自动重载 | ❌ | 未实现 |

---

## 四、总结

### 数量对比

| 维度 | TypeScript | Rust | 覆盖率 |
|---|---|---|---|
| 源代码行数 | ~325,000 | ~15,500 | 4.8% |
| RPC 方法 | 91 | 36 | 39.6% |
| 斜杠命令 | 21 | 16 | 76.2% |
| 消息通道 | 10 | 2 | 20% |
| LLM 提供者 | 3+ | 3 | 100% |
| CLI 子命令 | 50+ | 0 | 0% |
| 测试 | ~800+ | 427 | ~50% |

### 功能完整度评估

| 功能域 | 完整度 | 说明 |
|---|---|---|
| **浏览器对话** | **85%** | 核心流程完整，缺附件、幂等、精确 token |
| **Session 管理** | **80%** | 8/10 RPC，缺 lock、reaper、run accounting |
| **LLM 调用链** | **75%** | 3 提供者 + fallback，缺冷却恢复、精确计费 |
| **配置管理** | **60%** | 3/5 RPC，缺 apply、patch |
| **Agent 管理** | **44%** | 4/9 RPC，缺文件管理 |
| **Cron** | **85%** | 7/7 RPC，但 run 不实际执行 |
| **安全审批** | **57%** | 4/7 RPC，缺 waitDecision、节点审批 |
| **Telegram** | **40%** | 基础 polling + 命令，缺 webhook/按钮/媒体 |
| **节点管理** | **0%** | 11 个 RPC 全部未实现 |
| **设备配对** | **0%** | 5 个 RPC 全部未实现 |
| **TTS** | **0%** | 6 个 RPC 全部未实现 |
| **CLI** | **0%** | 50+ 子命令全部未实现 |
| **浏览器自动化** | **0%** | 未实现 |
| **媒体理解** | **0%** | 未实现 |

### 加权功能完整度

按用户使用频率加权（浏览器对话 > 通道 > CLI > 其他）：

```
加权完整度 ≈ 45-50%
```

### 最有价值的下一步改进

| 优先级 | 改进项 | 预计工作量 | 影响 |
|---|---|---|---|
| 🔴 | 心跳 tick + snapshot 事件（App 连接必须） | ~50 行 | 手机 App 能用 |
| 🔴 | config.apply + config.patch | ~100 行 | 配置热更新 |
| 🟠 | chat.inject | ~30 行 | 会话注入 |
| 🟠 | channels.status | ~50 行 | 查看通道状态 |
| 🟠 | sessions.usage.logs + timeseries | ~100 行 | 使用量追踪 |
| 🟡 | agents.files.* (3 个) | ~150 行 | Agent 文件管理 |
| 🟡 | node.* 基础 (pair/list/describe) | ~300 行 | 节点连接 |
| 🟡 | logs.tail | ~50 行 | 查看网关日志 |
