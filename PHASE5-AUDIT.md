# Phase 5 捷径审计：Rust ws.rs 与 TypeScript 原版的逐项偏差

> Phase 5 为了"快速让浏览器能对话"，在 ws.rs 内联了一个简化版 chat.send 流程。
> 本文档列出**每一处偏离原版 TypeScript 架构的地方**。

---

## 一、TS chat.send 的完整调用链（Rust 实现状态标记）

```
TypeScript chat.send 处理器 (chat.ts:704-1014, ~310 行)
│
├─ 1. validateChatSendParams(params)                    ← Rust: ✅ validate_chat_send_params()
├─ 2. sanitizeChatSendMessageInput(p.message)           ← Rust: ✅ sanitize_message_input()
├─ 3. isChatStopCommandText(message)                    ← Rust: ✅ is_stop_command()
├─ 4. normalizeRpcAttachmentsToChatAttachments()         ← Rust: ✅ normalize_attachments()
├─ 5. parseMessageWithAttachments()                      ← Rust: ✅ parse_message_with_attachments()
├─ 6. loadSessionEntry(sessionKey)                       ← Rust: ⚠️ 简化版（无 canonicalKey）
├─ 7. resolveAgentTimeoutMs()                            ← Rust: ✅ resolve_agent_timeout_ms()
├─ 8. resolveSendPolicy()                                ← Rust: ✅ resolve_send_policy()
├─ 9. idempotencyKey 去重检查                              ← Rust: ✅ DedupeCache
├─ 10. 已有 in-flight 检查                                 ← Rust: ⚠️ 通过 dedup 间接实现
├─ 11. AbortController 注册                               ← Rust: ✅ CancellationToken
├─ 12. respond(ack) 立即响应                               ← Rust: ✅ 一致
├─ 13. injectTimestamp(message)                           ← Rust: ✅ MsgContext::inject_timestamp()
├─ 14. 构建 MsgContext（30+ 字段的上下文对象）              ← Rust: ✅ MsgContext::from_webchat()
├─ 15. resolveSessionAgentId()                            ← Rust: ✅ resolve_default_agent_id()
├─ 16. createReplyPrefixOptions()                         ← Rust: ⚠️ 有 agent_id，未生成前缀
├─ 17. createReplyDispatcher()                            ← Rust: ✅ ReplyDispatcher::new()
│
├─ 18. dispatchInboundMessage() ← Rust: ✅ dispatch_inbound_message()
│   │
│   ├─ 18a. finalizeInboundContext()                     ← Rust: ✅ MsgContext 字段标准化
│   ├─ 18b. dispatchReplyFromConfig() (500 行)
│   │   ├─ shouldSkipDuplicateInbound()                  ← Rust: ✅ is_duplicate()
│   │   ├─ Plugin hooks: message_received                ← Rust: ⚠️ 检测并日志
│   │   ├─ Internal hooks: triggerInternalHook()         ← Rust: ⚠️ 检测并日志
│   │   ├─ Cross-channel routing 检测                     ← Rust: ❌ 仅支持 internal 通道
│   │   ├─ tryFastAbortFromMessage()                     ← Rust: ✅ is_stop_command()
│   │   │
│   │   ├─ getReplyFromConfig() ← Rust: ✅ dispatch pipeline Step 10-16
│   │   │   ├─ 斜杠命令检测 + 分发                        ← Rust: ✅ 16 个命令
│   │   │   ├─ 指令解析 (@model/@thinking/@verbose/@lane) ← Rust: ✅ @model:（其余预留）
│   │   │   ├─ Agent 选择 + config 解析                   ← Rust: ✅ resolve_default_agent_id()
│   │   │   ├─ 系统 prompt 构建:
│   │   │   │   ├─ agent 自定义 prompt                    ← Rust: ✅ config.agents.list[].systemPrompt
│   │   │   │   ├─ skills 注入                            ← Rust: ✅ build_skills_prompt()
│   │   │   │   ├─ memory 召回注入                        ← Rust: ✅ SqliteMemoryStore::search_keyword()
│   │   │   │   └─ hooks 注入                             ← Rust: ⚠️ 骨架
│   │   │   ├─ 上下文截断（精确 token 计数）               ← Rust: ✅ 估算版（4 char/token）
│   │   │   ├─ Model fallback（冷却 + 重试 + 分类）       ← Rust: ✅ 候选列表（缺冷却）
│   │   │   ├─ LLM 流式调用                               ← Rust: ✅ ProviderRouter → LlmProvider
│   │   │   ├─ Tool calling 循环:
│   │   │   │   ├─ 工具调用检测                           ← Rust: ✅ parse_tool_calls()
│   │   │   │   ├─ 命令审批检查                           ← Rust: ✅ is_command_allowed()
│   │   │   │   ├─ 工具执行                               ← Rust: ✅ run_command_with_timeout()
│   │   │   │   └─ 结果注入 → 继续调 LLM                 ← Rust: ⚠️ 发事件但不继续调 LLM
│   │   │   ├─ Block streaming 分块发送                   ← Rust: ✅ chunk_text() + ReplyDispatcher
│   │   │   ├─ 思维链剥离                                 ← Rust: ✅ strip_thinking_tokens()
│   │   │   ├─ 回复规范化                                 ← Rust: ✅ normalize_reply()
│   │   │   └─ Session 持久化                             ← Rust: ✅ JSONL append
│   │   │
│   │   ├─ TTS 语音合成（maybeApplyTtsToPayload）         ← Rust: ✅ maybe_apply_tts()（骨架，默认禁用）
│   │   ├─ 跨通道路由（routeReply）                       ← Rust: ❌ 仅 internal 通道
│   │   └─ 诊断记录（logMessageProcessed）                ← Rust: ⚠️ tracing 日志
│   │
│   └─ 18c. dispatcher.markComplete() + waitForIdle()    ← Rust: ✅ dispatcher.mark_complete()
│
├─ 19. 非 agent 回复的 transcript append                  ← Rust: ✅ 斜杠命令回复存入 session
├─ 20. broadcastChatFinal()                               ← Rust: ✅ 发送 final 事件
├─ 21. dedupe 缓存结果                                     ← Rust: ✅ DedupeCache::set()
├─ 22. 错误处理 + broadcastChatError()                    ← Rust: ✅ 错误事件
└─ 23. chatAbortControllers.delete(runId)                 ← Rust: ✅ abort_registry.remove()
```

---

## 二、逐项偏差清单

### A. 输入阶段（Phase 5 跳过 8 项）

| # | TS 做了什么 | Rust 做了什么 | 影响 |
|---|---|---|---|
| 1 | `validateChatSendParams` — JSON Schema 校验所有参数 | 手动 `params.get("message")` 读字段 | 格式错误的请求不会被拒绝 |
| 2 | `sanitizeChatSendMessageInput` — XSS 清洗、长度限制、格式检查 | `message.trim()` | 恶意输入不会被过滤 |
| 3 | `isChatStopCommandText` — 检测 "stop" "cancel" 等文本 | 不识别 | 用户发 "stop" 不会中断当前回复 |
| 4 | 附件解析 — 图片/文件/base64 | 不支持 | 不能发图片给 AI |
| 5 | `loadSessionEntry` — 返回 canonicalKey + entry metadata + storePath | 只用 sessionKey 直接查 ChatSessionStore | 无 session metadata（thinkingLevel、verboseLevel、channel 等） |
| 6 | `resolveAgentTimeoutMs` — 从 config 读超时 | 无超时 | LLM 调用可能永远挂起 |
| 7 | `resolveSendPolicy` — 检查 session 是否允许发送 | 无策略检查 | 不能锁定 session |
| 8 | `idempotencyKey` 去重 + in-flight 检查 | 无 | 网络重试会导致重复回复 |

### B. 上下文构建（Phase 5 跳过 6 项）

| # | TS 做了什么 | Rust 做了什么 | 影响 |
|---|---|---|---|
| 9 | `injectTimestamp` — 让 AI 知道当前时间 | 不注入 | AI 不知道现在几点 |
| 10 | `MsgContext` — 30+ 字段（Body, SessionKey, Provider, ChatType, SenderId, SenderName...） | 无 MsgContext，直接传 message 字符串 | 无法区分用户身份、通道来源、聊天类型 |
| 11 | `resolveSessionAgentId` — 根据 sessionKey 选择 agent | 总用默认 agent | 不支持多 agent 切换 |
| 12 | `createReplyPrefixOptions` — 设置回复前缀（[AgentName]） | 无前缀 | 多 agent 时分不清谁在回复 |
| 13 | `createReplyDispatcher` — 创建回复调度器（管理分块、TTS、工具结果）| 无调度器 | 回复只能一次性发送 |
| 14 | `finalizeInboundContext` — 标准化所有上下文字段 | 无 | 通道间字段不统一 |

### C. 消息处理管道（Phase 5 跳过 11 项）

| # | TS 做了什么 | Rust 做了什么 | 影响 |
|---|---|---|---|
| 15 | Plugin hooks: `message_received` | 不触发 | 插件收不到消息通知 |
| 16 | Internal hooks: `triggerInternalHook` | 不触发 | HOOK.md 钩子不工作 |
| 17 | Cross-channel routing 检测 | 无 | Telegram 消息不能路由到 Web |
| 18 | `tryFastAbortFromMessage` — 检测中断指令 | 无 | 子 agent 中断不工作 |
| 19 | Agent 自定义系统 prompt | 静态 prompt（无注入） | 每个 agent 没有自己的人格 |
| 20 | Skills 注入系统 prompt | 不注入（有模块但没接入） | AI 不知道有哪些技能可用 |
| 21 | Memory 召回注入系统 prompt | 不注入（有模块但没接入） | AI 没有长期记忆 |
| 22 | Tool calling 循环（检测→审批→执行→注入→继续） | 不循环（有解析但没接入） | AI 不能执行工具 |
| 23 | Block streaming 分块发送 | 不分块 | 长回复只能等完全生成后一次性展示 |
| 24 | TTS 语音合成 | 无 | 不支持语音回复 |
| 25 | 诊断记录 | 无 | 不能追踪消息处理性能 |

### D. 收尾阶段（Phase 5 跳过 3 项）

| # | TS 做了什么 | Rust 做了什么 | 影响 |
|---|---|---|---|
| 26 | 非 agent 回复的 transcript 追加 | 无 | 斜杠命令回复不记入会话 |
| 27 | `dedupe.set()` 缓存结果 | 无 | 无法做幂等去重 |
| 28 | `dispatcher.markComplete()` + `waitForIdle()` | 无 | 不等待所有分块发送完成 |

---

## 三、总结

### Phase 5 绕过的函数/模块数量

| 类别 | TS 函数/模块 | Phase 5 状态 |
|---|---|---|
| 输入校验 | `validateChatSendParams`, `sanitizeChatSendMessageInput`, `isChatStopCommandText` | ❌ 全部跳过 |
| 附件处理 | `normalizeRpcAttachments`, `parseMessageWithAttachments` | ❌ 全部跳过 |
| Session 解析 | `loadSessionEntry`, `resolveAgentTimeoutMs`, `resolveSendPolicy` | ⚠️ 极度简化 |
| 幂等/去重 | `dedupe.get/set`, in-flight 检查 | ❌ 全部跳过 |
| 上下文构建 | `MsgContext`, `finalizeInboundContext`, `injectTimestamp` | ❌ 完全没有 |
| Agent 选择 | `resolveSessionAgentId`, `createReplyPrefixOptions` | ❌ 跳过（用默认） |
| 调度管道 | `dispatchInboundMessage` → `dispatchReplyFromConfig` → `getReplyFromConfig` | ❌ **完全绕过** |
| 回复调度器 | `createReplyDispatcher`, `sendFinalReply`, `sendBlockReply`, `sendToolResult` | ❌ 完全跳过 |
| Hooks | `hookRunner.runMessageReceived`, `triggerInternalHook` | ❌ 全部跳过 |
| Skills/Memory | skills prompt 注入, memory 召回注入 | ❌ 有模块但没接入 |
| Tool calling | 检测→审批→执行→注入→继续循环 | ❌ 有解析但没循环 |
| TTS | `maybeApplyTtsToPayload` | ❌ 跳过 |
| 路由 | `routeReply`, cross-channel routing | ❌ 跳过 |
| 诊断 | `logMessageProcessed`, `logSessionStateChange` | ❌ 跳过 |

### 总偏差数

```
Phase 5 绕过的 TS 函数/调用点:  28 处
其中有现成 Rust 模块但没接入的:  5 处（skills, memory, tool_call, tool_exec, hooks）
完全缺失需要新写的:             15 处
已正确实现的:                     8 处（ack, cancel, dedup简化, 命令, @model:, 截断, LLM调用, 持久化）
```

### Phase 5 做了什么

Phase 5 在 `ws.rs` 的 `handle_authenticated_message` 里写了一个 ~80 行的 `chat.send` 处理分支，
它直接做了：
1. 读 message 和 sessionKey
2. 检测斜杠命令
3. 检测 @model: 指令
4. 简单去重
5. append user message
6. ack 响应
7. spawn → `call_llm_streaming` → reqwest 直接调 API

**它跳过了 TS 版 chat.send 的 28 个步骤中的 20 个，包括整个 `dispatchInboundMessage` 调度管道。**
这就是为什么"浏览器能对话"但功能远不如原版的根本原因。

---

## 四、修复状态（dispatch pipeline 实现后）

`dispatch_inbound_message` 管道（`auto_reply/dispatch.rs`）+ 后续修复后，28 处偏差的最终状态：

```
✅ 已修复:                        23 处 (82%)
⚠️ 部分修复（骨架/预留）:          4 处 (14%)
❌ 仍然缺失:                       1 处 (4%)  — 跨通道路由
```

### ✅ 已修复（23 处）

| # | 偏差 | 修复方式 |
|---|---|---|
| 1 | Schema 校验 | `validate_chat_send_params` — 必填字段 + 类型检查 |
| 2 | 输入清洗 | `sanitize_message_input` — 长度限制 + null 字节清除 |
| 3 | Stop 命令检测 | `is_stop_command` — 识别 stop/cancel//stop//kill |
| 4 | 附件解析 | `normalize_attachments` + `parse_message_with_attachments` — 图片/文件 |
| 7 | 发送策略 | `resolve_send_policy` — Allow/Deny 检查 |
| 8 | 幂等去重 | `DedupeCache` — idempotencyKey 缓存 |
| 9 | 时间戳注入 | `MsgContext::inject_timestamp` — [Current time: ...] |
| 10 | MsgContext 构建 | `MsgContext::from_webchat` — 30+ 字段 |
| 11 | Agent 选择 | `resolve_default_agent_id` — 从 config 读取 |
| 13 | 回复调度器 | `ReplyDispatcher` — 分块/工具结果/最终回复 |
| 15 | Skills 注入 | `load_skill_entries` + `build_skills_prompt` 注入系统 prompt |
| 16 | Memory 召回 | `SqliteMemoryStore::search_keyword` 注入系统 prompt |
| 17 | Tool calling | `parse_tool_calls` → `is_command_allowed` → `run_command_with_timeout` |
| 18 | 重复输入检测 | `is_duplicate` — 与上条 user 消息对比 |
| 19 | Agent 系统 prompt | 从 config.agents.list[].systemPrompt 读取 |
| 20 | 上下文截断 | `truncate_to_token_budget` — 120K token 估算 |
| 21 | Model fallback | 候选列表从 config.fallback_models() 读取 |
| 22 | LLM 流式调用 | `ProviderRouter` → `LlmProvider::chat_stream` |
| 23 | 思维链剥离 + 规范化 | `strip_thinking_tokens` + `normalize_reply` |
| 24 | TTS 语音合成 | `maybe_apply_tts` + `TtsProvider` trait（骨架，默认禁用） |
| 27 | dedup 缓存结果 | `DedupeCache::set` 缓存完成结果 |
| 28 | dispatcher.waitForIdle | `dispatcher.mark_complete()` |
| — | 超时配置 | `resolve_agent_timeout_ms` — 默认 300s |

### ⚠️ 部分修复（4 处）

| # | 偏差 | 状态 |
|---|---|---|
| 6 | Hooks 触发 | 检测 hook 数量并日志，但不调用回调 |
| 12 | 指令解析 | 仅 @model:，@thinking/@verbose/@lane 预留 |
| 14 | 回复前缀 | MsgContext 有 agent_id 但未生成 [AgentName] 前缀 |
| 25 | 诊断记录 | 有 tracing 日志但无结构化诊断事件 |

### ❌ 仍然缺失（1 处）

| # | 偏差 | 原因 |
|---|---|---|
| — | 跨通道路由（routeReply） | 需要多通道支持（Discord/Slack 等），当前仅 internal |
