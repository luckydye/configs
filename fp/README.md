# fp

Project picker and change reviewer for `~/source`. Replaces the old fzf picker and most of the lazygit flow: pick a project, see what changed, review diffs, stage, commit, switch branches, stash, then hand the project to the session launcher.

Built with [OpenTUI](https://opentui.com) for Rust. The UI uses the terminal palette (ANSI colors and the default foreground/background), so it follows your terminal theme.

## Build

```sh
cfg build-fp
```

This downloads the pinned OpenTUI native archive into `~/.cache/fp` and builds `target/release/fp`. `bin/bin/fp` runs that binary and sets `FP_SESSION` to the sibling `bin/bin/fp-session` script.

## Layout

```
 fp  ● configs → main 2 changes                    <git status message>

 [1] Projects                      [2] Changes · configs
 / filter                          M modified   src/main.rs
                                   ? untracked  notes.txt
 configs       main   ↑1   ●3
 taskfiles     main                [3] Diff · src/main.rs
 ...                               ...
                                   [4] Commits
                                   a1b2c3d TH recent work
```

The filter is the single focus stop for the project list. It starts focused, typing filters, and ↑/↓ move the list without leaving it. The list itself never takes focus; `tab` goes straight to the changes panel.

Section labels turn blue when their panel has focus.

Projects are ordered by the newest commit on any local branch. A rule separates projects active in the last 14 days from older ones. `[4] Commits` shows the last twenty commits on the current branch: the hash is colored by the branch that contains the commit, followed by the author's initials and the subject.

Selection never blocks the UI: the list and files come from the cached snapshot immediately, then the project's status, commits, and the selected file's diff refresh in the background after a short debounce. A project left selected for two seconds gets a background `git fetch`; ahead/behind and the project list update when it finishes.

## Keys

With the filter focused (the starting state):

| Key | Action |
| --- | --- |
| type | filter the project list |
| `↑` / `↓`, `ctrl-p` / `ctrl-n` | move the project selection |
| `enter` | open the selected project's VM/Rex session |
| `esc` | clear the filter |
| `ctrl-k` | command palette for the current panel |
| `tab` | focus the changes panel |
| `ctrl-c` | quit |

With the changes or diff panel focused:

| Key | Action |
| --- | --- |
| `j` / `k` | move in the focused list |
| `space` | stage or unstage the selected file |
| `d` | discard the selected file (asks first) |
| `c` / `C` | commit / amend with a typed message |
| `b` | branch panel; enter checks out |
| `z` | stash panel; enter pops, `a` applies, `d` drops |
| `S` | stash everything, including untracked files |
| `f` / `p` / `P` | fetch / pull / push |
| `:` | command palette |
| `/` | focus the filter |
| `r` | rescan all projects |
| `q` | quit |

The palette lists only actions for the focused panel and the current selection, for example `stage notes.txt`, `checkout feature`, or `pop stash@{0}`. Type to filter it, ↑/↓ to move, enter to run, esc to close.

Git commands that may prompt (commit signing, hooks, credentials) release the terminal while they run and then redraw.

On a fresh VM, Rex.app's first SSH connection can take several seconds. `fp` does not block on it: the session is created, the terminal returns, and a small background helper focuses the session in Rex.app as soon as the host is connected.

## Startup cache

The project list and its statuses are cached in `~/.cache/fp`, so `fp` opens full and instantly, then refreshes in the background. Only a run with no cache shows `scanning…`.

## Configuration

- `FP_ROOT` — directory scanned for repositories (default `~/source`, depth 2).
- `FP_SESSION` — script invoked with the selected project path (set by `bin/bin/fp`).
