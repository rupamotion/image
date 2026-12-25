import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

/**
 * The text of every page, one Markdown file per entry of `tools` in
 * `src/data/tools.ts`, named by its slug. FAQ answers are plain text, since
 * they also feed the page's JSON-LD.
 */
const tools = defineCollection({
  loader: glob({ pattern: "*.md", base: "./src/content/tools" }),
  schema: z.object({
    title: z.string().max(59),
    description: z.string().max(159),
    h1: z.string(),
    lead: z.string(),
    faq: z.array(z.object({ q: z.string(), a: z.string() })).min(3),
  }),
});

/** The documentation, one Markdown file per page; `index` is `/docs/`. */
const docs = defineCollection({
  loader: glob({ pattern: "*.md", base: "./src/content/docs" }),
  schema: z.object({
    /** Short name, for the page list. */
    name: z.string(),
    title: z.string().max(59),
    description: z.string().max(159),
    h1: z.string(),
    lead: z.string(),
    /** Place in the page list, from 1. */
    order: z.number().int(),
  }),
});

export const collections = { tools, docs };
