import { cp, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SCRIPTS_DIR } from "./paths.ts";

/** Runs `use` with a private copy of the scripts: `sh` reads a script lazily, so one edited mid-run fails partway. */
export async function withScripts<T>(use: (dir: string) => Promise<T>): Promise<T> {
  const dir = await mkdtemp(join(tmpdir(), "planner-scripts-"));
  try {
    await cp(SCRIPTS_DIR, dir, { recursive: true });
    return await use(dir);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}
