# 青龙小说助手

一个可暂停、可恢复的长篇小说全流程创作工作台。它把
`oh-story-claudecode` 的写作 Skill、Agent 分工和门禁思想改造成可运行的
Web 软件：从故事圣经、全书大纲到逐章生成、长篇记忆、自动审稿和正文导出。

## 已实现

- 新建长篇小说工程：题材、平台、目标字数、情绪与一句话创意。
- 故事圣经：读者契约、主角、世界规则、核心冲突与终局储备。
- 全书架构：四阶段规划及全部章节滚动细纲。
- 逐章流水线：上下文召回、正文生成、事实提取、质量审查与状态提交。
- 长篇记忆：角色、伏笔、时间线、世界规则和关系变化。
- 质量门禁：无细纲不写正文；逐章串行；审稿记录可追踪。
- 断点恢复：项目、章节、记忆、运行日志持久化到 D1。
- 内置演示生成器：没有模型密钥时也可完整体验工作流。
- OpenAI-compatible 模型网关：配置服务端环境变量后自动切换真实模型。
- TXT 正文导出及上游 MIT 许可证归因。

## 本地运行

需要 Node.js 22 或更高版本。

```bash
npm install
npm run dev
```

首次打开会自动创建一个《山海夜航》示例项目。点击“新建长篇”可以创建自己的作品，
点击“自动运行到完成”会按工作流逐步推进。项目使用 Cloudflare D1；本地开发数据库由
开发服务器提供。

## 接入真实大模型

复制 `.env.example` 为 `.env.local`，填入服务端环境变量：

```env
LLM_API_KEY=your-server-side-key
LLM_BASE_URL=https://api.example.com/v1
LLM_MODEL=your-model-id
LLM_PROVIDER_NAME=显示名称
```

接口需要兼容 `POST /chat/completions`。密钥只保存在服务端环境，不会进入浏览器或数据库。
未同时配置 `LLM_API_KEY` 和 `LLM_MODEL` 时，应用使用内置演示引擎。

## Windows 桌面版

桌面端使用 Tauri 2、React 和本地 SQLite。项目、章节、记忆与运行记录均保存在
当前 Windows 用户的应用数据目录，不依赖浏览器或云端 D1。

```bash
npm run desktop:dev-app
npm run desktop:build
```

桌面应用内可以打开“模型设置”，配置 OpenAI-compatible 接口、模型 ID 和 API Key；
未配置时继续使用内置演示引擎。安装包由 Tauri 写入
`src-tauri/target/release/bundle/nsis/`。

## 数据结构

- `projects`：小说项目与工作流状态。
- `artifacts`：故事圣经、全书大纲、终审报告及版本。
- `chapters`：细纲、正文、摘要、字数和审稿分。
- `memory_items`：角色、伏笔、时间线、世界规则与关系。
- `generation_runs`：每次生成任务的状态、模型和 Token。
- `review_issues`：审稿问题与修复状态。

## 上游项目

上游源码已下载到本地 `vendor/oh-story-claudecode/`，固定版本：
`964d6bfdb7b78b225591e4b35bfa00d245d4f9a2`。

许可证和归因见 `THIRD_PARTY_NOTICES.md`。上游项目采用 MIT License。

## 部署

该项目使用 Vinext 和 Cloudflare Worker-compatible 输出。构建命令：

```bash
npm run build
npm test
```
