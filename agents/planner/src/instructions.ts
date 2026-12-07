import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { PACKAGE_DIR, PLANNER_MD } from "./paths.ts";

async function plannerMd(): Promise<string> {
  return (await readFile(PLANNER_MD, "utf8")).replace(/^---\n[\s\S]*?\n---\n/, "");
}

/** planner.md without its frontmatter, followed by how its commands map to this agent's tools. */
export async function instructions(): Promise<string> {
  return `${await plannerMd()}\n\n${await readFile(join(PACKAGE_DIR, "tools.md"), "utf8")}`;
}

/** The worker contract: the text block of planner.md §6. */
export async function workerContract(): Promise<string> {
  const match = /^## 6\. Worker contract\n[\s\S]*?^```text\n([\s\S]*?)^```$/m.exec(await plannerMd());
  if (!match) throw new Error(`No worker contract block under "## 6. Worker contract" in ${PLANNER_MD}`);
  return match[1];
}
