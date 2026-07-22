import { sql } from "drizzle-orm";
import { integer, sqliteTable, text } from "drizzle-orm/sqlite-core";

export const projects = sqliteTable("projects", {
  id: text("id").primaryKey(),
  title: text("title").notNull(),
  genre: text("genre").notNull(),
  platform: text("platform").notNull(),
  premise: text("premise").notNull(),
  tone: text("tone").notNull(),
  targetWords: integer("target_words").notNull(),
  totalChapters: integer("total_chapters").notNull(),
  currentChapter: integer("current_chapter").notNull().default(0),
  stage: text("stage").notNull().default("setup"),
  status: text("status").notNull().default("ready"),
  progress: integer("progress").notNull().default(4),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
  updatedAt: text("updated_at").notNull().default(sql`CURRENT_TIMESTAMP`),
});

export const artifacts = sqliteTable("artifacts", {
  id: text("id").primaryKey(),
  projectId: text("project_id").notNull(),
  kind: text("kind").notNull(),
  title: text("title").notNull(),
  content: text("content").notNull(),
  version: integer("version").notNull().default(1),
  locked: integer("locked", { mode: "boolean" }).notNull().default(false),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
  updatedAt: text("updated_at").notNull().default(sql`CURRENT_TIMESTAMP`),
});

export const chapters = sqliteTable("chapters", {
  id: text("id").primaryKey(),
  projectId: text("project_id").notNull(),
  chapterNo: integer("chapter_no").notNull(),
  title: text("title").notNull(),
  outline: text("outline").notNull(),
  content: text("content").notNull().default(""),
  summary: text("summary").notNull().default(""),
  status: text("status").notNull().default("planned"),
  wordCount: integer("word_count").notNull().default(0),
  reviewScore: integer("review_score").notNull().default(0),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
  updatedAt: text("updated_at").notNull().default(sql`CURRENT_TIMESTAMP`),
});

export const memoryItems = sqliteTable("memory_items", {
  id: text("id").primaryKey(),
  projectId: text("project_id").notNull(),
  chapterNo: integer("chapter_no").notNull().default(0),
  type: text("type").notNull(),
  title: text("title").notNull(),
  content: text("content").notNull(),
  state: text("state").notNull().default("active"),
  importance: integer("importance").notNull().default(50),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
});

export const generationRuns = sqliteTable("generation_runs", {
  id: text("id").primaryKey(),
  projectId: text("project_id").notNull(),
  stage: text("stage").notNull(),
  status: text("status").notNull(),
  provider: text("provider").notNull(),
  message: text("message").notNull(),
  tokens: integer("tokens").notNull().default(0),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
  finishedAt: text("finished_at"),
});

export const reviewIssues = sqliteTable("review_issues", {
  id: text("id").primaryKey(),
  projectId: text("project_id").notNull(),
  chapterNo: integer("chapter_no").notNull(),
  severity: text("severity").notNull(),
  category: text("category").notNull(),
  message: text("message").notNull(),
  status: text("status").notNull().default("resolved"),
  createdAt: text("created_at").notNull().default(sql`CURRENT_TIMESTAMP`),
});
