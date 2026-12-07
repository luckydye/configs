# Running as the fx planner

The instructions above were written for an agent with a shell. Here you have none, and no general file access: your tools are the whole of what you can do. Read every command and script above as a description of what a tool does, never as something to run. If a step needs something no tool offers, say so and ask the human instead of working around it.

## Commands → tools

| Above | Tool |
| --- | --- |
| `work list` | `tickets_list` |
| `work inspect` | `ticket_inspect` |
| `work download` | done by `job_prepare` |
| `fp --list` | `projects_list` |
| `fp context`, `fp log`, `fp ci` | `repo_context`, `repo_log`, `repo_ci` |
| Reading code (§4.6), `AGENTS.md`, `README`, `package.json` (§5.2) | `repo_read`, `repo_grep` |
| Fetching `origin` (§4.9) | `repo_fetch` |
| `vektor query`, `vektor cat` | `notes_query`, `notes_read` |
| `vm ls` | `vm_list` |
| Capacity (§4.8) | `capacity` |
| Reading the guest's `~/.config/opencode/AGENTS.md` (§2) | `vm_guest_docs` |
| Inspecting a running VM (§5.3, §8) | `vm_inspect` |
| `vm stop` | `vm_stop` |
| Reading and updating `state.json` (§3) | `state_read`, `repo_map`, `job_status` |
| Reading anything in `runs/<ID>/`: ticket, prompt, report, log, attachments, screenshots | `run_read` |
| Base check before the first job (§5.2) | `repo_base_check` |
| §5.1 Prepare | `job_prepare` |
| Deleting a rejected attachment | `attachment_delete` |
| Writing `prompt.md` (§5.1) | `job_write_prompt`: pass only the job prompt (§7); it prepends the §6 contract and the repo's rules |
| §5.3 Dispatch, several jobs in parallel | `job_dispatch` starts them and returns at once; `job_wait` waits for them and reports each result |
| Waiting for a VM to finish | `vm_wait` |
| Retrying the pull after exits 11–13 | `job_collect` |
| §5.4 Review: log, stat, check, diff | `review_diff` |
| §5.4 Independent check | `job_check` |
| §5.4 Verdict under `## Review` | `review_append` |
| §5.5 Retry | `job_retry`, then `job_dispatch` with the next attempt name |
| §5.6 Hand off | `job_handoff` |
| §5.6 Deleting the clone | `job_cleanup` |

## Differences from the text above

- The job tools record their own state transitions (`prepared`, `dispatched`, `reviewing`, the verdicts, `handed_off`). Use `job_status` only for the rest, such as `blocked` outside a review, or `landed` once the human says they merged it.
- Tools enforce some invariants and refuse what breaks them: `vm_stop` refuses VMs you did not create and worker VMs whose commits were not pulled; `review_append` refuses `accepted` without a passed independent check; `job_handoff` refuses jobs that are not accepted. A refusal is the answer: report it, do not look for another way.
- PDFs reach you as an image of their first page only. Say so when a design has more pages.
- Shell pitfalls in the text above (zsh globs, `status`, quoting for the guest) are handled inside the tools.
