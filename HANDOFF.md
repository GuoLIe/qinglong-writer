# 青龙小说助手 V1.0 开发交接文档

> 文档日期：2026-07-23
> 应用版本：0.2.0
> 代码目录：`D:\workspace\青龙小说助手\V1.0`
> 当前形态：Windows 本地桌面应用，无 Web 端、无 Web 后端
> 上游参考：[worldwonderer/oh-story-claudecode](https://github.com/worldwonderer/oh-story-claudecode)

## 1. 项目概述

青龙小说助手是一款面向网文作者的本地创作工作台，目标是把“创意 → 结构 → 逐章写作 → 长期记忆 → 审稿 → 导出”变成可恢复、可检查、可修改的工程化流程，同时把公开榜单调研、Skill 编排和模型配置纳入同一个桌面应用。

项目早期包含 Web 形态，当前已经删除 Web 端，只保留 Tauri 桌面端。应用数据存放在当前 Windows 用户目录中，小说正文不经过自建服务器。

当前核心能力：

- 长篇小说分阶段生成。
- 短篇小说分步或一键生成。
- 章节编辑、不可变历史版本和重新分析。
- 五个平台的公开榜单浏览器自动化入口。
- 13 个上游 Skill 的目录、草稿、发布、激活和更新管理。
- 多模型档案以及按 Skill 绑定模型。
- 可恢复删除和统一回收站。
- TXT 正文导出。

## 2. 产品边界

### 2.1 当前产品定位

- 单机、单用户、Windows 优先。
- 本地 SQLite 保存项目数据。
- 通过 OpenAI-compatible `POST /chat/completions` 调用模型。
- 未配置模型时使用内置演示引擎，保证流程可以运行。
- 榜单采集只处理无需绕过安全措施即可访问的公开页面。

### 2.2 明确不做的事项

- 不提供账号体系、云同步或多人协作。
- 不绕过登录、验证码、滑块或平台访问限制。
- 不读取用户日常 Chrome 档案、Cookie 或凭据。
- 不自动发布小说、评论、投票或代替用户操作平台账号。
- 不自动覆盖当前生效的 Skill 版本。
- 不复刻具体作品、作者、角色或受版权保护的正文。

## 3. 核心设计逻辑

### 3.1 本地优先

小说、章节、版本、记忆、审稿记录和扫榜报告存放在本机 SQLite。模型访问令牌不进入 SQLite，而是写入 Windows 凭据管理器；反代的上游密钥只由反代服务持有。

### 3.2 状态机驱动创作

应用不使用一个超长提示词一次性生成整本小说，而是把项目拆成确定的阶段。每次“生成下一步”只执行当前阶段，并在成功后推进状态；失败时记录运行日志，不推进章节号。

### 3.3 AI 输出与业务数据分离

模型只负责返回结构化内容。Rust 层负责：

- 校验和兼容模型 JSON。
- 生成缺失的非核心元数据。
- 计算字数。
- 更新章节状态。
- 生成历史快照。
- 写入记忆和审稿数据。
- 推进项目状态。

模型返回不完整时，不允许直接破坏现有项目数据。

### 3.4 用户正文优先

章节允许人工修改。人工保存或恢复历史版本后，旧摘要、记忆和审稿结论会被标记为 `stale`，但不会自动覆盖。用户点击“重新分析”后才重建衍生数据。

### 3.5 Skill 与模型解耦

写作流程通过 Skill slug 选择活动版本，再由该版本决定模型档案。这样可以让长篇写作、短篇写作和扫榜报告使用不同模型及提示指令。

### 3.6 浏览器隔离

扫榜使用单独的 Chrome 用户目录和固定 CDP 端口，不连接日常 Chrome 档案。登录或验证码出现时，任务进入 `needs_user`，等待用户在专用窗口中处理。

### 3.7 删除可恢复

普通删除只写入 `trash_items`，业务查询通过 `NOT EXISTS` 隐藏被删除对象。只有用户在回收站中明确执行永久删除时，才删除实体和关联数据。

## 4. 技术架构

```mermaid
flowchart LR
    U["用户"] --> UI["React 桌面界面"]
    UI --> B["TypeScript Tauri Bridge"]
    B --> C["Rust Command Layer"]
    C --> E["创作引擎 engine.rs"]
    C --> S["扫榜引擎 scan.rs"]
    C --> D["数据层 db.rs"]
    E --> LLM["OpenAI-compatible 模型"]
    S --> CDP["独立 Chrome / CDP"]
    S --> E
    D --> DB["SQLite WAL"]
    D --> KR["Windows 凭据管理器"]
    C --> FS["TXT 导出 / 本地文件"]
```

### 4.1 技术栈

| 层 | 技术 | 说明 |
|---|---|---|
| 桌面容器 | Tauri 2 | Windows 主窗口、命令调用、NSIS 打包 |
| 前端 | React 19 + TypeScript 5.9 | 单页桌面工作台 |
| 构建 | Vite 8 | 开发服务器和生产静态资源 |
| 后端 | Rust 2021 | 业务状态机、数据、模型、浏览器自动化 |
| 数据库 | SQLite / rusqlite bundled | 单文件数据库，启用 WAL |
| 模型调用 | reqwest | OpenAI-compatible Chat Completions |
| 凭据 | keyring | Windows Credential Manager |
| 浏览器自动化 | Chrome DevTools Protocol | tokio-tungstenite 直接连接 WebSocket |
| 安装包 | NSIS | 当前用户安装模式 |

### 4.2 关键源码

| 文件 | 职责 |
|---|---|
| `desktop/Studio.tsx` | 所有桌面页面、工作流交互和弹窗 |
| `desktop/bridge.ts` | TypeScript 到 Tauri command 的桥接 |
| `desktop/types.ts` | 前端数据契约 |
| `desktop/globals.css` | 桌面视觉系统和响应式布局 |
| `src-tauri/src/lib.rs` | Tauri command 注册、导出、上游 Skill 更新 |
| `src-tauri/src/models.rs` | Rust 领域模型和序列化契约 |
| `src-tauri/src/db.rs` | SQLite 初始化、迁移、查询、版本和回收站 |
| `src-tauri/src/engine.rs` | 长短篇状态机、模型请求、容错和演示引擎 |
| `src-tauri/src/browser.rs` | 独立 Chrome 启动、CDP 连接和页面执行 |
| `src-tauri/src/scan.rs` | 五平台入口、DOM 采集、任务状态和报告 |
| `src-tauri/tauri.conf.json` | 桌面窗口、构建和 NSIS 配置 |

## 5. 创作工作流

### 5.1 长篇状态机

```mermaid
stateDiagram-v2
    [*] --> setup
    setup: 故事圣经
    setup --> outline
    outline: 全书架构与章节细纲
    outline --> drafting
    drafting: 逐章正文、摘要、记忆、审稿
    drafting --> drafting: 下一章
    drafting --> review: 全部章节完成
    review: 全书终审报告
    review --> finished
    finished --> [*]
```

阶段说明：

1. `setup`：生成读者契约、主角、世界规则、核心冲突和终局储备，保存为 `story_bible` 文档。
2. `outline`：生成全书四阶段架构和章节细纲，保存 `master_outline`，并为全部章节建立计划。模型只给部分章节时，其余章节用规则引擎补齐。
3. `drafting`：按章节号串行生成正文。每章成功后保存正文、摘要、记忆事实、审稿记录、章节快照和运行记录。
4. `review`：检查完成章节、待重新分析内容和基础结构，形成终审文档后进入 `finished`。

单章生成上下文由以下内容组成：

- 当前章节细纲。
- 故事圣经或短篇创作卡，最多加载约 4500 字符。
- 最近 3 个已完成章节摘要。
- 最多 18 条高优先级结构化记忆。
- 当前活动 Skill 的 Markdown 指令。

目标长度：长篇单章约 1800–2600 个中文字符。

### 5.2 短篇状态机

```mermaid
stateDiagram-v2
    [*] --> short_concept
    short_concept: 短篇创作卡与核心反转
    short_concept --> short_outline
    short_outline: 8-20 节分节大纲
    short_outline --> short_drafting
    short_drafting: 分节正文与记忆
    short_drafting --> short_drafting: 下一节
    short_drafting --> short_review
    short_review: 短篇终审
    short_review --> finished
    finished --> [*]
```

已提供的短篇平台预设：

- 知乎盐选。
- 番茄短故事。
- 小程序短篇。
- 七猫短篇。
- 通用短篇。

短篇输入包含目标情绪、叙事视角、分节数和工作流模式。`guided` 每次由用户触发下一步；`one_click` 在前端用连续调用自动推进，仍然是一阶段一事务，不是单次模型请求。

目标长度：短篇每节约 800–1800 个中文字符；总目标字数限制为 8000–30000 字。

### 5.3 模型输出容错

模型回复首先从 `choices[0].message.content` 读取，支持：

- 纯 JSON。
- Markdown `json` 代码块。
- 回复前后包含解释文字，但正文中存在完整 JSON 对象。

章节生成已针对常见不完整返回做容错：

- `content` 也接受 `body`、`text`、`chapterContent` 或 `chapter.content`。
- `summary` 也接受 `synopsis`、`chapterSummary`、`摘要` 或 `analysis.summary`。
- 缺少摘要时从正文前 160 个紧凑字符生成本地摘要。
- 缺少 facts 时生成基础时间线事实。
- 缺少 review 时生成基础校验记录。
- 事实重要度和审稿分数自动限制到 1–100。
- 真正缺少正文时仍然报错，不写入数据库。

该逻辑修复了 `missing field summary` 导致有效正文被整体拒绝的问题。

## 6. 章节编辑与版本管理

章节工作台支持修改：

- 标题。
- 细纲。
- 正文。
- 摘要。

版本规则：

- 模型生成、人工保存、历史恢复和重新分析都会写入 `chapter_revisions`。
- 每章版本号单独递增。
- 历史版本不可直接覆盖编辑。
- 恢复历史版本前，当前内容仍会保留为一个版本。
- 人工保存和历史恢复后，`chapter_analysis.analysis_status` 设为 `stale`。
- 点击“重新分析”后，删除该章旧记忆和审稿记录，基于当前正文重新生成，再标记为 `current`。

## 7. 长期记忆与审稿

结构化记忆类型：

- `character`：角色状态。
- `foreshadow`：伏笔。
- `timeline`：时间线。
- `world`：世界规则。
- `relationship`：关系变化。

记忆按重要度和章节号排序，项目工作台最多加载 60 条，单章生成最多使用 18 条。

每章保存一个审稿结果，包括分数、类别和说明。当前属于轻量质量门禁，不是完整的多代理审稿系统。

## 8. 模型档案

支持保存多个模型档案：

- 显示名称。
- 连接方式：OpenAI 兼容接口，或 DeepSeek 网页反代。
- Base URL、模型 ID、服务商名称（DeepSeek 网页反代会自动填充）。
- Bearer 访问令牌。
- 是否默认。
- 调用间隔，单位毫秒，界面按秒编辑；范围 `0..=300000`，`0` 表示不限制。

### 8.1 DeepSeek 网页反代

模型档案增加 `adapter_mode`：

- `openai`：调用 `{base_url}/chat/completions`，使用 Bearer 令牌。
- `deepseek_web`：自动固定 `https://chat.deepseek.com/api/v0` 和 `deepseek-web`，
  由 `deepseek_web.rs` 创建网页会话、申请 PoW、调用 SSE completion，再转换为内部 JSON。

用户只需要填写本人有权使用的 DeepSeek 网页 Bearer 令牌。适配器不会读取日常浏览器 Cookie，
也不会绕过验证码、Cloudflare、风控、订阅、速率限制或额度。

Bearer 访问令牌存储位置：

- 服务名：`com.qinglong.storyassistant`。
- 旧默认凭据账户：`llm-api-key`。
- 多档案凭据账户：`model-profile:<profile_id>`。

选择顺序：

1. 当前 Skill 活动版本绑定的模型档案。
2. 默认模型档案。
3. 兼容旧版本的 `model-settings.json`。

模型 ID 为空时进入演示引擎；模型档案已填写但 Bearer 令牌为空时明确报配置错误，不会静默使用演示内容。

模型请求参数：

- OpenAI 模式接口：`{base_url}/chat/completions`。
- DeepSeek 网页模式：`chat.deepseek.com/api/v0/chat_session/create`、
  `chat/create_pow_challenge` 和 `chat/completion`。
- OpenAI 模式超时：90 秒；网页模式超时：180 秒。
- OpenAI 模式 temperature：0.82；网页模式关闭 search，按模型名判断 thinking。
- 认证：始终使用 Bearer Token。
- HTTP 401/403、404、429、超时和无效 JSON 分别转换为可读错误。
- 所有写作、章节重分析与扫榜报告请求统一经过 `engine.rs` 的档案级节流器。
- 节流器按 `profile_id` 维护下一次可调用时间；旧设置没有档案 ID 时使用 Base URL 与模型 ID 作为键。
- 并发请求会先预约调用时隙再异步等待，因此同一档案的请求不会同时冲向服务商。

新建档案的界面默认调用间隔为 3 秒；从旧版本迁移的档案默认保持 0 秒，以避免升级后擅自改变既有行为。间隔只在当前进程内调度，应用重启后重新计时。

HTTP 429 错误会进一步区分：

- 错误详情包含 `quota`、`billing`、`余额` 或 `额度`：提示账户额度耗尽，明确说明调用间隔无法恢复余额。
- 其他 429：提示请求过快，并引导用户增大模型档案中的调用间隔。

## 9. Skill 系统

### 9.1 内置目录

| Skill | 中文名 | 类别 | 已接入执行器 |
|---|---|---|---|
| `browser-cdp` | 浏览器 CDP | automation | 是 |
| `story` | 网文工具箱 | router | 否，仅管理 |
| `story-cover` | 小说封面 | media | 否，仅管理 |
| `story-deslop` | 去 AI 味 | quality | 否，仅管理 |
| `story-import` | 导入小说 | utility | 否，仅管理 |
| `story-long-analyze` | 长篇拆文 | analysis | 否，仅管理 |
| `story-long-scan` | 长篇扫榜 | market | 是 |
| `story-long-write` | 长篇写作 | writing | 是 |
| `story-review` | 多视角审稿 | quality | 否，仅管理 |
| `story-setup` | 项目准备 | utility | 否，仅管理 |
| `story-short-analyze` | 短篇拆文 | analysis | 否，仅管理 |
| `story-short-scan` | 短篇扫榜 | market | 否，仅管理 |
| `story-short-write` | 短篇写作 | writing | 是 |

### 9.2 版本规则

- `builtin`：安装时创建的只读基线，不能删除，可停用整个 Skill。
- `user`：用户基于当前版本创建的草稿。
- `upstream`：手动检查 GitHub 后创建的待审核草稿。
- `draft`：可编辑、不可执行。
- `published`：可激活执行。
- 发布草稿时要求 `x.y.z` 版本号，并自动激活。
- 只有已发布且未进入回收站的版本可以激活。
- 正在活动的版本不能删除，需先切换版本。

内置基线使用上游提交 `b1e9ddb1c24dc62bda477daa606baf2967ec6922`。检查上游更新时读取 GitHub `main` 分支的 13 个 `SKILL.md`，按内容 checksum 去重并创建草稿，不会覆盖活动版本。

Windows 网络环境中，更新器先使用 reqwest；若系统代理不被 reqwest 继承，则无窗口调用 PowerShell `Invoke-WebRequest`，并强制 UTF-8 输出。单个 Skill 失败不会中断其他 Skill。

当前开发机已经实测导入 13 个上游草稿；这是本机数据库状态，不会自动包含在全新安装的数据库中。

## 10. 浏览器自动化扫榜

### 10.1 支持入口

| 平台 | 标识 | 当前入口 |
|---|---|---|
| 起点 | `qidian` | 月票榜、三江等 URL 规则 |
| 番茄 | `fanqie` | 男/女频榜单 URL；默认进入首个公开题材榜 |
| 七猫 | `qimao` | 排行页 |
| 晋江 | `jjwxc` | Topten 参数页 |
| 刺猬猫 | `ciweimao` | 排行首页 |

UI 提供月票/收入、大热/阅读、新书、收藏、完结和点击等榜单选项。平台不一定支持每个统一名称，后端会转换成对应 URL 或页面标签。

### 10.2 执行流程

```mermaid
sequenceDiagram
    participant UI as 桌面界面
    participant Scan as Rust 扫榜任务
    participant Chrome as 独立 Chrome
    participant DB as SQLite
    participant Model as 报告模型
    UI->>Scan: 创建并运行任务
    Scan->>Chrome: 启动隔离档案 / CDP 9223
    Scan->>Chrome: 打开榜单并执行 DOM 提取脚本
    alt 登录或验证码
        Scan->>DB: 状态 needs_user
        Scan-->>UI: 提示用户在专用窗口处理
    else 获取条目
        Scan->>DB: 保存 scan_entries
        Scan->>Model: 使用 story-long-scan 生成报告
        Model-->>Scan: Markdown 报告
        Scan->>DB: 保存报告并完成任务
    end
```

隔离浏览器配置：

- 固定端口：`9223`。
- 用户目录：应用数据目录下的 `browser-profile`。
- 不使用系统默认 Chrome Profile。
- 启动参数包含 `--no-first-run`、`--no-default-browser-check`。

页面提取的稳定性策略：

- 起点、番茄和晋江使用明确榜单 URL 时，不再额外按文字点击频道或榜单标签，避免客户端路由重复跳转。
- 番茄的 `_0` 聚合 URL 当前只返回题材导航，不返回书籍；男频默认进入公开题材 `1141`，女频默认进入 `1139`。
- 七猫和刺猬猫的聚合排行页仍使用文字标签导航。
- 页面首次返回零条目时不立即失败；同一页面最多提取 4 次，每次间隔 1.8 秒并再次滚动触发懒加载。
- 连续零条目会记录当前页面标题、实际 URL、全部链接数和候选书籍链接数，不再直接推断用户未登录。
- 明确检测到验证码、安全验证或“登录后继续”时才进入 `needs_user`。

任务状态：`queued`、`running`、`needs_user`、`complete`、`failed`、`cancelled`。

取消是协作式取消：在浏览器采集和报告生成之间检查内存中的取消集合；当前不能中断已经发出的 HTTP 或 CDP 调用。

报告可以关联到任意长篇项目，关系保存在 `project_research_links`。

## 11. 删除与回收站

可进入回收站的实体：

- 项目。
- 章节。
- 核心文档。
- 结构化记忆。
- 审稿记录。
- 生成运行记录。
- 扫榜任务及报告。
- 非内置 Skill 版本。
- 未被 Skill 引用的模型档案。

限制：

- 内置 Skill 基线不能删除，只能停用 Skill。
- 活动 Skill 版本不能删除。
- 运行中的扫榜任务需要先取消。
- 被 Skill 版本引用的模型档案不能删除。

回收站不自动清空。永久删除使用事务处理关联数据；永久删除模型档案时同步清理 Windows 凭据。

## 12. 桌面界面功能

### 12.1 创作工作台

- 项目列表和进度。
- 新建长篇、短篇。
- 生成下一步、连续生成。
- 创作总览。
- 章节/分节工作台。
- 故事记忆。
- 质量审稿。
- 核心文档查看。
- 最近运行记录。
- TXT 正文导出。
- 项目和各类子数据删除。

### 12.2 扫榜研究

- 独立 Chrome 状态。
- 新建、运行、取消、重试和删除任务。
- 扫榜条目表格。
- Markdown 趋势报告。
- 报告关联小说项目。

### 12.3 Skill 管理

- 13 个 Skill 目录。
- 启用/停用。
- 版本卡片。
- Markdown 指令编辑。
- 参数 JSON 和参考资料 JSON。
- 模型档案绑定。
- 草稿保存、发布、激活、删除。
- 手动检查 GitHub 上游更新。

### 12.4 模型档案

- 新建和更新多个模型档案。
- 设置默认档案。
- API Key 写入 Windows 凭据库。
- 删除未被引用的档案。

### 12.5 回收站

- 查看删除时间和实体类型。
- 恢复。
- 单项永久删除。
- 永久清空。

## 13. 数据设计

### 13.1 数据位置

默认应用数据目录：

```text
%APPDATA%\com.qinglong.storyassistant\
```

主要内容：

```text
qinglong-story.db          SQLite 主数据库
qinglong-story.db-wal      SQLite WAL，应用运行时可能存在
qinglong-story.db-shm      SQLite 共享内存，应用运行时可能存在
model-settings.json        旧默认模型的非敏感配置
browser-profile\           扫榜专用 Chrome 用户目录
```

备份数据库前应关闭应用，然后同时确认 `db`、`-wal` 和 `-shm` 状态。不要用仓库文件覆盖该目录。

### 13.2 表分组

| 分组 | 表 |
|---|---|
| 项目 | `projects`、`project_extensions`、`short_story_specs` |
| 内容 | `artifacts`、`chapters`、`chapter_analysis`、`chapter_revisions` |
| 记忆/审稿 | `memory_items`、`review_issues`、`generation_runs` |
| Skill/模型 | `skills`、`skill_versions`、`model_profiles` |
| 扫榜 | `scan_jobs`、`scan_entries`、`scan_reports`、`project_research_links` |
| 删除 | `trash_items` |

数据库使用 `PRAGMA journal_mode=WAL`，当前 `PRAGMA user_version=5`。v3 为 `model_profiles` 新增 `request_interval_ms INTEGER NOT NULL DEFAULT 0`，v5 新增 `adapter_mode TEXT NOT NULL DEFAULT 'openai'`。虽然启用了 `foreign_keys`，现有建表语句多数没有声明外键约束，关联一致性主要由 Rust 事务维护。

## 14. Tauri 命令接口

### 14.1 项目与章节

- `list_projects`
- `get_project_bundle`
- `create_project`
- `update_project_status`
- `generate_next_step`
- `update_chapter`
- `list_chapter_revisions`
- `restore_chapter_revision`
- `reanalyze_chapter`
- `export_novel`

### 14.2 删除

- `delete_entity`
- `list_trash`
- `restore_trash_item`
- `permanently_delete_trash_item`
- `empty_trash`

### 14.3 模型与 Skill

- `list_model_profiles`
- `save_model_profile`
- `get_model_settings` / `save_model_settings`，用于旧默认模型兼容。
- `list_skills`
- `list_skill_versions`
- `save_skill_draft`
- `publish_skill_version`
- `activate_skill_version`
- `set_skill_enabled`
- `check_skill_updates`

### 14.4 扫榜与浏览器

- `create_scan_job`
- `list_scan_jobs`
- `get_scan_bundle`
- `run_scan_job`
- `cancel_scan_job`
- `attach_scan_report`
- `get_browser_status`
- `launch_scan_browser`

新增命令时，需要同时修改 Rust 注册、`desktop/bridge.ts` 和 `desktop/types.ts`。

## 15. 已完成内容与验证结果

| 能力 | 状态 | 说明 |
|---|---|---|
| 仅保留桌面端 | 已完成 | Web 端已删除 |
| 长篇全流程 | 已完成 | 故事圣经、大纲、逐章、终审 |
| 短篇功能 | 已完成 | 五种预设、引导式与一键式 |
| 章节编辑 | 已完成 | 标题、细纲、正文、摘要 |
| 章节版本 | 已完成 | 保存、生成、恢复、分析均留快照 |
| 修改后重分析 | 已完成 | stale/current 状态 |
| 统一删除 | 已完成 | 回收站、恢复、永久删除 |
| Skill 目录 | 已完成 | 13 个 Skill |
| Skill 版本管理 | 已完成 | 草稿、发布、激活、停用、删除 |
| 上游更新 | 已完成 | 13/13 实测导入草稿 |
| 多模型档案 | 已完成 | Skill 级绑定、凭据隔离 |
| 模型调用间隔 | 已完成 | 档案级 0～300 秒、全 AI 请求统一节流 |
| 五平台扫榜入口 | 已完成 | 五个平台均可选择和启动 |
| 起点真实扫榜 | 已验证 | 实测月票榜采集 20 条并生成报告 |
| 其他四平台真实页面回归 | 待补 | URL 和通用提取器已实现，尚未逐平台稳定性验证 |
| TXT 导出 | 已完成 | 使用系统保存对话框 |
| NSIS 安装包 | 已完成 | currentUser 安装模式 |

最近验证记录：

- `npm.cmd run typecheck`：通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：9/9 通过。
- `live_fanqie_extraction_smoke_test`：使用独立 Chrome 现有登录态手动执行通过，真实提取 20 条。
- `npm.cmd run build`：通过。
- Release EXE 与 NSIS 安装包：生成成功。
- 正式版桌面程序：已实机启动和检查。
- 隔离 Chrome：启动成功，未影响日常 Chrome。
- GitHub Skill 更新：Windows 系统代理和 UTF-8 中文内容实测通过。

## 16. 构建与运行

### 16.1 环境

- Windows 10/11。
- Node.js 22.13 或更高。
- Rust stable MSVC toolchain。
- Microsoft C++ Build Tools。
- Microsoft Edge WebView2 Runtime。
- Google Chrome，只有扫榜功能需要。

### 16.2 开发

```powershell
npm install
npm run dev
```

开发模式会启动 Vite 5173 和 Tauri debug 应用。

### 16.3 检查

```powershell
npm run typecheck
npm run build:ui
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
```

聚合检查：

```powershell
npm run check
```

### 16.4 正式构建

```powershell
npm run build
```

输出：

```text
src-tauri\target\release\qinglong-story-studio.exe
src-tauri\target\release\bundle\nsis\青龙小说助手_0.2.0_x64-setup.exe
```

## 17. 已知限制与风险

### 17.1 扫榜稳定性

- 当前使用跨平台通用 DOM 启发式提取器，不是五套完全独立的解析器。
- 只有起点完成真实榜单验收；番茄、七猫、晋江、刺猬猫需要逐站回归。
- 页面改版可能造成作者、题材或指标缺失。
- `detail_depth` 已存入任务，但当前只执行列表页采集，没有逐书详情页采集。
- 固定 CDP 端口 9223 可能与本机其他调试进程冲突。
- 当前只发现 Google Chrome，没有 Edge 兜底。

### 17.2 模型结构化输出

- 章节元数据已经有容错，其余阶段仍要求 `markdown`、`chapters`、`coreReversal` 等指定字段。
- 没有保存模型原始响应；解析失败后无法从运行记录恢复当次文本。
- 尚未使用服务商的 JSON Schema / structured outputs 能力。
- 连续生成由前端定时器驱动，关闭窗口后不会后台继续。

### 17.3 数据与任务

- SQLite 使用单个 `Mutex<Connection>`，适合当前单用户桌面规模，不适合大量并发任务。
- 扫榜取消状态只存在内存，重启应用后不会保留取消集合。
- 没有内置数据库备份、完整项目导入或灾难恢复 UI。
- 空数据库首次启动会写入演示项目 `山海夜航`；正式发布前可考虑改为欢迎向导或示例包。
- 表关系主要靠应用逻辑维护，数据库外键约束不完整。

### 17.4 Skill 管理

- 当前只有 4 个 Skill 真正接入执行器，其余 9 个只有管理能力。
- 上游版本显示和编辑已完成，但尚无左右分栏的可视化差异比较。
- 上游更新记录使用 `github-main` 标签，不是每次解析远端真实 commit SHA。

### 17.5 安全

- `tauri.conf.json` 当前 `csp` 为 `null`，正式分发前应收紧内容安全策略。
- CDP 使用本机固定端口并设置 `--remote-allow-origins=*`，虽然只连接 `127.0.0.1`，仍应评估本机恶意进程访问风险。
- 小说数据库未加密；只能保证 API Key 不写入数据库。
- 外部榜单链接可从 WebView 打开，后续应增加域名白名单和导航策略。

## 18. 建议的后续开发顺序

### P0：稳定性

1. 为五个平台分别实现解析器和 HTML fixture 测试。
2. 保存经脱敏的模型原始响应与解析修复记录，支持失败重试。
3. 增加数据库自动备份、项目级导出和导入。
4. 收紧 CSP、外部导航和 CDP 安全边界。
5. 增加应用异常退出后的 `running` 任务恢复为 `interrupted`。

### P1：功能闭环

1. 实现 `detailDepth=detail` 的详情页限速采集。
2. 接入 `story-review`、`story-deslop`、长短篇拆文和短篇扫榜执行器。
3. 增加 Skill 版本差异视图和真实上游 commit 记录。
4. 增加章节局部重写、扩写、缩写和选区 AI 编辑。
5. 增加卷管理、角色卡和伏笔专用视图。

### P2：体验和扩展

1. 动态选择空闲 CDP 端口，并支持 Edge。
2. 增加任务队列、并发限制和成本预算。
3. 增加 Markdown/EPUB/DOCX 导出。
4. 增加自动保存、快捷键和编辑器搜索。
5. 将大型 `Studio.tsx` 拆分为页面与领域组件。

## 19. 接手开发注意事项

1. 本地应用数据库不在 Git 中，包含用户创作数据和验证数据；测试前先备份，不能删除或覆盖。
2. API Key 在 Windows 凭据管理器中，不要尝试从数据库或日志读取。
3. 修改数据库结构必须新增 migration 并提升 `PRAGMA user_version`，不能修改旧迁移后假设用户会重建数据库。
4. 修改跨端模型字段时，必须同时更新 `models.rs`、`desktop/types.ts` 和桥接调用。
5. 修改创作阶段时，要同步更新后端状态机和前端 `stageNames`。
6. 扫榜站点测试必须限速，只处理公开页面，遇到验证必须停下等待用户。
7. 内置 Skill 不自动覆盖；所有上游更新先保存为草稿。
8. 不要把 `src-tauri/target`、`desktop-dist`、数据库或浏览器 Profile 提交到 Git。

## 20. 当前 Git 状态与关键提交

交接时的关键提交：

```text
b3f9ac3 Handle incomplete chapter metadata from models
64bde64 Add short fiction, ranking scans, and skill management
64bee85 Remove web application and keep desktop client
b772317 Add native Tauri desktop application
224e7c2 Build Qinglong long-form story studio
```

`b3f9ac3` 是最新运行逻辑修复：当模型缺少 `summary` 等可推导元数据时保留正文并本地补齐。

## 21. 交接验收清单

- [ ] 备份 `%APPDATA%\com.qinglong.storyassistant`。
- [ ] 确认 `git status` 无未知改动。
- [ ] 执行 `npm install`。
- [ ] 执行 `npm run check`。
- [ ] 执行 Rust 5 项测试。
- [ ] 启动开发版并打开已有项目。
- [ ] 使用测试模型生成一个章节，确认缺少 summary 时不再失败。
- [ ] 启动独立 Chrome，确认日常 Chrome 未受影响。
- [ ] 对五个平台逐个完成真实页面回归。
- [ ] 构建 NSIS 并完成全新 Windows 用户安装测试。

---

README 用于快速开始；本文档用于开发和维护交接。第三方许可与归因见 `THIRD_PARTY_NOTICES.md`。

## 22. 番茄榜单字体混淆处理

番茄公开榜单页面会把书名、作者、简介中的部分汉字、英文和数字替换为私有区 Unicode 字符，再依赖页面自定义字体显示。普通 WebView 或 SQLite 直接读取时会出现 ``、`` 一类乱码。

当前实现已在 `src-tauri/src/scan.rs` 中内置该字体版本的反向表：

- 新扫榜结果在入库前解码标题、作者、题材、状态、字数、指标和简介；
- 读取历史番茄任务时再次解码，因此旧任务无需删除或重新采集；
- 非番茄平台和普通文本保持原样；
- 单元测试覆盖中文、英文缩写、数字及普通文本不变；
- 若番茄更换字体文件或私有区分配，需重新生成 `FANQIE_FONT_MAP_DATA` 并更新测试样例。

## 23. 新建项目的一句话创意 AI 助手

长篇与短篇的新建项目窗口都已接入 AI 创意助手，入口位于“一句话创意”输入框下方：

- “AI 自动生成”会把当前书名、题材、目标平台、目标字数和创作基调发送给默认模型档案，生成推荐创意与最多 5 条候选；
- 候选创意可以点击回填，回填后仍可在文本框中手动修改；
- 对话框支持继续输入自然语言要求，例如修改主角身份、强化冲突、增加悬疑或保留某个设定，AI 返回后自动更新创意；
- 当前窗口保留最近 12 条对话消息，关闭新建窗口后清空，不写入项目数据库；
- 调用统一经过 `engine::request_json_with_skill`，复用模型认证、错误分类、90 秒超时和模型档案中的调用间隔；
- 后端命令为 `assist_premise`，跨端数据结构为 `PremiseAssistInput`、`PremiseChatMessage` 和 `PremiseAssistResponse`；
- 模型必须返回 JSON；后端兼容 `premise/oneSentence/idea/concept` 和 `alternatives/candidates/ideas` 等常见字段，并对空内容、过短内容及候选重复做校验。
