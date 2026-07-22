import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "青龙小说助手｜长篇小说全流程创作台",
  description: "从故事圣经、全书大纲到逐章写作、长篇记忆与自动审稿，一套可暂停、可恢复的长篇小说生成工作流。",
};

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="zh-CN">
      <body>{children}</body>
    </html>
  );
}
