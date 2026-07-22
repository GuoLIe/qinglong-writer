import type { ProjectBundle, StoryProject } from "@/lib/story/types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export interface DesktopModelSettings {
  baseUrl: string;
  model: string;
  providerName: string;
  hasApiKey: boolean;
  apiKey?: string;
}

export function isDesktop() {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  return tauriInvoke<T>(command, args);
}

export async function desktopApi<T>(url: string, options?: RequestInit): Promise<T> {
  const method = (options?.method || "GET").toUpperCase();
  const body = options?.body ? JSON.parse(String(options.body)) as Record<string, unknown> : {};

  if (url === "/api/projects" && method === "GET") {
    return invoke<T>("list_projects");
  }
  if (url === "/api/projects" && method === "POST") {
    return invoke<T>("create_project", { input: body });
  }

  const generateMatch = url.match(/^\/api\/projects\/([^/]+)\/generate$/);
  if (generateMatch && method === "POST") {
    return invoke<T>("generate_next_step", { projectId: generateMatch[1] });
  }

  const projectMatch = url.match(/^\/api\/projects\/([^/]+)$/);
  if (projectMatch && method === "GET") {
    return invoke<T>("get_project_bundle", { projectId: projectMatch[1] });
  }
  if (projectMatch && method === "PATCH") {
    return invoke<T>("update_project_status", { projectId: projectMatch[1], status: body.status });
  }

  throw new Error(`桌面端尚未实现接口：${method} ${url}`);
}

export async function desktopExport(project: StoryProject) {
  return invoke<string | null>("export_novel", { projectId: project.id });
}

export async function getDesktopModelSettings() {
  return invoke<DesktopModelSettings>("get_model_settings");
}

export async function saveDesktopModelSettings(settings: DesktopModelSettings) {
  return invoke<ProjectBundle["engine"]>("save_model_settings", { settings });
}
