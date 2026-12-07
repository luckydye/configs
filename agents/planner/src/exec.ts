import { spawn } from "node:child_process";

export interface RunResult {
  code: number;
  stdout: string;
  stderr: string;
}

/** Runs a program without a shell and resolves with its exit code and output. */
export function run(cmd: string, args: readonly string[], options: { cwd?: string; signal?: AbortSignal } = {}): Promise<RunResult> {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { cwd: options.cwd, signal: options.signal, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8").on("data", (chunk: string) => (stdout += chunk));
    child.stderr.setEncoding("utf8").on("data", (chunk: string) => (stderr += chunk));
    child.on("error", reject);
    child.on("close", (code, signal) => {
      if (code === null) reject(new Error(`${cmd} was killed by ${signal}`));
      else resolve({ code, stdout, stderr });
    });
  });
}

/** Runs a program and returns its stdout, throwing on a nonzero exit. */
export async function runOk(cmd: string, args: readonly string[], options: { cwd?: string; signal?: AbortSignal } = {}): Promise<string> {
  const result = await run(cmd, args, options);
  if (result.code !== 0) {
    throw new Error(`${cmd} ${args.join(" ")} exited ${result.code}: ${(result.stderr || result.stdout).trim()}`);
  }
  return result.stdout;
}

/**
 * Starts a script in its own process group, so it outlives the planner, and writes its exit code to `exitFile`
 * when it ends. A dispatch that the planner quits mid-way still pulls the worker's commits and reports.
 */
export function spawnDetached(script: string, args: readonly string[], exitFile: string): void {
  const child = spawn(
    "sh",
    ["-c", 'cmd=$1; out=$2; shift 2; sh "$cmd" "$@"; echo $? > "$out"', "planner", script, exitFile, ...args],
    { detached: true, stdio: "ignore" },
  );
  child.unref();
}

const LIMIT = 60_000;

/** Caps text sent to the model, saying how much was cut. */
export function cap(text: string, limit = LIMIT): string {
  if (text.length <= limit) return text;
  return `${text.slice(0, limit)}\n… [truncated ${text.length - limit} of ${text.length} characters]`;
}
