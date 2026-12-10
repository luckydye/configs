# fp

Project picker and change reviewer for `~/source`. Replaces the old fzf picker and most of the lazygit flow: pick a project, see what changed, review diffs, stage, commit, switch branches, stash, then hand the project to the session launcher.

Built with [OpenTUI](https://opentui.com) for Rust. The UI uses the terminal palette (ANSI colors and the default foreground/background), so it follows your terminal theme.

## Build

```sh
cfg build-fp
```

This downloads the pinned OpenTUI native archive into `~/.cache/fp` and builds `target/release/fp`. `bin/bin/fp` runs that binary and sets `FP_SESSION` to the sibling `bin/bin/fp-session` script, plus `FP_STOP_SESSION` to `bin/bin/fp-session-stop` when it exists.

The binary has an agent-friendly CLI. Commands that inspect a repository emit JSON; `--list` defaults to TSV and emits JSON with `--json`.

```sh
fp --help
fp --list [--json]
fp context [path]
fp review [path] [--base REF] [--head REF] [--file PATH] [--patch]
fp diff [path] [--staged] [--file PATH]
fp diff [path] --commit REV [--file PATH]
fp log [path] [-n COUNT] [--branch REF]
fp branches [path]
fp stashes [path]
fp ci [path] [--branch REF] [--pipeline ID]
fp ci jobs [path] [--branch REF] [--pipeline ID]
fp ci log [path] --job ID_OR_NAME [--follow]
```

`path` defaults to `.` and can point anywhere inside a repository. `fp context` combines the branch, upstream, ahead/behind, default review base, changed files, stashes, and recent commits in one call. `fp review` uses the same default-base resolution as the TUI.

## Layout

```
 fp  ● configs → main 2 changes                    <git status message>

 Projects                      Changes · configs
 / filter                          src/
 configs       main   ↑1   ●3    M    main.rs
 taskfiles     main               ?  notes.txt
 ...                               ...

                                   Diff · src/main.rs

                                   History
                                   ● Working tree
                                   a1b2c3d TH recent work
```

The filter is the single focus stop for the project list. It starts focused, typing filters, and ↑/↓ move the list without leaving it. The list itself never takes focus; `tab` goes to the branches panel, then the history list, then the changes panel. Clicking a project (or a review file) returns focus to the filter; clicking another panel focuses it.

The focused panel's section label turns blue, bold, and gets a `▌` marker.

Diffs show line numbers and `+`/`-` signs and are syntax-highlighted with tree-sitter. Rust, JavaScript/TypeScript, Markdown, and Zig grammars are bundled; PHP is registered through `tree-sitter-php`. Selecting a commit shows its message, author, relative date, file count, and line totals above the diff. Its changed files replace the working-tree list, so each file in a multi-file commit can be inspected individually instead of only seeing the first file. Commit details and per-file diffs load off the UI thread after a short debounce, so moving through History stays responsive. Commits, stashes, and pipeline states are cached in memory per project: revisiting a project shows them immediately while a refresh runs in the background.

Projects are ordered by the newest commit on any local branch. A rule separates projects active in the last 14 days from older ones. `History` starts with the working tree, then stashes, then commits on the current branch: the hash is colored by the branch that contains the commit, preferring the current branch, followed by the pipeline status or `↑` for commits not on any remote, the author's initials, and the subject. More commits load in batches as you scroll past the first sixty, in a scrolling window rather than a bounded list. Selecting a commit or stash previews its diff on the right; selecting `Working tree` shows the selected file's working diff again.

Changes are shown as a compacted path tree (`src/deep/inner` collapses into one row). Files stay in stable path order when staged or unstaged. There are no separate Staged and Unstaged sections: a filled dot before the status marks a staged file or directory. Directories can be staged or unstaged as a whole, and only the basename is shown under its directory.

Selection never blocks the UI: the list and files come from the cached snapshot immediately, then the project's status, commits, and the selected file's diff refresh in the background after a short debounce. While a project is selected, its status is re-read once a second, so commits, checkouts, and working-tree changes made in another terminal show up without switching focus. A project left selected for two seconds gets a background `git fetch`; ahead/behind and the project list update when it finishes.

## Keys

With the filter focused (the starting state):

| Key | Action |
| --- | --- |
| type | filter the project list |
| `↑` / `↓`, `ctrl-p` / `ctrl-n` | move the project selection |
| `enter` | open the selected project's VM/Rex session |
| `esc` | clear the filter |
| `ctrl-f` / `ctrl-p` | fetch / pull the selected project |
| `shift-p` | push the selected project |
| `ctrl-k` | command palette for the current panel |
| `tab` | focus the branches panel (again for history and changes) |
| `ctrl-c` | quit |

With the history list focused:

| Key | Action |
| --- | --- |
| `j` / `k`, `↑` / `↓` | move through the working tree, stashes, and commits |
| `ctrl-k` | actions for the selected stash (pop, apply, drop) |
| `esc` | back to the filter |
| `tab` | focus the changes panel |

Clicking a working tree, stash, or commit row also selects it and previews its diff.

Destructive actions ask in a centered prompt: `enter` confirms, `esc` cancels. There are no `y`/`n` confirmations.

`enter` opens the selected project from any panel in the project view. The session command (`FP_SESSION`) runs in the background while fp stays open; its progress and result appear in the header, and the UI remains usable while the VM/Rex session starts. The project actions (`ctrl-k`) also offer `stop session`, which runs `FP_STOP_SESSION` with the same path.

With the changes or diff panel focused:

| Key | Action |
| --- | --- |
| `j` / `k` | move in the focused list |
| `space` | stage or unstage the selected file, or the selected directory |
| `d` | discard the selected file (asks first) |
| `c` / `C` | commit / amend with a typed message |
| `S` | stash everything, including untracked files |
| `f` / `p` / `P` | fetch / pull / push |
| `!` | type a shell command to run in the selected project |
| `:` | command palette |
| `/` | focus the filter |
| `r` | rescan all projects |
| `q` | quit |

The working tree is the first entry in the History panel, followed by stashes and commits. Select an entry to preview its diff on the right, or go back to `Working tree` to see the selected file's diff. Commit and stash diffs show the file path first in the diff title, followed by the commit hash or stash reference. Stashes are selectable: focus the list with `tab`, move with `j`/`k`, and use `ctrl-k` for the selected stash's actions. The palette only shows stash actions for that selection, not every stash.

Branches sit in a panel directly above History with `Local` and `Remote` tabs (`[`/`]` or `←`/`→` switch while it is focused). It shows at most four rows and scrolls with `j`/`k`. The `Remote` tab lists every remote-tracking branch, newest first; checking one out creates a local tracking branch when needed. Focus it with `tab`. Selecting a branch shows its commits in History below; the checked-out branch also includes the working tree and stashes. Branch commit history loads in the background, so switching branches never blocks the UI. Press `v` from the branches panel or the filter to review the selected branch.

The palette lists only actions for the focused panel and the current selection, for example `stage notes.txt`, `stage src/`, `checkout feature`, or `pop stash@{0}`. Type to filter it, ↑/↓ to move, enter to run, esc to close.

## Reviewing a PR

Select a feature branch in the branches panel and press `ctrl-v` (from the panel or filter). fp compares it against the default branch (`origin/HEAD`, otherwise `main`, `develop`, or `master`) and switches to a read-only review view: changed files as a compacted tree on the left, the full diff on the right. Selecting a directory previews its first changed file.

Type to filter files, ↑/↓ to move, `tab` to focus the diff, and `esc` to go back to the branches panel. `ctrl-k` offers reload review and exit review.

Commits (signing, hooks) and a few other actions release the terminal while they run and then redraw. Fetch, pull, and push run in the background: the TUI stays on screen, shows the progress message, and updates the project when they finish.

On a fresh VM, Rex.app's first SSH connection can take several seconds. `fp` does not block on it: the session command runs in the background and the UI stays usable, while a small helper focuses the session in Rex.app as soon as the host is connected.

## Startup cache

The project list and its statuses are cached in `~/.cache/fp`, so `fp` opens full and instantly, then refreshes in the background. Only a run with no cache shows `scanning…`.

## Rex integration

`rex/.config/rex/fp.lua` adds custom actions to Rex's command palette:

- `fp: Open Picker` — opens the fp TUI in a new terminal window.
- `fp: Open Session…` — picks a project and starts its VM/Rex session.
- `fp: Open Terminal…` — picks a project and opens a local terminal there.
- `fp: Git Actions…` — picks a project, then fetch, pull, push, stage, unstage, commit, amend, stash, checkout a branch, open or stop a session, or open a terminal.

Run `rex config reload` after changing the Lua file. `fp --list` prints the project list as tab-separated rows (`path`, label, branch, changes, last commit), which the Rex actions use.

## GitLab CI

Set `GITLAB_TOKEN` to a personal or project access token with `read_api` scope. fp derives the GitLab host and project path from the repository's remote; `GITLAB_URL` overrides the web origin.

The History panel marks commits with their latest pipeline state:

- `✓` success
- `✕` failed
- `●` running
- `○` pending or created
- `–` canceled, skipped, or manual

Select a commit to see `CI #ID status` in the footer. If its pipeline failed, press `l` to load the failed job logs; when several jobs failed, a picker chooses between them. `esc` closes the log and returns to History. Pipeline states load in the background for the selected project, so they never block the UI, and cached states appear immediately when revisiting a project. If they cannot load, the footer shows the reason; the most common one is a missing `GITLAB_TOKEN`.

The CLI exposes the same data:

```sh
fp ci                      # latest pipeline and jobs for the current branch
fp ci jobs                 # jobs only
fp ci log --job rspec      # a job trace, by name or numeric ID
fp ci log --job 123 --follow
```

`fp ci` and `fp ci jobs` accept `--pipeline ID` or `--branch REF` when the latest pipeline is not the one you want.

## Configuration

- `FP_ROOT` — directory scanned for repositories (default `~/source`, depth 2).
- `FP_SESSION` — script invoked with the selected project path (set by `bin/bin/fp`).
- `FP_STOP_SESSION` — script invoked with the selected project path by the `stop session` project action.
