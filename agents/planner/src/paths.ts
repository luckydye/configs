import { homedir } from "node:os";
import { basename, isAbsolute, join, relative, resolve } from "node:path";

export const HOME = homedir();
export const SOURCE_DIR = join(HOME, "source");
export const PLANNER_DIR = join(HOME, ".agent/planner");
export const CLONES_DIR = join(PLANNER_DIR, "clones");
export const RUNS_DIR = join(PLANNER_DIR, "runs");
export const SESSIONS_DIR = join(PLANNER_DIR, "sessions");
export const STATE_FILE = join(PLANNER_DIR, "state.json");
/** A running dispatch's private copy of scripts/, so an edit to the package cannot break it mid-run. */
export const RUN_SCRIPTS_DIR = join(PLANNER_DIR, "scripts");

export const PACKAGE_DIR = resolve(import.meta.dirname, "..");
export const SCRIPTS_DIR = join(PACKAGE_DIR, "scripts");
/** The planner's instructions, shared with the shell-based planner. The single source of truth. */
export const PLANNER_MD = join(PACKAGE_DIR, "..", "planner.md");

export const PROBE_VM = "planner-probe";

export function expandHome(path: string): string {
  return path.startsWith("~/") ? join(HOME, path.slice(2)) : path;
}

/** Resolves `path` and asserts it lies strictly inside `root`. */
export function inside(root: string, path: string): string {
  const full = resolve(root, path);
  const rel = relative(root, full);
  if (rel === "" || rel.startsWith("..") || isAbsolute(rel)) throw new Error(`${path} is outside ${root}`);
  return full;
}

/** A repository the planner may read: under ~/source, or one of its own clones. */
export function readableRepo(path: string): string {
  const full = resolve(expandHome(path));
  const rel = [SOURCE_DIR, CLONES_DIR].map((root) => relative(root, full));
  if (!rel.some((r) => r !== "" && !r.startsWith("..") && !isAbsolute(r))) {
    throw new Error(`${path} is neither under ~/source nor a planner clone`);
  }
  return full;
}

export function assertTicketId(id: string): void {
  if (!/^[A-Z][A-Z0-9]*-\d+$/.test(id)) throw new Error(`Invalid ticket ID: ${id}`);
}

export function assertAttempt(attempt: string): void {
  if (!/^a\d+$/.test(attempt)) throw new Error(`Invalid attempt: ${attempt} (expected a1, a2, …)`);
}

export function workerVm(id: string, attempt: string): string {
  return `${id.toLowerCase()}-${attempt}`;
}

export function checkVm(id: string, attempt: string): string {
  return `${id.toLowerCase()}-check-${attempt}`;
}

export function baseCheckVm(project: string): string {
  return `${project}-base-check`;
}

export function projectOf(repoPath: string): string {
  return basename(expandHome(repoPath));
}

export interface JobPaths {
  repo: string;
  wt: string;
  run: string;
  job: string;
}

export function jobPaths(id: string, repoPath: string): JobPaths {
  assertTicketId(id);
  const run = join(RUNS_DIR, id);
  return {
    repo: expandHome(repoPath),
    wt: join(CLONES_DIR, projectOf(repoPath), id),
    run,
    job: join(run, "job"),
  };
}
