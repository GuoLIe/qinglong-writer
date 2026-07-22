import assert from "node:assert/strict";
import { access, readFile } from "node:fs/promises";
import test from "node:test";

const root = new URL("../", import.meta.url);

test("ships the Qinglong product shell and API workflow", async () => {
  const [page, studio, layout, engine, hosting] = await Promise.all([
    readFile(new URL("app/page.tsx", root), "utf8"),
    readFile(new URL("app/Studio.tsx", root), "utf8"),
    readFile(new URL("app/layout.tsx", root), "utf8"),
    readFile(new URL("lib/story/engine.ts", root), "utf8"),
    readFile(new URL(".openai/hosting.json", root), "utf8"),
  ]);

  assert.match(page, /<Studio \/>/);
  assert.match(layout, /青龙小说助手｜长篇小说全流程创作台/);
  assert.match(studio, /自动运行到完成/);
  assert.match(studio, /长篇记忆/);
  assert.match(engine, /executeNextStep/);
  assert.match(engine, /story_bible/);
  assert.match(engine, /master_outline/);
  const hostingConfig = JSON.parse(hosting);
  assert.equal(hostingConfig.d1, "DB");
  assert.equal(hostingConfig.r2, null);
  await access(new URL("dist/server/index.js", root));
});
