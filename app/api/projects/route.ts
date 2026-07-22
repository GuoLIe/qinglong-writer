import { createProject, listProjects } from "@/lib/story/repository";
import { getEngineInfo } from "@/lib/story/runtime";
import type { CreateProjectInput } from "@/lib/story/types";

export async function GET() {
  try {
    const projects = await listProjects();
    return Response.json({ projects, engine: getEngineInfo() });
  } catch (error) {
    return Response.json(
      { error: error instanceof Error ? error.message : "无法加载小说项目" },
      { status: 500 },
    );
  }
}

export async function POST(request: Request) {
  try {
    const payload = (await request.json()) as Partial<CreateProjectInput>;
    const title = payload.title?.trim() ?? "";
    const premise = payload.premise?.trim() ?? "";
    if (title.length < 2) {
      return Response.json({ error: "书名至少需要 2 个字" }, { status: 400 });
    }
    if (premise.length < 12) {
      return Response.json({ error: "请用至少 12 个字描述故事创意" }, { status: 400 });
    }
    const targetWords = Math.max(60_000, Math.min(2_000_000, Number(payload.targetWords || 300_000)));
    const bundle = await createProject({
      title,
      premise,
      genre: payload.genre?.trim() || "都市异能",
      platform: payload.platform?.trim() || "番茄小说",
      tone: payload.tone?.trim() || "强情节、快节奏",
      targetWords,
    });
    return Response.json(bundle, { status: 201 });
  } catch (error) {
    return Response.json(
      { error: error instanceof Error ? error.message : "创建小说项目失败" },
      { status: 500 },
    );
  }
}
