# 青龙小说助手

青龙小说助手是一款 Windows 长篇小说全流程创作软件。项目当前只保留桌面端，
使用 Tauri 2、React、Rust 与本地 SQLite，不依赖 Web 服务、浏览器数据库或云端部署。

## 已实现

- 新建长篇小说工程：题材、平台、目标字数、情绪与一句话创意。
- 故事圣经：读者契约、主角、世界规则、核心冲突与终局储备。
- 全书架构：四阶段规划及全部章节滚动细纲。
- 逐章流水线：上下文召回、正文生成、事实提取、质量审查与状态提交。
- 长篇记忆：角色、伏笔、时间线、世界规则和关系变化。
- 质量门禁：无细纲不写正文、逐章串行、审稿记录可追踪。
- 断点恢复：项目、章节、记忆和运行日志保存到本地 SQLite。
- 内置演示生成器：没有模型密钥时也可完整体验工作流。
- OpenAI-compatible 模型接口与 TXT 正文导出。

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

## 模型设置

在应用左下角打开“设置”，填写 OpenAI-compatible 接口地址、模型 ID、显示名称和 API Key。
未配置模型时，应用使用内置演示引擎。

接口需要兼容 `POST /chat/completions`。模型设置与小说数据只保存在当前 Windows 用户的
应用数据目录中，不经过任何 Web 后端。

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
- `src-tauri/`：Rust 应用、SQLite 数据层、模型调用、导出和安装包配置。
- `vite.desktop.config.ts`：桌面界面构建配置。

## 上游项目

本项目基于 `worldwonderer/oh-story-claudecode` 的写作流程思想开发。
许可证和归因见 `THIRD_PARTY_NOTICES.md`。
