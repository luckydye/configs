import { existsSync } from "node:fs";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { CLONES_DIR, RUNS_DIR, RUN_SCRIPTS_DIR, SESSIONS_DIR, STATE_FILE } from "./paths.ts";

export const JOB_STATUSES = [
  "prepared",
  "dispatched",
  "reviewing",
  "accepted",
  "changes_requested",
  "blocked",
  "handed_off",
  "landed",
  "abandoned",
] as const;

export type JobStatus = (typeof JOB_STATUSES)[number];

export interface RepoEntry {
  repo: string;
  base: string;
  check: string;
  rules: string;
}

export interface JobEntry {
  id: string;
  repo: string;
  base_commit: string;
  attempt: string;
  status: JobStatus;
  commits: string[];
  cost_usd: number;
}

export interface State {
  repos: Record<string, RepoEntry>;
  jobs: JobEntry[];
}

/** Creates the planner's directories and an empty state on first use. */
export async function initPlanner(): Promise<void> {
  await Promise.all([CLONES_DIR, RUNS_DIR, RUN_SCRIPTS_DIR, SESSIONS_DIR].map((dir) => mkdir(dir, { recursive: true })));
  if (!existsSync(STATE_FILE)) await writeFile(STATE_FILE, `${JSON.stringify({ repos: {}, jobs: [] }, null, 2)}\n`);
}

export async function readState(): Promise<State> {
  return JSON.parse(await readFile(STATE_FILE, "utf8")) as State;
}

let queue: Promise<unknown> = Promise.resolve();

/** Applies `change` to the state. Updates run one at a time, so parallel jobs never overwrite each other. */
export function updateState<T>(change: (state: State) => T): Promise<T> {
  const next = queue.then(async () => {
    const state = await readState();
    const result = change(state);
    await writeFile(`${STATE_FILE}.tmp`, `${JSON.stringify(state, null, 2)}\n`);
    await rename(`${STATE_FILE}.tmp`, STATE_FILE);
    return result;
  });
  queue = next.catch(() => undefined);
  return next;
}

export function findJob(state: State, id: string): JobEntry {
  const job = state.jobs.find((entry) => entry.id === id);
  if (!job) throw new Error(`No job ${id} in state.json`);
  return job;
}

export function findRepo(state: State, key: string): RepoEntry {
  const repo = state.repos[key];
  if (!repo) throw new Error(`No repo mapping ${key} in state.json`);
  return repo;
}

export async function setJob(id: string, change: Partial<Omit<JobEntry, "id">>): Promise<JobEntry> {
  return updateState((state) => Object.assign(findJob(state, id), change));
}
