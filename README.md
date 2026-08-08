# 青龙小说助手

青龙小说助手是一款 Windows 本地小说创作工作台，覆盖长篇、短篇、公开榜单调研、
Skill 编排和版本管理。项目只保留 Tauri 桌面端，使用 React、Rust 与 SQLite，
不依赖 Web 后端或云端部署。

## 主要能力

- 长篇创作：故事圣经、全书架构、滚动细纲、逐章正文、事实记忆和质量审查。
- 短篇创作：知乎、番茄短故事、小程序、七猫短篇和通用短篇预设；支持引导式与一键生成。
- 章节工作台：修改标题、细纲、正文和摘要；每次保存生成不可变版本，可查看和恢复历史。
- 分析失效保护：人工改稿后自动将摘要、记忆和审稿标记为过期，由用户主动重新分析。
- 自动扫榜：隔离启动专用 Chrome，通过 CDP 采集起点、番茄、七猫、晋江和刺猬猫公开榜单，
  生成结构化条目与趋势报告，并可挂接到小说工程作为研究资料。
- Skill 管理：内置管理上游项目的 13 个 Skill，可编辑草稿、发布版本、切换生效版本、停用、
  删除非内置版本，并手动从 GitHub 拉取上游内容做差异审核。
- 多模型档案：每个 Skill 可绑定不同的 OpenAI-compatible 模型；可按档案设置 AI 调用间隔，访问令牌保存在 Windows 凭据管理器。
- 网页模型适配：可连接用户本人有权使用的 DeepSeek 或智谱清言网页账号，在网页端允许的免费额度内生成文章，无需另购 API 额度。
- 统一回收站：工程、章节、素材、记忆、审稿问题、运行记录、扫榜数据、模型和非内置 Skill
  版本均可删除后恢复；永久删除由用户明确执行。
- 本地优先：工程、章节、版本、记忆、报告和运行日志存入本地 SQLite；支持 TXT 正文导出。
- 演示引擎：未配置模型密钥时仍可体验核心写作流程。

扫榜只读取无需登录即可访问的公开页面，并进行限速。遇到登录、验证码或平台限制时，
软件会要求用户处理，不实现绕过机制。

## 开发环境

- Windows 10/11
- Node.js 22 或更高版本
- Rust stable 与 Microsoft C++ Build Tools
- Microsoft Edge WebView2 Runtime

安装依赖并启动桌面开发版：

```bash
npm install
npm run dev
```

## 模型与 Skill 设置

在“模型”页面建立一个或多个模型档案，普通档案填写 OpenAI-compatible 接口地址和模型 ID；
也可以选择 DeepSeek 或智谱清言网页反代，此时填写本人账号的 Bearer 令牌，系统会自动使用对应网页接口。
在“Skills”页面为具体 Skill 选择模型档案。调用间隔范围为
0～300 秒，0 表示不限制，新建档案默认 3 秒。该间隔对写作、章节重分析和扫榜报告等所有
使用该档案的 AI 请求生效。未配置模型时，
写作流程使用内置演示引擎。

普通接口需要兼容 `POST /chat/completions`，并使用 Bearer 令牌认证。DeepSeek 网页反代档案会自动
填入 `https://chat.deepseek.com/api/v0` 和 `deepseek-web`，不需要手动填写 Base URL 或模型 ID。

网页 Bearer 令牌必须来自用户本人有权使用的网页账号；网页端的额度、登录状态和服务规则
仍然有效。非敏感配置和小说数据只保存在当前 Windows 用户的应用数据目录中，访问令牌单独保存在
Windows 凭据管理器，不经过 Web 后端。

### DeepSeek 网页反代

桌面端“模型档案”直接提供 DeepSeek 网页适配器。它在本地把模型请求转换成 DeepSeek 网页会话、
PoW 和 SSE 协议，再将最终文本交给现有 JSON 解析流程，不需要单独启动端口或配置网页选择器。

使用步骤：

1. 在“模型档案”中选择“DeepSeek 网页反代（Bearer）”。
2. 粘贴本人 DeepSeek 网页账号的 Bearer 令牌并保存。
3. 将档案设为默认模型，或绑定到需要使用的 Skill。

适配器不会读取日常浏览器 Cookie，也不会绕过验证码、风控、订阅、速率限制或额度；如果上游返回
网页安全校验，需要稍后重试或改用官方 API。

调用间隔可以降低请求过快导致的 HTTP 429 概率，但不能恢复已经耗尽的模型账户额度。
出现 `exceeded your current quota` 或 `billing details` 时，需要检查模型服务商的套餐、余额和账单。

### 智谱清言网页反代

智谱清言适配器同样使用用户本人账号的 Bearer 令牌。推荐在“模型档案”中启动隔离网页登录，
登录后发送一条测试消息；应用会从当前公开的 `main.*.js` 资源自动发现网页签名参数，并保存到
Windows 凭据库（有效期 7 天）以供下次启动复用，不写入源码、数据库、响应日志或安装包。维护者也可以用
`QINGLONG_ZHIPU_WEB_SIGN_SECRET` 环境变量显式覆盖自动发现结果。网页协议可能发生变化，使用时
仍须遵守智谱清言的服务条款、额度和风控要求。

如果只手工粘贴 Bearer 令牌而没有设置上述环境变量，仍需至少运行一次隔离网页登录，
让应用取得当前网页脚本地址；否则入口 WAF 可能阻止无浏览器上下文的资源发现。

网页反代的完整响应诊断日志默认关闭；仅在本机临时设置
`QINGLONG_WEB_RESPONSE_DEBUG=1` 时才会写入 `%LOCALAPPDATA%\QinglongStoryStudio\logs`，
排错完成后应立即取消该变量并删除包含正文内容的诊断日志。

“检查上游更新”只会创建待审核草稿，不会自动覆盖当前生效版本。

## 构建与检查

```bash
npm run check
npm run build
```

Windows 安装包输出到：

```text
src-tauri/target/release/bundle/nsis/
```

## 目录结构

- `desktop/`：React 桌面界面、Tauri 命令桥接和 TypeScript 数据契约。
- `src-tauri/src/browser.rs`：隔离浏览器启动、状态检测和 CDP 调用。
- `src-tauri/src/scan.rs`：平台入口、榜单采集、任务状态和报告生成。
- `src-tauri/src/db.rs`：SQLite 数据、版本、回收站、Skill 与模型档案。
- `src-tauri/src/engine.rs`：长短篇写作、章节重分析和报告生成。
- `vite.desktop.config.ts`：桌面界面构建配置。

## 上游项目

本项目基于 [worldwonderer/oh-story-claudecode](https://github.com/worldwonderer/oh-story-claudecode)
的写作流程和 Skill 体系开发。许可证和归因见 `THIRD_PARTY_NOTICES.md`。

## 隐私与公开仓库

本仓库不包含本地数据库、账号令牌、密码、业务截图、宣传视频、运行日志或软著申请材料。
这些内容由 `.gitignore` 排除；提交前仍应使用虚构数据检查截图和录屏。
