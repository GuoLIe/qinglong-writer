import { exportNovel, getProject } from "@/lib/story/repository";

export async function GET(_: Request, context: { params: Promise<{ id: string }> }) {
  try {
    const { id } = await context.params;
    const project = await getProject(id);
    if (!project) return Response.json({ error: "小说项目不存在" }, { status: 404 });
    const content = await exportNovel(id);
    const encoded = encodeURIComponent(`${project.title}.txt`);
    return new Response(content, {
      headers: {
        "content-type": "text/plain; charset=utf-8",
        "content-disposition": `attachment; filename="novel.txt"; filename*=UTF-8''${encoded}`,
      },
    });
  } catch (error) {
    return Response.json(
      { error: error instanceof Error ? error.message : "导出失败" },
      { status: 500 },
    );
  }
}
