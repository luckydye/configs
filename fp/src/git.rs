use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// One raw entry of `git status --porcelain=v2`.
#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub orig: Option<String>,
    pub index: char,
    pub worktree: char,
}

impl Change {
    pub fn untracked(&self) -> bool {
        self.index == '?'
    }
}

/// A file as shown in the changes panel: one line per side of a file that has
/// both staged and unstaged edits.
#[derive(Clone, Debug)]
pub struct FileRow {
    pub path: String,
    pub orig: Option<String>,
    pub status: char,
    pub staged: bool,
}

impl FileRow {
    pub fn untracked(&self) -> bool {
        self.status == '?'
    }

    pub fn display_path(&self) -> String {
        match &self.orig {
            Some(orig) => format!("{orig} → {}", self.path),
            None => self.path.clone(),
        }
    }

    pub fn badge(&self) -> String {
        if self.untracked() {
            "? untracked".to_string()
        } else if self.staged {
            format!("{} staged", self.status)
        } else {
            format!("{} modified", self.status)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Stash {
    pub reference: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct ReviewFile {
    pub path: String,
    pub status: char,
}

#[derive(Clone, Copy, Debug)]
pub struct ChangeStats {
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct FileChange {
    pub path: String,
    pub status: char,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct CommitDetails {
    pub hash: String,
    pub author: String,
    pub when: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub hash: String,
    pub sha: String,
    pub initials: String,
    pub author: String,
    pub subject: String,
    pub branch: Option<String>,
    pub unpushed: bool,
    pub time: i64,
}

fn git_command(repo: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(repo).env("GIT_TERMINAL_PROMPT", "0");
    let ssh = std::env::var("GIT_SSH_COMMAND")
        .map(|command| format!("{command} -o BatchMode=yes"))
        .unwrap_or_else(|_| "ssh -o BatchMode=yes".to_string());
    command.env("GIT_SSH_COMMAND", ssh);
    command
}

fn run(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(repo)
        .args(args)
        .output()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr.trim();
        if message.is_empty() {
            Err(format!("git {} failed", args.join(" ")))
        } else {
            Err(message.to_string())
        }
    }
}

/// Repositories under `root`, up to the same depth the old `find` used.
pub fn discover(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name() == ".git" {
                found.push(dir.to_path_buf());
                return;
            }
            if depth < 2 && entry.path().is_dir() {
                walk(&entry.path(), depth + 1, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, 0, &mut found);
    found.sort();
    found
}

pub fn status_raw(repo: &Path) -> Result<String, String> {
    run(
        repo,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ],
    )
}

pub fn snapshot(repo: &Path) -> Result<Snapshot, String> {
    parse_snapshot(&status_raw(repo)?)
}

/// Unix time of the newest commit on any local branch, or 0 for a repository without commits.
pub fn last_commit(repo: &Path) -> i64 {
    run(
        repo,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--count=1",
            "--format=%(committerdate:unix)",
            "refs/heads",
        ],
    )
    .ok()
    .and_then(|output| output.trim().parse().ok())
    .unwrap_or(0)
}

pub fn commits(repo: &Path) -> Result<Vec<Commit>, String> {
    commits_limit(repo, "HEAD", 20)
}

pub fn commits_for(repo: &Path, revision: &str) -> Result<Vec<Commit>, String> {
    commits_limit(repo, revision, 50)
}

pub fn commits_limit(repo: &Path, revision: &str, limit: usize) -> Result<Vec<Commit>, String> {
    let limit = limit.to_string();
    let output = run(
        repo,
        &[
            "--no-pager",
            "log",
            "-n",
            &limit,
            "--pretty=format:%H%x09%an%x09%at%x09%s",
            revision,
        ],
    )?;
    let entries: Vec<(String, String, i64, String)> = output
        .lines()
        .map(|line| {
            let mut fields = line.splitn(4, '\t');
            (
                fields.next().unwrap_or("").to_string(),
                fields.next().unwrap_or("").to_string(),
                fields
                    .next()
                    .and_then(|time| time.parse().ok())
                    .unwrap_or(0),
                fields.next().unwrap_or("").to_string(),
            )
        })
        .collect();
    let off_head = rev_list(repo, &["-n", &limit, revision, "--not", "HEAD"])?;
    let hashes: Vec<&str> = entries
        .iter()
        .map(|(hash, ..)| hash.as_str())
        .filter(|hash| off_head.contains(*hash))
        .collect();
    let branches = branch_names(repo, &hashes);
    let current = current_branch(repo);
    let unpushed = rev_list(repo, &["-n", &limit, revision, "--not", "--remotes"])?;
    Ok(entries
        .into_iter()
        .map(|(hash, author, time, subject)| Commit {
            sha: hash.clone(),
            hash: hash.chars().take(8).collect(),
            initials: initials(&author),
            author,
            subject,
            branch: branches.get(&hash).cloned().or_else(|| current.clone()),
            unpushed: unpushed.contains(&hash),
            time,
        })
        .collect())
}

fn rev_list(repo: &Path, args: &[&str]) -> Result<HashSet<String>, String> {
    let output = run(repo, &[&["rev-list"], args].concat())?;
    Ok(output.lines().map(str::to_string).collect())
}

fn current_branch(repo: &Path) -> Option<String> {
    run(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .map(|output| output.trim().to_string())
        .filter(|branch| !branch.is_empty() && branch != "HEAD")
}

fn branch_names(repo: &Path, hashes: &[&str]) -> HashMap<String, String> {
    if hashes.is_empty() {
        return HashMap::new();
    }
    let input = format!("{}\n", hashes.join("\n"));
    let Ok(output) = run_input(
        repo,
        &["name-rev", "--refs=refs/heads/*", "--annotate-stdin"],
        &input,
    ) else {
        return HashMap::new();
    };
    let mut names = HashMap::new();
    for line in output.lines() {
        let Some((hash, name)) = line.split_once(" (") else {
            continue;
        };
        let name = name.trim_end_matches(')');
        let branch = name.split(['~', '^']).next().unwrap_or(name);
        let branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        if branch != "undefined" {
            names.insert(hash.to_string(), branch.to_string());
        }
    }
    names
}

fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    match words.as_slice() {
        [] => String::new(),
        // One word: use its first two letters so the column still has two.
        [word] => word.chars().take(2).flat_map(char::to_uppercase).collect(),
        // Several words: the first letter of the first and of the last.
        [first, .., last] => {
            let mut initials = String::new();
            if let Some(character) = first.chars().next() {
                initials.extend(character.to_uppercase());
            }
            if let Some(character) = last.chars().next() {
                initials.extend(character.to_uppercase());
            }
            initials
        }
    }
}

fn run_input(repo: &Path, args: &[&str], input: &str) -> Result<String, String> {
    let mut child = git_command(repo)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    child
        .stdin
        .take()
        .expect("git stdin")
        .write_all(input.as_bytes())
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr.trim();
        if message.is_empty() {
            Err(format!("git {} failed", args.join(" ")))
        } else {
            Err(message.to_string())
        }
    }
}

pub fn parse_snapshot(output: &str) -> Result<Snapshot, String> {
    let mut snapshot = Snapshot {
        branch: "(detached)".to_string(),
        ..Snapshot::default()
    };
    let records: Vec<&str> = output.split('\0').collect();
    let mut index = 0;
    while index < records.len() {
        let record = records[index];
        index += 1;
        if record.is_empty() {
            continue;
        }
        if let Some(head) = record.strip_prefix("# branch.head ") {
            snapshot.branch = head.to_string();
        } else if let Some(upstream) = record.strip_prefix("# branch.upstream ") {
            snapshot.upstream = Some(upstream.to_string());
        } else if let Some(counts) = record.strip_prefix("# branch.ab ") {
            let mut parts = counts.split_whitespace();
            snapshot.ahead = parse_count(parts.next(), '+');
            snapshot.behind = parse_count(parts.next(), '-');
        } else if record.starts_with("1 ") {
            let fields: Vec<&str> = record.splitn(9, ' ').collect();
            snapshot.changes.push(change(&fields, 8, None)?);
        } else if record.starts_with("2 ") {
            let fields: Vec<&str> = record.splitn(10, ' ').collect();
            let orig = records.get(index).map(|path| path.to_string());
            index += 1;
            snapshot.changes.push(change(&fields, 9, orig)?);
        } else if record.starts_with("u ") {
            let fields: Vec<&str> = record.splitn(11, ' ').collect();
            snapshot.changes.push(change(&fields, 10, None)?);
        } else if let Some(path) = record.strip_prefix("? ") {
            snapshot.changes.push(Change {
                path: path.to_string(),
                orig: None,
                index: '?',
                worktree: '?',
            });
        }
    }
    Ok(snapshot)
}

fn parse_count(field: Option<&str>, sign: char) -> u32 {
    field
        .and_then(|field| field.strip_prefix(sign))
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

fn change(fields: &[&str], path_index: usize, orig: Option<String>) -> Result<Change, String> {
    let xy = fields.get(1).ok_or("malformed git status entry")?;
    let bytes = xy.as_bytes();
    if bytes.len() != 2 {
        return Err(format!("malformed git status flags: {xy}"));
    }
    let path = fields.get(path_index).ok_or("malformed git status path")?;
    Ok(Change {
        path: path.to_string(),
        orig,
        index: bytes[0] as char,
        worktree: bytes[1] as char,
    })
}

pub fn file_rows(snapshot: &Snapshot) -> Vec<FileRow> {
    let mut rows = Vec::new();
    for change in &snapshot.changes {
        if change.untracked() {
            rows.push(FileRow {
                path: change.path.clone(),
                orig: change.orig.clone(),
                status: '?',
                staged: false,
            });
            continue;
        }
        if change.index != '.' {
            rows.push(FileRow {
                path: change.path.clone(),
                orig: change.orig.clone(),
                status: change.index,
                staged: true,
            });
        }
        if change.worktree != '.' {
            rows.push(FileRow {
                path: change.path.clone(),
                orig: change.orig.clone(),
                status: change.worktree,
                staged: false,
            });
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));
    rows
}

pub fn diff(repo: &Path, file: &FileRow) -> Result<String, String> {
    if file.untracked() {
        return untracked_diff(repo, &file.path);
    }
    let mut args = vec!["--no-pager", "diff", "--no-color"];
    if file.staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(&file.path);
    let output = run(repo, &args)?;
    if output.trim().is_empty() {
        Ok(format!(
            "No {} diff for {}",
            if file.staged { "staged" } else { "worktree" },
            file.path
        ))
    } else {
        Ok(output)
    }
}

pub fn commit_diff_path(repo: &Path, hash: &str, path: Option<&str>) -> Result<String, String> {
    let mut args = vec![
        "--no-pager",
        "show",
        "--no-color",
        "--format=",
        "--patch",
        hash,
    ];
    if let Some(path) = path {
        args.push("--");
        args.push(path);
    }
    let output = run(repo, &args)?;
    if output.trim().is_empty() {
        Ok(format!("No changes in {hash}"))
    } else {
        Ok(output)
    }
}

pub fn commit_details(repo: &Path, revision: &str) -> Result<CommitDetails, String> {
    let output = run(
        repo,
        &[
            "--no-pager",
            "show",
            "-s",
            "--format=%H%x09%an%x09%ar%x09%B",
            revision,
        ],
    )?;
    let mut fields = output.splitn(4, '\t');
    let hash = fields.next().unwrap_or("").trim().to_string();
    let author = fields.next().unwrap_or("").trim().to_string();
    let when = fields.next().unwrap_or("").trim().to_string();
    let message = fields.next().unwrap_or("").trim().to_string();
    Ok(CommitDetails {
        hash,
        author,
        when,
        message,
    })
}

pub fn commit_file_changes(repo: &Path, revision: &str) -> Result<Vec<FileChange>, String> {
    let statuses = run(
        repo,
        &[
            "show",
            "--name-status",
            "-z",
            "--format=",
            "--no-renames",
            revision,
        ],
    )?;
    let stats = run(
        repo,
        &["show", "--numstat", "--format=", "--no-renames", revision],
    )?;
    Ok(file_changes(&statuses, &stats))
}

pub fn stash_file_changes(repo: &Path, reference: &str) -> Result<Vec<FileChange>, String> {
    let statuses = run(
        repo,
        &[
            "stash",
            "show",
            "--name-status",
            "-z",
            "--no-renames",
            reference,
        ],
    )?;
    let stats = run(
        repo,
        &["stash", "show", "--numstat", "--no-renames", reference],
    )?;
    Ok(file_changes(&statuses, &stats))
}

fn file_changes(statuses: &str, stats: &str) -> Vec<FileChange> {
    let mut counts: HashMap<String, (Option<u64>, Option<u64>)> = HashMap::new();
    for line in stats.lines() {
        let mut fields = line.splitn(3, '\t');
        let Some(added) = fields.next() else { continue };
        let Some(removed) = fields.next() else {
            continue;
        };
        let Some(path) = fields.next() else { continue };
        counts.insert(path.to_string(), (added.parse().ok(), removed.parse().ok()));
    }
    let mut files = Vec::new();
    let mut fields = statuses.split('\0');
    while let Some(status) = fields.next() {
        if status.is_empty() {
            continue;
        }
        let Some(path) = fields.next() else { break };
        let (additions, deletions) = counts.get(path).copied().unwrap_or((None, None));
        files.push(FileChange {
            path: path.to_string(),
            status: status.chars().next().unwrap_or('?'),
            additions,
            deletions,
        });
    }
    files
}

pub fn stash_diff_path(repo: &Path, reference: &str, path: &str) -> Result<String, String> {
    let base = format!("{reference}^");
    let output = run(
        repo,
        &[
            "--no-pager",
            "diff",
            "--no-color",
            &base,
            reference,
            "--",
            path,
        ],
    )?;
    if output.trim().is_empty() {
        Ok(format!("No changes for {path}"))
    } else {
        Ok(output)
    }
}

fn untracked_diff(repo: &Path, path: &str) -> Result<String, String> {
    let bytes = fs::read(repo.join(path)).map_err(|error| format!("read {path}: {error}"))?;
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        return Ok(format!("Binary file {path}"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().take(4000).collect();
    let mut diff = format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for line in lines {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    Ok(diff)
}

/// Toggles the given side of a file between staged and unstaged.
pub fn stage_paths(repo: &Path, paths: &[String], stage: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args: Vec<&str> = if stage {
        vec!["add", "--"]
    } else {
        vec!["restore", "--staged", "--"]
    };
    args.extend(paths.iter().map(String::as_str));
    run(repo, &args).map(|_| ())
}

pub fn toggle_stage(repo: &Path, file: &FileRow) -> Result<(), String> {
    if file.staged {
        run(repo, &["restore", "--staged", "--", &file.path]).map(|_| ())
    } else {
        run(repo, &["add", "--", &file.path]).map(|_| ())
    }
}

pub fn discard(repo: &Path, file: &FileRow) -> Result<(), String> {
    if file.untracked() {
        let full = repo.join(&file.path);
        if full.is_dir() {
            fs::remove_dir_all(&full).map_err(|error| format!("remove {}: {error}", file.path))
        } else {
            fs::remove_file(&full).map_err(|error| format!("remove {}: {error}", file.path))
        }
    } else if file.staged {
        let tracked = run(repo, &["cat-file", "-e", &format!("HEAD:{}", file.path)]).is_ok();
        if tracked {
            run(
                repo,
                &[
                    "restore",
                    "--source=HEAD",
                    "--staged",
                    "--worktree",
                    "--",
                    &file.path,
                ],
            )
            .map(|_| ())
        } else {
            run(repo, &["rm", "--cached", "--force", "--", &file.path])?;
            fs::remove_file(repo.join(&file.path))
                .map_err(|error| format!("remove {}: {error}", file.path))
        }
    } else {
        run(repo, &["restore", "--worktree", "--", &file.path]).map(|_| ())
    }
}

pub fn commit(repo: &Path, message: &str, amend: bool) -> Result<String, String> {
    let output = if amend {
        if message.is_empty() {
            run(repo, &["commit", "--amend", "--no-edit"])?
        } else {
            run(repo, &["commit", "--amend", "-m", message])?
        }
    } else {
        run(repo, &["commit", "-m", message])?
    };
    Ok(first_line(&output))
}

fn first_line(output: &str) -> String {
    output
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn fetch(repo: &Path) -> Result<String, String> {
    run(repo, &["fetch", "--all", "--prune"])?;
    Ok("fetched".to_string())
}

pub fn pull(repo: &Path) -> Result<String, String> {
    let output = run(repo, &["pull"])?;
    Ok(if output.trim().is_empty() {
        "up to date".to_string()
    } else {
        first_line(&output)
    })
}

pub fn push(repo: &Path, branch: Option<&str>) -> Result<String, String> {
    let output = match branch {
        Some(branch) => {
            let remote = run(repo, &["config", "--get", &format!("branch.{branch}.remote")])
                .ok()
                .map(|remote| remote.trim().to_string())
                .filter(|remote| !remote.is_empty())
                .unwrap_or_else(|| "origin".to_string());
            run(repo, &["push", &remote, branch])?
        }
        None => run(repo, &["push"])?,
    };
    Ok(if output.trim().is_empty() {
        "pushed".to_string()
    } else {
        first_line(&output)
    })
}

/// The branch a pull request would target: origin/HEAD, then main, develop, master.
pub fn default_branch(repo: &Path) -> Option<String> {
    if let Ok(output) = run(
        repo,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    ) {
        let branch = output.trim();
        if !branch.is_empty() {
            return Some(branch.to_string());
        }
    }
    ["main", "develop", "master"]
        .into_iter()
        .find(|name| run(repo, &["rev-parse", "--verify", "--quiet", name]).is_ok())
        .map(str::to_string)
}

pub fn review_files(repo: &Path, base: &str, head: &str) -> Result<Vec<ReviewFile>, String> {
    let range = format!("{base}...{head}");
    let output = run(
        repo,
        &["diff", "--name-status", "-z", "--no-renames", &range],
    )?;
    let mut fields = output.split('\0');
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        if status.is_empty() {
            continue;
        }
        let Some(path) = fields.next() else {
            break;
        };
        files.push(ReviewFile {
            path: path.to_string(),
            status: status.chars().next().unwrap_or('?'),
        });
    }
    Ok(files)
}

pub fn review_diff(repo: &Path, base: &str, head: &str, path: &str) -> Result<String, String> {
    let range = format!("{base}...{head}");
    let output = run(
        repo,
        &["--no-pager", "diff", "--no-color", &range, "--", path],
    )?;
    if output.trim().is_empty() {
        Ok(format!("No changes for {path}"))
    } else {
        Ok(output)
    }
}

pub fn review_patch(repo: &Path, base: &str, head: &str) -> Result<String, String> {
    let range = format!("{base}...{head}");
    run(repo, &["--no-pager", "diff", "--no-color", &range])
}

#[derive(Clone, Debug)]
pub struct ReviewSummary {
    pub authors: Vec<String>,
    pub additions: u64,
    pub deletions: u64,
}

/// Authors of the commits under review and the total changed lines.
pub fn review_summary(repo: &Path, base: &str, head: &str) -> Result<ReviewSummary, String> {
    let range = format!("{base}..{head}");
    let output = run(repo, &["log", "--no-merges", "--format=%aN", &range])?;
    let mut authors: Vec<String> = Vec::new();
    for author in output.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if !authors.iter().any(|known| known == author) {
            authors.push(author.to_string());
        }
    }
    let stats = review_stats(repo, base, head)?;
    Ok(ReviewSummary {
        authors,
        additions: stats.values().filter_map(|stat| stat.additions).sum(),
        deletions: stats.values().filter_map(|stat| stat.deletions).sum(),
    })
}

/// Additions and deletions per file. Binary files have no counts.
pub fn review_stats(
    repo: &Path,
    base: &str,
    head: &str,
) -> Result<HashMap<String, ChangeStats>, String> {
    let range = format!("{base}...{head}");
    let output = run(repo, &["diff", "--numstat", "--no-renames", &range])?;
    let mut stats = HashMap::new();
    for line in output.lines() {
        let mut fields = line.splitn(3, '\t');
        let Some(added) = fields.next() else { continue };
        let Some(removed) = fields.next() else {
            continue;
        };
        let Some(path) = fields.next() else { continue };
        stats.insert(
            path.to_string(),
            ChangeStats {
                additions: added.parse().ok(),
                deletions: removed.parse().ok(),
            },
        );
    }
    Ok(stats)
}

pub fn branches(repo: &Path) -> Result<Vec<Branch>, String> {
    let output = run(
        repo,
        &[
            "branch",
            "--format=%(refname:short)%09%(HEAD)%09%(upstream:short)",
        ],
    )?;
    Ok(output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next().unwrap_or("").to_string();
            let current = fields.next().unwrap_or("") == "*";
            let upstream = fields
                .next()
                .filter(|upstream| !upstream.is_empty())
                .map(str::to_string);
            Branch {
                name,
                current,
                upstream,
            }
        })
        .collect())
}

/// Remote-tracking branches, newest first. Symbolic refs such as `origin/HEAD` are skipped.
pub fn remote_branches(repo: &Path) -> Result<Vec<Branch>, String> {
    let output = run(
        repo,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)%09%(symref)",
            "refs/remotes",
        ],
    )?;
    Ok(output
        .lines()
        .filter_map(|line| {
            let (name, symref) = line.split_once('\t').unwrap_or((line, ""));
            if name.trim().is_empty() || !symref.trim().is_empty() {
                return None;
            }
            Some(Branch {
                name: name.to_string(),
                current: false,
                upstream: None,
            })
        })
        .collect())
}

pub fn base_branch(repo: &Path) -> Option<String> {
    run(repo, &["config", "--get", "fp.baseBranch"])
        .ok()
        .map(|branch| branch.trim().to_string())
        .filter(|branch| !branch.is_empty())
}

pub fn set_base_branch(repo: &Path, branch: &str) -> Result<(), String> {
    run(repo, &["config", "fp.baseBranch", branch]).map(|_| ())
}

pub fn clear_base_branch(repo: &Path) -> Result<(), String> {
    let _ = run(repo, &["config", "--unset", "fp.baseBranch"]);
    Ok(())
}

pub fn merge_squash(repo: &Path, branch: &str) -> Result<String, String> {
    run(repo, &["merge", "--squash", branch])?;
    Ok(format!("squashed {branch}"))
}

pub fn delete_branch(repo: &Path, branch: &str) -> Result<String, String> {
    let output = run(repo, &["branch", "-d", "--", branch])?;
    Ok(if output.trim().is_empty() {
        format!("deleted {branch}")
    } else {
        first_line(&output)
    })
}

pub fn create_branch(repo: &Path, branch: &str) -> Result<String, String> {
    run(repo, &["switch", "-c", branch])?;
    Ok(format!("switched to new branch {branch}"))
}

pub fn staged_stat(repo: &Path) -> Result<String, String> {
    run(repo, &["--no-pager", "diff", "--cached", "--stat"])
}

pub fn staged_patch(repo: &Path) -> Result<String, String> {
    run(repo, &["--no-pager", "diff", "--cached", "--no-color"])
}

pub fn checkout(repo: &Path, branch: &str) -> Result<String, String> {
    run(repo, &["switch", "--", branch])?;
    Ok(format!("switched to {branch}"))
}

/// Checks out a remote-tracking branch, creating a local branch that tracks it when there is no local one yet.
pub fn checkout_remote(repo: &Path, remote: &str) -> Result<String, String> {
    let branch = remote
        .split_once('/')
        .map(|(_, branch)| branch)
        .filter(|branch| !branch.is_empty())
        .ok_or_else(|| format!("invalid remote branch {remote}"))?;
    if branches(repo)?.iter().any(|local| local.name == branch) {
        return checkout(repo, branch);
    }
    run(repo, &["switch", "--track", remote])?;
    Ok(format!("switched to new branch {branch} tracking {remote}"))
}

pub fn stashes(repo: &Path) -> Result<Vec<Stash>, String> {
    let output = run(repo, &["stash", "list", "--format=%gd%x09%gs"])?;
    Ok(output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (reference, message) = line.split_once('\t').unwrap_or((line, ""));
            Stash {
                reference: reference.to_string(),
                message: message.to_string(),
            }
        })
        .collect())
}

pub fn stash_push(repo: &Path) -> Result<String, String> {
    run(repo, &["stash", "push", "--include-untracked"])?;
    Ok("stashed all changes".to_string())
}

pub fn stash_pop(repo: &Path, reference: &str) -> Result<String, String> {
    run(repo, &["stash", "pop", reference])?;
    Ok(format!("popped {reference}"))
}

pub fn stash_apply(repo: &Path, reference: &str) -> Result<String, String> {
    run(repo, &["stash", "apply", reference])?;
    Ok(format!("applied {reference}"))
}

pub fn stash_drop(repo: &Path, reference: &str) -> Result<String, String> {
    run(repo, &["stash", "drop", reference])?;
    Ok(format!("dropped {reference}"))
}
