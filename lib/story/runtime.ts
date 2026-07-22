import { env } from "cloudflare:workers";

type StoryBindings = {
  LLM_API_KEY?: string;
  LLM_BASE_URL?: string;
  LLM_MODEL?: string;
  LLM_PROVIDER_NAME?: string;
};

export function getStoryBindings(): StoryBindings {
  return env as unknown as StoryBindings;
}

export function getEngineInfo() {
  const bindings = getStoryBindings();
  const connected = Boolean(bindings.LLM_API_KEY && bindings.LLM_MODEL);
  return {
    mode: connected ? ("connected" as const) : ("demo" as const),
    provider: connected ? bindings.LLM_PROVIDER_NAME || bindings.LLM_MODEL || "模型服务" : "内置演示引擎",
  };
}
