import { executeNextStep } from "@/lib/story/engine";

export async function POST(_: Request, context: { params: Promise<{ id: string }> }) {
  try {
    const { id } = await context.params;
    return Response.json(await executeNextStep(id));
  } catch (error) {
    const message = error instanceof Error ? error.message : "生成失败";
    return Response.json(
      { error: message },
      { status: message.includes("正在运行") ? 409 : 500 },
    );
  }
}
