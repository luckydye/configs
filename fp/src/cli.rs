use fp::ci;
use fp::git::{self, Commit, FileRow};
use fp::state;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub enum CliError {
    Usage(String),
    Failure(String),
}

impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self::Failure(message)
    }
}

#[derive(Default)]
struct Options {
    path: Option<String>,
    base: Option<String>,
    head: Option<String>,
    file: Option<String>,
    commit: Option<String>,
    branch: Option<String>,
    pipeline: Option<String>,
    job: Option<String>,
    limit: Option<usize>,
    staged: bool,
    patch: bool,
    follow: bool,
    json: bool,
}

pub fn run(args: &[String]) -> Result<(), CliError> {
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("--list") => list(&args[1..]),
        Some("context") => context(&args[1..]),
        Some("review") => review(&args[1..]),
        Some("diff") => diff(&args[1..]),
        Some("log") => log(&args[1..]),
        Some("branches") => branches(&args[1..]),
        Some("stashes") => stashes(&args[1..]),
        Some("ci") => ci(&args[1..]),
        Some(command) if command.starts_with('-') => {
            Err(CliError::Usage(format!("unknown argument: {command}")))
        }
        Some(command) => Err(CliError::Usage(format!("unknown command: {command}"))),
        None => Err(CliError::Usage("missing command".to_string())),
    }
}

const HELP: &str = "\
fp — project picker and git change reviewer

USAGE
  fp                          Open the interactive TUI.
  fp --list [--json]          Print discovered projects and exit.
  fp context [path] [--json]  Print project, changes, stashes, and commits.
  fp review [path] [options]  Review a branch against its default base.
  fp diff [path] [options]    Print working-tree, staged, or commit diffs.
  fp log [path] [options]     Print commit history.
  fp branches [path]          Print local branches.
  fp stashes [path]           Print stashes.
  fp ci [path] [options]      Print the latest GitLab pipeline and jobs.
  fp ci jobs [path] [options] Print only pipeline jobs.
  fp ci log [path] --job JOB  Print a job trace.
  fp --help                   Print this help and exit.

COMMON OPTIONS
  --json          Accepted by every command. New commands always emit JSON.
  path            Repository path or any directory inside one. Defaults to `.`.

CONTEXT
  fp context [path]

REVIEW
  fp review [path] [--base REF] [--head REF] [--file PATH] [--patch]

  The base defaults to origin/HEAD, then main, develop, or master. The head
  defaults to the current branch.

DIFF
  fp diff [path] [--staged] [--file PATH]
  fp diff [path] --commit REV [--file PATH]

  Without --commit, includes staged and unstaged changes. With --staged,
  only the index side. Each file carries its own patch.

LOG
  fp log [path] [-n COUNT] [--branch REF]

  COUNT defaults to 20. REF defaults to HEAD.

GITLAB CI
  fp ci [path] [--branch REF] [--pipeline ID]
  fp ci jobs [path] [--branch REF] [--pipeline ID]
  fp ci log [path] --job ID_OR_NAME [--branch REF] [--pipeline ID] [--follow]

  Requires GITLAB_TOKEN with read_api access. The GitLab host and project path
  come from the repository's origin remote. --pipeline selects a pipeline;
  otherwise the latest pipeline for the branch is used. A job may be named by
  numeric ID or by its name in that pipeline. --follow streams a running trace.

--list OUTPUT
  Without --json, one project per line, newest commit first, no header,
  tab-separated: path, label, branch, changes, last_commit. With --json, an
  array of objects with the same fields. Tabs and newlines in values become
  spaces.

ENVIRONMENT
  FP_ROOT       Directory scanned for repositories (default: ~/source, depth 2).
  FP_SESSION    Session command run by the TUI's Enter action.
  FP_STOP_SESSION
                Session stop command offered in the project actions.
  GITLAB_TOKEN  Personal or project access token with read_api scope.
  GITLAB_URL    Override the GitLab web origin derived from the remote.

EXAMPLES
  fp
  fp --list --json
  fp context .
  fp review --base origin/develop --patch
  fp diff --staged --file src/main.rs
  fp log -n 5 --branch feature
  fp ci
  fp ci log --job rspec --follow

Exit status is 0 on success, 1 on a runtime error, and 2 for invalid usage.
";

fn parse(args: &[String]) -> Result<Options, CliError> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        let argument = args[index].as_str();
        index += 1;
        match argument {
            "--json" => options.json = true,
            "--staged" => options.staged = true,
            "--patch" => options.patch = true,
            "--follow" => options.follow = true,
            "--base" | "--head" | "--file" | "--commit" | "--branch" | "--pipeline" | "--job"
            | "-n" => {
                let Some(value) = args.get(index) else {
                    return Err(CliError::Usage(format!("{argument} needs a value")));
                };
                index += 1;
                match argument {
                    "--base" => options.base = Some(value.clone()),
                    "--head" => options.head = Some(value.clone()),
                    "--file" => options.file = Some(value.clone()),
                    "--commit" => options.commit = Some(value.clone()),
                    "--branch" => options.branch = Some(value.clone()),
                    "--pipeline" => options.pipeline = Some(value.clone()),
                    "--job" => options.job = Some(value.clone()),
                    "-n" => {
                        options.limit = Some(value.parse().map_err(|_| {
                            CliError::Usage(format!("invalid count for -n: {value}"))
                        })?)
                    }
                    _ => unreachable!(),
                }
            }
            value if value.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown option: {value}")));
            }
            value => {
                if options.path.is_some() {
                    return Err(CliError::Usage(format!("unexpected argument: {value}")));
                }
                options.path = Some(value.to_string());
            }
        }
    }
    Ok(options)
}

fn list(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    if options.path.is_some() {
        return Err(CliError::Usage("--list takes no path".to_string()));
    }
    let mut projects = state::scan(&project_root());
    projects.sort_by(|a, b| {
        b.last_commit
            .cmp(&a.last_commit)
            .then_with(|| a.label.cmp(&b.label))
    });
    if options.json {
        let rows: Vec<String> = projects
            .iter()
            .map(|project| {
                format!(
                    "{{\"path\":{},\"label\":{},\"branch\":{},\"changes\":{},\"last_commit\":{}}}",
                    json_string(&project.path.to_string_lossy()),
                    json_string(&project.label),
                    json_string(project.branch()),
                    project.change_count(),
                    project.last_commit
                )
            })
            .collect();
        println!("[{}]", rows.join(","));
    } else {
        for project in projects {
            let field = |text: &str| text.replace(['\t', '\n', '\r'], " ");
            println!(
                "{}\t{}\t{}\t{}\t{}",
                field(&project.path.to_string_lossy()),
                field(&project.label),
                field(project.branch()),
                project.change_count(),
                project.last_commit
            );
        }
    }
    Ok(())
}

fn context(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let snapshot = git::snapshot(&repo)?;
    let files = git::file_rows(&snapshot);
    let stashes = git::stashes(&repo)?;
    let commits = git::commits(&repo)?;
    let default_base = git::default_branch(&repo);

    let changes: Vec<String> = files.iter().map(file_json).collect();
    let stashes_json: Vec<String> = stashes
        .iter()
        .map(|stash| {
            format!(
                "{{\"reference\":{},\"message\":{}}}",
                json_string(&stash.reference),
                json_string(&stash.message)
            )
        })
        .collect();
    let commits_json: Vec<String> = commits.iter().map(commit_json).collect();
    let last = commits
        .first()
        .map(commit_json)
        .unwrap_or_else(|| "null".to_string());

    println!(
        "{{\"path\":{},\"label\":{},\"root\":{},\"branch\":{},\"upstream\":{},\"ahead\":{},\"behind\":{},\"default_base\":{},\"clean\":{},\"changes\":[{}],\"stashes\":[{}],\"commits\":[{}],\"last_commit\":{}}}",
        json_string(&repo.to_string_lossy()),
        json_string(&label(&repo)),
        json_string(&project_root().to_string_lossy()),
        json_string(&snapshot.branch),
        json_opt(snapshot.upstream.as_deref()),
        snapshot.ahead,
        snapshot.behind,
        json_opt(default_base.as_deref()),
        files.is_empty(),
        changes.join(","),
        stashes_json.join(","),
        commits_json.join(","),
        last
    );
    Ok(())
}

fn review(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let snapshot = git::snapshot(&repo)?;
    let base = match options.base.or_else(|| git::default_branch(&repo)) {
        Some(base) => base,
        None => {
            return Err(CliError::Failure(
                "no default branch (origin/HEAD, main, develop, or master)".to_string(),
            ));
        }
    };
    let head = options.head.unwrap_or_else(|| {
        if snapshot.branch == "(detached)" {
            "HEAD".to_string()
        } else {
            snapshot.branch.clone()
        }
    });
    let mut files = git::review_files(&repo, &base, &head)?;
    if let Some(path) = &options.file {
        files.retain(|file| &file.path == path);
    }
    let stats = git::review_stats(&repo, &base, &head)?;
    let files_json: Vec<String> = files
        .iter()
        .map(|file| {
            let counts = stats.get(&file.path).copied();
            format!(
                "{{\"path\":{},\"status\":{},\"additions\":{},\"deletions\":{}}}",
                json_string(&file.path),
                json_string(&file.status.to_string()),
                json_count(counts.and_then(|counts| counts.additions)),
                json_count(counts.and_then(|counts| counts.deletions))
            )
        })
        .collect();
    let patch = if options.patch {
        let patch = if let Some(path) = &options.file {
            git::review_diff(&repo, &base, &head, path)?
        } else {
            git::review_patch(&repo, &base, &head)?
        };
        json_string(&patch)
    } else {
        "null".to_string()
    };

    println!(
        "{{\"repo\":{},\"base\":{},\"head\":{},\"files\":[{}],\"patch\":{}}}",
        json_string(&repo.to_string_lossy()),
        json_string(&base),
        json_string(&head),
        files_json.join(","),
        patch
    );
    Ok(())
}

fn diff(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    if let Some(commit) = &options.commit {
        let patch = git::commit_diff_path(&repo, commit, options.file.as_deref())?;
        println!(
            "{{\"repo\":{},\"commit\":{},\"staged_only\":null,\"files\":[],\"patch\":{}}}",
            json_string(&repo.to_string_lossy()),
            json_string(commit),
            json_string(&patch)
        );
        return Ok(());
    }

    let snapshot = git::snapshot(&repo)?;
    let mut files = git::file_rows(&snapshot);
    if options.staged {
        files.retain(|file| file.staged);
    }
    if let Some(path) = &options.file {
        files.retain(|file| &file.path == path);
    }
    let mut rows = Vec::new();
    for file in files {
        let patch = git::diff(&repo, &file)?;
        rows.push(format!(
            "{{\"path\":{},\"orig\":{},\"status\":{},\"staged\":{},\"untracked\":{},\"patch\":{}}}",
            json_string(&file.path),
            json_opt(file.orig.as_deref()),
            json_string(&file.status.to_string()),
            file.staged,
            file.untracked(),
            json_string(&patch)
        ));
    }
    println!(
        "{{\"repo\":{},\"commit\":null,\"staged_only\":{},\"files\":[{}],\"patch\":null}}",
        json_string(&repo.to_string_lossy()),
        options.staged,
        rows.join(",")
    );
    Ok(())
}

fn log(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let revision = options.branch.as_deref().unwrap_or("HEAD");
    let limit = options.limit.unwrap_or(20);
    let commits = git::commits_limit(&repo, revision, limit)?;
    let rows: Vec<String> = commits.iter().map(commit_json).collect();
    println!("[{}]", rows.join(","));
    Ok(())
}

fn branches(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let rows: Vec<String> = git::branches(&repo)?
        .iter()
        .map(|branch| {
            format!(
                "{{\"name\":{},\"current\":{},\"upstream\":{}}}",
                json_string(&branch.name),
                branch.current,
                json_opt(branch.upstream.as_deref())
            )
        })
        .collect();
    println!("[{}]", rows.join(","));
    Ok(())
}

fn stashes(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let rows: Vec<String> = git::stashes(&repo)?
        .iter()
        .map(|stash| {
            format!(
                "{{\"reference\":{},\"message\":{}}}",
                json_string(&stash.reference),
                json_string(&stash.message)
            )
        })
        .collect();
    println!("[{}]", rows.join(","));
    Ok(())
}

fn ci(args: &[String]) -> Result<(), CliError> {
    match args.first().map(String::as_str) {
        Some("jobs") => ci_jobs(&args[1..]),
        Some("log") => ci_log(&args[1..]),
        _ => ci_summary(args),
    }
}

fn ci_summary(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let client = ci::Client::from_repo(&repo).map_err(CliError::Failure)?;
    let (pipeline, pipeline_id) = fetch_pipeline(&client, &repo, &options)?;
    let jobs = match pipeline_id {
        Some(id) => client.jobs(id).map_err(CliError::Failure)?,
        None => "[]".to_string(),
    };
    println!(
        "{{\"host\":{},\"project\":{},\"pipeline\":{},\"jobs\":{}}}",
        json_string(&client.host),
        json_string(&client.project),
        pipeline,
        jobs
    );
    Ok(())
}

fn ci_jobs(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    let repo = resolve_repo(options.path.as_deref())?;
    let client = ci::Client::from_repo(&repo).map_err(CliError::Failure)?;
    let (_, pipeline_id) = fetch_pipeline(&client, &repo, &options)?;
    let jobs = match pipeline_id {
        Some(id) => client.jobs(id).map_err(CliError::Failure)?,
        None => "[]".to_string(),
    };
    println!("{jobs}");
    Ok(())
}

fn ci_log(args: &[String]) -> Result<(), CliError> {
    let options = parse(args)?;
    if options.follow && options.json {
        return Err(CliError::Usage(
            "--follow cannot be combined with --json".to_string(),
        ));
    }
    let job = options
        .job
        .as_deref()
        .ok_or_else(|| CliError::Usage("fp ci log needs --job ID_OR_NAME".to_string()))?;
    let repo = resolve_repo(options.path.as_deref())?;
    let client = ci::Client::from_repo(&repo).map_err(CliError::Failure)?;
    let job_id = if let Ok(id) = job.parse::<u64>() {
        id
    } else {
        let (_, pipeline_id) = fetch_pipeline(&client, &repo, &options)?;
        client
            .resolve_job(job, pipeline_id)
            .map_err(CliError::Failure)?
    };

    if options.json {
        let trace = client.trace(job_id).map_err(CliError::Failure)?;
        println!(
            "{{\"host\":{},\"project\":{},\"job_id\":{},\"trace\":{}}}",
            json_string(&client.host),
            json_string(&client.project),
            job_id,
            json_string(&String::from_utf8_lossy(&trace))
        );
        return Ok(());
    }

    if options.follow {
        follow_trace(&client, job_id)?;
    } else {
        let trace = client.trace(job_id).map_err(CliError::Failure)?;
        print!("{}", String::from_utf8_lossy(&trace));
    }
    Ok(())
}

fn fetch_pipeline(
    client: &ci::Client,
    repo: &Path,
    options: &Options,
) -> Result<(String, Option<u64>), CliError> {
    if let Some(id) = &options.pipeline {
        return client.pipeline(id).map_err(CliError::Failure);
    }
    let branch = match &options.branch {
        Some(branch) => branch.clone(),
        None => {
            let snapshot = git::snapshot(repo)?;
            if snapshot.branch == "(detached)" {
                return Err(CliError::Failure(
                    "detached HEAD; pass --branch or --pipeline".to_string(),
                ));
            }
            snapshot.branch
        }
    };
    client.latest_pipeline(&branch).map_err(CliError::Failure)
}

fn follow_trace(client: &ci::Client, job_id: u64) -> Result<(), CliError> {
    let mut printed = 0;
    loop {
        let status = client.job_status(job_id).map_err(CliError::Failure)?;
        let trace = client.trace(job_id).map_err(CliError::Failure)?;
        if trace.len() > printed {
            print!("{}", String::from_utf8_lossy(&trace[printed..]));
            std::io::stdout().flush().ok();
            printed = trace.len();
        }
        if !matches!(status.trim(), "created" | "pending" | "running") {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

fn resolve_repo(input: Option<&str>) -> Result<PathBuf, CliError> {
    let path = Path::new(input.unwrap_or("."));
    let path = path
        .canonicalize()
        .map_err(|error| CliError::Failure(format!("{}: {error}", path.display())))?;
    let start = if path.is_file() {
        path.parent().unwrap_or(&path)
    } else {
        &path
    };
    for directory in start.ancestors() {
        if directory.join(".git").exists() {
            return Ok(directory.to_path_buf());
        }
    }
    Err(CliError::Failure(format!(
        "not a git repository: {}",
        start.display()
    )))
}

fn project_root() -> PathBuf {
    match std::env::var_os("FP_ROOT") {
        Some(root) => PathBuf::from(root),
        None => {
            let home = std::env::var_os("HOME").expect("HOME is not set");
            PathBuf::from(home).join("source")
        }
    }
}

fn label(repo: &Path) -> String {
    repo.strip_prefix(project_root())
        .unwrap_or(repo)
        .to_string_lossy()
        .into_owned()
}

fn file_json(file: &FileRow) -> String {
    format!(
        "{{\"path\":{},\"orig\":{},\"status\":{},\"staged\":{},\"untracked\":{}}}",
        json_string(&file.path),
        json_opt(file.orig.as_deref()),
        json_string(&file.status.to_string()),
        file.staged,
        file.untracked()
    )
}

fn commit_json(commit: &Commit) -> String {
    format!(
        "{{\"hash\":{},\"sha\":{},\"initials\":{},\"author\":{},\"subject\":{},\"branch\":{},\"unpushed\":{},\"time\":{}}}",
        json_string(&commit.hash),
        json_string(&commit.sha),
        json_string(&commit.initials),
        json_string(&commit.author),
        json_string(&commit.subject),
        json_opt(commit.branch.as_deref()),
        commit.unpushed,
        commit.time
    )
}

fn json_opt(value: Option<&str>) -> String {
    value.map(json_string).unwrap_or_else(|| "null".to_string())
}

fn json_count(value: Option<u64>) -> String {
    value.map_or_else(|| "null".to_string(), |value| value.to_string())
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}
