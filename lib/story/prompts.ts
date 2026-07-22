import type { Chapter, MemoryItem, StoryArtifact, StoryProject } from "./types";

export const STORY_SYSTEM_PROMPT = `你是青龙小说助手的长篇网文创作引擎。
你的工作方式继承 oh-story-claudecode 的核心原则：先确定读者情绪，再设计故事；先大纲后正文；每章只加载写对本章必需的信息；主角必须拥有关键选择和收益结算权；终局底牌逐步释放。

所有输出必须遵守：
1. 不复刻具体作品、作者或角色，只学习抽象结构和节奏。
2. 保持人物动机、时间线、力量体系与已确认设定一致。
3. 场景必须推进冲突、关系、信息或人物选择，禁止无效注水。
4. 正文减少总结式句子、机械排比、滥用破折号和空泛心理描写。
5. 结构化任务只返回合法 JSON，不要 Markdown 代码围栏。`;

export function biblePrompt(project: StoryProject) {
  return `为以下长篇网络小说建立可持续写作的故事圣经。
书名：${project.title}
题材：${project.genre}
目标平台：${project.platform}
预计字数：${project.targetWords}
基调：${project.tone}
创意：${project.premise}

返回 JSON：{"title":"","logline":"","readerPromise":"","protagonist":"","world":"","coreConflict":"","endingReserve":"","markdown":""}。
markdown 中包含题材定位、读者契约、主角档案、世界规则、力量边界、主线冲突和终局储备。`;
}

export function outlinePrompt(project: StoryProject, bible: StoryArtifact | undefined) {
  return `根据小说信息与故事圣经，设计全书四阶段大纲，并给出前 12 章可执行细纲。
小说：${project.title} / ${project.genre} / ${project.platform}
总章节数：${project.totalChapters}
故事圣经：${bible?.content.slice(0, 7000) ?? "尚无"}

返回 JSON：{"markdown":"全书大纲","chapters":[{"chapterNo":1,"title":"","outline":"本章目标、关键选择、冲突升级、收益归属、章尾钩子"}]}。
不得提前耗尽终局秘密；每章必须有可见事件和章尾期待。`;
}

export function chapterPrompt(args: {
  project: StoryProject;
  chapter: Chapter;
  bible?: StoryArtifact;
  outline?: StoryArtifact;
  recent: Chapter[];
  memory: MemoryItem[];
}) {
  const recentText = args.recent
    .map((item) => `第${item.chapterNo}章《${item.title}》：${item.summary}`)
    .join("\n");
  const memoryText = args.memory
    .map((item) => `[${item.type}] ${item.title}：${item.content}（${item.state}）`)
    .join("\n");

  return `撰写第 ${args.chapter.chapterNo} 章正文。
书名：${args.project.title}
题材与基调：${args.project.genre} / ${args.project.tone}
本章细纲：${args.chapter.outline}
故事圣经：${args.bible?.content.slice(0, 4500) ?? "无"}
全书阶段：${args.outline?.content.slice(0, 2500) ?? "无"}
近期章节：${recentText || "第一章"}
相关记忆：${memoryText || "暂无"}

目标 1800-2600 个中文字符。先以具体动作和冲突开场，场景中制造选择与结果，结尾留下明确钩子。
返回 JSON：{"title":"章名","content":"正文","summary":"100字内摘要","facts":[{"type":"character|foreshadow|timeline|world|relationship","title":"","content":"","importance":80}],"review":{"score":90,"note":"审稿结论","category":"节奏|一致性|文风"}}。`;
}
