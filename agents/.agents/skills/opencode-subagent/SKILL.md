---
name: opencode-subagent
description: >-
  Delegate coding, research, or parallel subtasks to opencode CLI subprocesses
  running DeepSeek 4.1 models. Use when the user asks to run subagents with
  opencode or DeepSeek 4.1.
---

# OpenCode Subagent (DeepSeek 4.1)

Delegate work to `opencode` CLI subprocesses using DeepSeek 4.1 models.

## Models

Always start with the free model (`opencode/deepseek-v4.1-flash-free`) and use it for as long as possible. Only switch to the paid models if the free model is rate-limited, out of quota, or unavailable (or if the user explicitly requests a paid variant):

1. **Free (default)**:
   - `opencode/deepseek-v4.1-flash-free`
2. **Paid (when free is exhausted/unavailable)**:
   - `opencode/deepseek-v4.1-flash-fast`
   - `opencode/deepseek-v4.1-flash`
   - `opencode/deepseek-v4.1-flash-ultra-fast`
   - `opencode-go/deepseek-v4.1-flash-fast`
   - `opencode-go/deepseek-v4.1-flash`

## Running a Subagent

Always run `opencode` with `BypassSandbox: true` (it needs network access and `~/.opencode`).

```sh
opencode run -m opencode/deepseek-v4.1-flash-free --auto --archived "Your clear, self-contained task prompt"
```

### Useful Flags

- `-m, --model <provider/model>`: Select the DeepSeek 4.1 variant.
- `--auto`: Auto-approve permissions not explicitly denied so the subprocess does not block on interactive prompts.
- `--archived`: Keep scripted subagent sessions out of the user's session list.
- `-w, --worktree [=name]`: Run in an isolated git worktree when spawning parallel subagents that edit files.
- `-f, --file <path>`: Attach specific files to the prompt.
- `--format json`: Emit structured JSON output when parsing results programmatically.
- `-s, --session <id>` / `-c, --continue`: Resume a previous subagent session if follow-up work is needed.

## Parallel Subagents

To fan out multiple independent tasks in parallel:

1. Launch each `opencode run ...` call with `WaitMsBeforeAsync: 500` so it runs as a background task.
2. If multiple subagents will edit files in the same repo, pass `--worktree` (e.g. `-w task-1`, `-w task-2`) so they don't collide, then review/merge their changes.
3. End your turn and wait for the background task completion notifications instead of polling.
