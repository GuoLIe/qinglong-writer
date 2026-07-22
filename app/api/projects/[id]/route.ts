import { getProjectBundle, updateProject } from "@/lib/story/repository";

export async function GET(_: Request, context: { params: Promise<{ id: string }> }) {
  try {
    const { id } = await context.params;
    return Response.json(await getProjectBundle(id));
  } catch (error) {
    return Response.json(
      { error: error instanceof Error ? error.message : "无法加载项目" },
      { status: 404 },
    );
  }
}

export async function PATCH(request: Request, context: { params: Promise<{ id: string }> }) {
  try {
    const { id } = await context.params;
    const payload = (await request.json()) as { status?: "ready" | "paused" };
    if (!payload.status || !["ready", "paused"].includes(payload.status)) {
      return Response.json({ error: "不支持的项目状态" }, { status: 400 });
    }
    await updateProject(id, { status: payload.status });
    return Response.json(await getProjectBundle(id));
  } catch (error) {
    return Response.json(
      { error: error instanceof Error ? error.message : "无法更新项目" },
      { status: 500 },
    );
  }
}
