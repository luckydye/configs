use crate::ci;
use crate::git;
use crate::state::{
    self, BranchTab, Confirm, HistoryTarget, Nav, Palette, PaletteAction, PaletteContext,
    PaletteEntry, Project, Prompt, State,
};
use crate::ui::{self, Ui};
use opentui::prelude::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

/// Delivered from the background scan thread.
pub struct ScanResult(pub Vec<Project>);

/// Delivered after the selected project, its commits, and the selected file's diff are read.
pub struct Loaded {
    pub path: PathBuf,
    pub snapshot: Option<git::Snapshot>,
    /// Raw `git status` output, compared against while watching for outside changes.
    pub raw: Option<String>,
    pub last_commit: Option<i64>,
    pub commits: Option<Vec<git::Commit>>,
    pub stashes: Option<Vec<git::Stash>>,
    pub branches: Option<Vec<git::Branch>>,
    pub remote_branches: Option<Vec<git::Branch>>,
    pub base: Option<String>,
    pub file: Option<(String, bool)>,
    pub diff: Option<Result<String, String>>,
    pub history: Option<HistoryTarget>,
}

/// Delivered after a background fetch of a selected project.
pub struct Fetched {
    pub path: PathBuf,
    pub result: Result<String, String>,
    pub snapshot: Option<git::Snapshot>,
    pub raw: Option<String>,
    pub last_commit: i64,
    pub commits: Option<Vec<git::Commit>>,
    pub remote_branches: Option<Vec<git::Branch>>,
}

pub struct SessionResult {
    pub path: PathBuf,
    pub result: Result<String, String>,
}

#[derive(Clone, Copy)]
enum SessionAction {
    Start,
    Stop,
}

impl SessionAction {
    fn env(self) -> &'static str {
        match self {
            Self::Start => "FP_SESSION",
            Self::Stop => "FP_STOP_SESSION",
        }
    }

    fn starting(self) -> &'static str {
        match self {
            Self::Start => "starting",
            Self::Stop => "stopping",
        }
    }

    fn started(self) -> &'static str {
        match self {
            Self::Start => "started",
            Self::Stop => "stopped",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
        }
    }
}

pub struct CiLoaded {
    pub path: PathBuf,
    pub result: Result<Vec<ci::Pipeline>, String>,
}

pub struct CiJobsLoaded {
    pub path: PathBuf,
    pub pipeline_id: u64,
    pub result: Result<Vec<ci::Job>, String>,
}

pub struct CiTraceLoaded {
    pub path: PathBuf,
    pub pipeline_id: u64,
    pub job: ci::Job,
    pub result: Result<Vec<u8>, String>,
}

pub struct MoreCommitsLoaded {
    pub path: PathBuf,
    pub revision: String,
    pub result: Result<Vec<git::Commit>, String>,
}

pub struct BranchCommitsLoaded {
    pub path: PathBuf,
    pub branch: String,
    pub result: Result<Vec<git::Commit>, String>,
}

pub struct AiCommitSuggestion {
    pub path: PathBuf,
    pub default: String,
    pub text: Option<String>,
}

pub struct CiPoll {
    pub path: PathBuf,
}

/// Delivered after the selected repository's status is re-read while idling.
pub struct GitPoll {
    pub path: PathBuf,
    pub raw: Result<String, String>,
}

pub struct CheckoutResult {
    pub path: PathBuf,
    pub result: Result<String, String>,
    pub snapshot: Option<git::Snapshot>,
    pub last_commit: i64,
    pub commits: Vec<git::Commit>,
    pub branches: Vec<git::Branch>,
    pub base: Option<String>,
}

pub struct PreviewData {
    pub preview: crate::state::Preview,
    pub file: Option<String>,
    pub diff: String,
}

pub struct PreviewLoaded {
    pub path: PathBuf,
    pub target: HistoryTarget,
    pub result: Result<PreviewData, String>,
}

pub struct PreviewDiffLoaded {
    pub path: PathBuf,
    pub target: HistoryTarget,
    pub file: String,
    pub result: Result<String, String>,
}

fn preview_from(
    label: String,
    title: String,
    body: String,
    author: String,
    when: String,
    files: Vec<git::FileChange>,
) -> crate::state::Preview {
    let additions = files.iter().filter_map(|file| file.additions).sum();
    let deletions = files.iter().filter_map(|file| file.deletions).sum();
    crate::state::Preview {
        label,
        title,
        body,
        author,
        when,
        files,
        additions,
        deletions,
    }
}

fn build_commit_preview(repo: &Path, hash: &str) -> Result<PreviewData, String> {
    let details = git::commit_details(repo, hash)?;
    let files = git::commit_file_changes(repo, hash)?;
    let mut lines = details.message.lines();
    let title = lines.next().unwrap_or("").to_string();
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    let preview = preview_from(
        hash.chars().take(7).collect(),
        title,
        body,
        details.author,
        details.when,
        files,
    );
    let file = preview.files.first().map(|file| file.path.clone());
    let diff = match &file {
        Some(path) => git::commit_diff_path(repo, hash, Some(path))?,
        None => String::new(),
    };
    Ok(PreviewData {
        preview,
        file,
        diff,
    })
}

fn build_stash_preview(repo: &Path, reference: &str, title: String) -> Result<PreviewData, String> {
    let files = git::stash_file_changes(repo, reference)?;
    let details = git::commit_details(repo, reference).ok();
    let author = details
        .as_ref()
        .map(|details| details.author.clone())
        .unwrap_or_default();
    let when = details
        .as_ref()
        .map(|details| details.when.clone())
        .unwrap_or_default();
    let preview = preview_from(
        reference.to_string(),
        title,
        String::new(),
        author,
        when,
        files,
    );
    let file = preview.files.first().map(|file| file.path.clone());
    let diff = match &file {
        Some(path) => git::stash_diff_path(repo, reference, path)?,
        None => String::new(),
    };
    Ok(PreviewData {
        preview,
        file,
        diff,
    })
}

fn build_preview_diff(repo: &Path, target: &HistoryTarget, file: &str) -> Result<String, String> {
    match target {
        HistoryTarget::Commit(hash) => git::commit_diff_path(repo, hash, Some(file)),
        HistoryTarget::Stash(reference) => git::stash_diff_path(repo, reference, file),
        HistoryTarget::WorkingTree => Err("no history preview".to_string()),
    }
}

type HistoryCache = HashMap<PathBuf, (Vec<git::Commit>, Vec<git::Stash>)>;

const HISTORY_BATCH: usize = 60;
const GIT_POLL_INTERVAL: Duration = Duration::from_secs(1);

fn ai_squash_message(repo: &Path, branch: &str, base: &str) -> Option<String> {
    let stat = git::staged_stat(repo).unwrap_or_default();
    let patch = git::staged_patch(repo).unwrap_or_default();
    let patch = patch.chars().take(6000).collect::<String>();
    let prompt = format!(
        "Write a git squash-merge commit message for merging branch {branch:?} into {base:?}.          Return only the commit message, using a Conventional Commits subject and an optional body.          Do not use tools. Do not explain.\n\nChanges:\n{stat}\n{patch}"
    );
    let output = Command::new("opencode")
        .args(["run", "--format", "json", &prompt])
        .current_dir(repo)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut jq = Command::new("jq")
        .args([
            "-r",
            "[select(.type == \"text\") | .part.text] | join(\"\\n\")",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    use std::io::Write;
    jq.stdin
        .take()
        .expect("jq stdin")
        .write_all(&output.stdout)
        .ok()?;
    let output = jq.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text.chars().take(1000).collect())
    }
}

pub struct Controller {
    app: App,
    ui: Ui,
    state: Rc<RefCell<State>>,
    data_timer: RefCell<Option<TimerId>>,
    preview_timer: RefCell<Option<TimerId>>,
    ci_timer: RefCell<Option<TimerId>>,
    ci_poll_timer: RefCell<Option<TimerId>>,
    git_poll_timer: RefCell<Option<TimerId>>,
    fetch_timer: RefCell<Option<TimerId>>,
    fetching: Rc<RefCell<HashSet<PathBuf>>>,
    ci_fetching: Rc<RefCell<HashSet<PathBuf>>>,
    ci_cache: Rc<RefCell<HashMap<PathBuf, Vec<ci::Pipeline>>>>,
    history_cache: Rc<RefCell<HistoryCache>>,
    loading_commits: Rc<RefCell<HashSet<PathBuf>>>,
    launching: Rc<RefCell<HashSet<PathBuf>>>,
}

impl Controller {
    pub fn new(app: &App, root: PathBuf, cached: Vec<Project>) -> Rc<Self> {
        let state = Rc::new(RefCell::new(State::new(root)));
        if !cached.is_empty() {
            let mut state = state.borrow_mut();
            state.replace_projects(cached, None);
            state.load_files();
        }
        let ui = ui::build(app);
        let controller = Rc::new(Self {
            app: app.clone(),
            ui,
            state,
            data_timer: RefCell::new(None),
            preview_timer: RefCell::new(None),
            ci_timer: RefCell::new(None),
            ci_poll_timer: RefCell::new(None),
            git_poll_timer: RefCell::new(None),
            fetch_timer: RefCell::new(None),
            fetching: Rc::new(RefCell::new(HashSet::new())),
            ci_fetching: Rc::new(RefCell::new(HashSet::new())),
            ci_cache: Rc::new(RefCell::new(HashMap::new())),
            history_cache: Rc::new(RefCell::new(HashMap::new())),
            loading_commits: Rc::new(RefCell::new(HashSet::new())),
            launching: Rc::new(RefCell::new(HashSet::new())),
        });
        Self::bind(&controller);
        controller.sync();
        controller
    }

    fn bind(controller: &Rc<Self>) {
        let c = controller.clone();
        controller
            .ui
            .projects
            .on_change(move |_cx, index| c.select_project(index));

        let c = controller.clone();
        controller
            .ui
            .projects
            .on_click(move |_cx, _event| c.focus_filter());

        let c = controller.clone();
        controller
            .ui
            .files
            .on_change(move |_cx, index| c.select_change(index));

        let c = controller.clone();
        controller.ui.files.on_select(move |_cx, _index| {
            c.ui.diff.code_views().0.focus();
            c.sync();
        });

        let c = controller.clone();
        controller
            .ui
            .branches
            .on_change(move |_cx, index| c.select_branch(index));

        let c = controller.clone();
        controller
            .ui
            .branch_tabs
            .on_change(move |_cx, index, _tab| c.select_branch_tab(index));

        let c = controller.clone();
        controller
            .ui
            .review
            .on_change(move |_cx, index| c.select_review(index));

        let c = controller.clone();
        controller
            .ui
            .review
            .on_click(move |_cx, _event| c.focus_filter());

        let c = controller.clone();
        controller
            .ui
            .commits_view
            .on_key(move |cx, key| c.navigate_history(cx, key));

        for (index, line) in controller.ui.commit_lines.iter().enumerate() {
            let c = controller.clone();
            line.on_mouse(move |_cx, event| {
                if event.kind == MouseEventKind::Down(MouseButton::Left) {
                    c.select_history(index);
                }
            });
        }

        let c = controller.clone();
        controller
            .ui
            .filter
            .on_change(move |_cx, text| c.set_filter(text.to_string()));

        let c = controller.clone();
        controller
            .ui
            .filter
            .on_submit(move |_cx, _text| c.activate_nav());

        let c = controller.clone();
        controller
            .ui
            .commit
            .on_submit(move |_cx, text| c.submit_prompt(text));

        let c = controller.clone();
        controller
            .ui
            .command
            .on_submit(move |_cx, text| c.run_command(text));

        let c = controller.clone();
        controller
            .ui
            .palette_input
            .on_change(move |_cx, text| c.filter_palette(text));

        let c = controller.clone();
        controller
            .ui
            .palette_input
            .on_submit(move |cx, _text| c.run_palette(cx));

        let c = controller.clone();
        controller
            .ui
            .palette_list
            .on_change(move |_cx, index, _option| c.select_palette(index));

        let c = controller.clone();
        controller
            .ui
            .palette_list
            .on_select(move |cx, index, _option| {
                c.select_palette(index);
                c.run_palette(cx);
            });

        let c = controller.clone();
        controller
            .ui
            .scrim
            .on_click(move |_cx, _event| c.close_palette());

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &ScanResult| c.apply_scan(&message.0));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &Loaded| c.apply_loaded(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &Fetched| c.apply_fetched(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &CiLoaded| c.apply_ci(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &CiJobsLoaded| c.apply_ci_jobs(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &CiTraceLoaded| c.apply_ci_trace(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &MoreCommitsLoaded| c.apply_more_commits(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &BranchCommitsLoaded| c.apply_branch_commits(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &AiCommitSuggestion| c.apply_ai_suggestion(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &CheckoutResult| c.apply_checkout(message));

        let c = controller.clone();
        controller.app.on_message(move |_cx, message: &CiPoll| {
            if c.state
                .borrow()
                .selected_project()
                .map(|project| project.path.as_path())
                == Some(message.path.as_path())
            {
                c.schedule_ci(message.path.clone());
            }
        });

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &GitPoll| c.apply_git_poll(message));

        let c = controller.clone();
        controller.app.on_terminal_focus(move |_cx, focused| {
            if focused {
                c.refresh_on_focus();
            }
        });

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &PreviewLoaded| c.apply_preview_loaded(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &PreviewDiffLoaded| c.apply_preview_diff(message));

        let c = controller.clone();
        controller
            .app
            .on_message(move |_cx, message: &SessionResult| c.apply_session(message));

        let c = controller.clone();
        controller
            .app
            .on_key_capture(move |cx, key| c.navigate_from_filter(cx, key));

        let c = controller.clone();
        controller.app.on_key(move |cx, key| c.handle_key(cx, key));
    }

    pub fn state(&self) -> Rc<RefCell<State>> {
        self.state.clone()
    }

    fn sync(&self) {
        ui::sync(&self.app, &self.ui, &self.state.borrow());
    }

    fn filter_focused(&self) -> bool {
        self.app
            .focused()
            .is_some_and(|focused| focused.is(&self.ui.filter))
    }

    fn focus_filter(&self) {
        let nav = self.state.borrow().nav;
        if nav != Nav::Projects && nav != Nav::Review {
            self.state.borrow_mut().nav = Nav::Projects;
            self.sync();
        }
        self.ui.filter.focus();
        self.sync();
    }

    fn current_context(&self) -> PaletteContext {
        if self.state.borrow().nav == Nav::Review {
            return PaletteContext::Review;
        }
        let Some(focused) = self.app.focused() else {
            return PaletteContext::Projects;
        };
        if focused.is(&self.ui.commits_view) {
            return PaletteContext::History;
        }
        if focused.is(&self.ui.files) {
            return PaletteContext::Files;
        }
        let (left, right) = self.ui.diff.code_views();
        if focused.is(&left) || focused.is(&right) {
            return PaletteContext::Diff;
        }
        if focused.is(&self.ui.branches) {
            return PaletteContext::Branches;
        }
        PaletteContext::Projects
    }

    fn focus_context(&self, context: PaletteContext) {
        match context {
            PaletteContext::Projects => self.ui.filter.focus(),
            PaletteContext::Branches => self.ui.branches.focus(),
            PaletteContext::Files => self.ui.files.focus(),
            PaletteContext::Diff => self.ui.diff.code_views().0.focus(),
            PaletteContext::History => self.ui.commits_view.focus(),
            PaletteContext::Review => self.ui.filter.focus(),
        }
        self.sync();
    }

    fn open_palette(&self) {
        {
            let state = self.state.borrow();
            if state.palette.is_some() || state.prompt.is_some() || state.confirm.is_some() {
                return;
            }
        }
        let context = self.current_context();
        let entries = self.palette_entries(context);
        if entries.is_empty() {
            return;
        }
        self.state.borrow_mut().palette = Some(Palette::new(context, entries));
        self.sync();
        self.ui.palette_input.set_value("");
        self.ui.palette_input.focus();
    }

    fn close_palette(&self) {
        let palette = self.state.borrow_mut().palette.take();
        if let Some(palette) = palette {
            self.sync();
            self.focus_context(palette.context);
        }
    }

    fn filter_palette(&self, query: &str) {
        {
            let mut state = self.state.borrow_mut();
            let Some(palette) = state.palette.as_mut() else {
                return;
            };
            palette.query = query.to_string();
            palette.apply_query();
        }
        self.sync();
    }

    fn select_palette(&self, index: usize) {
        {
            let mut state = self.state.borrow_mut();
            let Some(palette) = state.palette.as_mut() else {
                return;
            };
            palette.selected = index;
        }
        self.sync();
    }

    fn run_palette(self: &Rc<Self>, cx: &mut Cx<'_>) {
        let (action, commit_hash) = {
            let state = self.state.borrow();
            let Some(palette) = state.palette.as_ref() else {
                return;
            };
            let Some(entry) = palette.selected_entry() else {
                return;
            };
            let hash = state
                .selected_commit()
                .map(|commit| commit.sha.clone());
            (entry.action, hash)
        };
        self.close_palette();
        match action {
            PaletteAction::OpenSession => self.launch(),
            PaletteAction::StopSession => self.stop_session(),
            PaletteAction::Stage => self.toggle_stage(),
            PaletteAction::Discard => self.ask_discard(),
            PaletteAction::Commit => self.open_commit(false),
            PaletteAction::Amend => self.open_commit(true),
            PaletteAction::Review => self.start_review(),
            PaletteAction::ExitReview => self.exit_review(),
            PaletteAction::ReloadReview => self.reload_review(),
            PaletteAction::Checkout => self.checkout_selected(),
            PaletteAction::Merge => self.merge_selected(),
            PaletteAction::NewBranch => self.open_new_branch(),
            PaletteAction::DeleteBranch => self.ask_delete_branch(),
            PaletteAction::MarkBase => self.mark_base(),
            PaletteAction::CopyCommitHash => {
                let Some(hash) = commit_hash else {
                    self.report("no commit selected", true);
                    return;
                };
                if self.app.copy_to_clipboard(&hash) {
                    self.report(format!("copied {hash}"), false);
                } else {
                    self.report("clipboard is unavailable", true);
                }
            }
            PaletteAction::PopStash(index) => self.stash_pop(index),
            PaletteAction::ApplyStash(index) => self.stash_apply(index),
            PaletteAction::CiLog(job) => self.show_ci_log(job),
            PaletteAction::DropStash(index) => self.ask_drop_stash(index),
            PaletteAction::StashAll => self.stash_push(),
            PaletteAction::Fetch => self.run_project_action(git::fetch, "fetch"),
            PaletteAction::Pull => self.run_project_action(git::pull, "pull"),
            PaletteAction::Push => self.push_selected(),
            PaletteAction::FocusChanges => {
                self.ui.files.focus();
                self.sync();
            }
            PaletteAction::FocusDiff => {
                self.ui.diff.code_views().0.focus();
                self.sync();
            }
            PaletteAction::BackToProjects => self.close_nav(),
            PaletteAction::Refresh => self.scan_async(),
            PaletteAction::Quit => cx.quit(),
        }
    }

    fn palette_entries(&self, context: PaletteContext) -> Vec<PaletteEntry> {
        use PaletteAction as A;
        let state = self.state.borrow();
        let mut entries = Vec::new();
        match context {
            PaletteContext::Projects => {
                if let Some(project) = state.selected_project() {
                    entries.push(PaletteEntry::new(
                        A::OpenSession,
                        format!("open session · {}", project.label),
                        "enter",
                    ));
                    entries.push(PaletteEntry::new(
                        A::StopSession,
                        format!("stop session · {}", project.label),
                        "",
                    ));
                }
                entries.push(PaletteEntry::new(A::Fetch, "fetch", "f"));
                entries.push(PaletteEntry::new(A::Pull, "pull", "p"));
                entries.push(PaletteEntry::new(A::Push, "push", "P"));
            }
            PaletteContext::Files => {
                if state.preview_active() {
                    entries.push(PaletteEntry::new(A::FocusDiff, "show diff", "enter"));
                } else {
                    match state.change_nodes().get(state.file_sel) {
                        Some(crate::state::PathNode::File { row, .. }) => {
                            let file = &state.files[*row];
                            let path = file.display_path();
                            entries.push(if file.staged {
                                PaletteEntry::new(A::Stage, format!("unstage {path}"), "space")
                            } else {
                                PaletteEntry::new(A::Stage, format!("stage {path}"), "space")
                            });
                            entries.push(PaletteEntry::new(
                                A::Discard,
                                format!("discard {path}"),
                                "d",
                            ));
                        }
                        Some(crate::state::PathNode::Dir { label, rows, .. }) => {
                            let staged = rows.iter().all(|row| state.files[*row].staged);
                            entries.push(if staged {
                                PaletteEntry::new(A::Stage, format!("unstage {label}/"), "space")
                            } else {
                                PaletteEntry::new(A::Stage, format!("stage {label}/"), "space")
                            });
                        }
                        _ => {}
                    }
                    if state.selected_file().is_some() {
                        entries.push(PaletteEntry::new(A::FocusDiff, "show diff", "enter"));
                    }
                    entries.push(PaletteEntry::new(A::Commit, "commit staged changes", "c"));
                    entries.push(PaletteEntry::new(A::Amend, "amend last commit", "C"));
                }
            }
            PaletteContext::Diff => {
                entries.push(PaletteEntry::new(
                    A::FocusChanges,
                    "focus changes",
                    "shift+tab",
                ));
                if !state.preview_active() {
                    entries.push(PaletteEntry::new(A::Commit, "commit staged changes", "c"));
                    entries.push(PaletteEntry::new(A::Amend, "amend last commit", "C"));
                }
            }
            PaletteContext::Branches => {
                if let Some(branch) = state.selected_branch() {
                    entries.push(PaletteEntry::new(
                        A::Checkout,
                        format!("checkout {}", branch.name),
                        "enter",
                    ));
                }
                entries.push(PaletteEntry::new(A::Fetch, "fetch", "f"));
                entries.push(PaletteEntry::new(A::Pull, "pull", "p"));
                entries.push(PaletteEntry::new(A::Push, "push", "P"));
                entries.push(PaletteEntry::new(A::Review, "review branch", "ctrl-v"));
                if state.branch_tab == BranchTab::Local {
                    entries.push(PaletteEntry::new(A::NewBranch, "new local branch", "b"));
                }
                if state.branch_tab == BranchTab::Local
                    && let Some(branch) = state.selected_branch()
                {
                    let target = state
                        .base_branch
                        .clone()
                        .or_else(|| {
                            state
                                .branches
                                .iter()
                                .find(|candidate| candidate.current)
                                .map(|candidate| candidate.name.clone())
                        })
                        .unwrap_or_else(|| "current".to_string());
                    if !branch.current || state.base_branch.as_deref() != Some(&branch.name) {
                        entries.push(PaletteEntry::new(
                            A::MarkBase,
                            format!("mark {} as base", branch.name),
                            "ctrl-space",
                        ));
                    }
                    if branch.name != target {
                        entries.push(PaletteEntry::new(
                            A::Merge,
                            format!("merge {} into {target}", branch.name),
                            "ctrl-m",
                        ));
                    }
                    if !branch.current {
                        entries.push(PaletteEntry::new(
                            A::DeleteBranch,
                            format!("delete {}", branch.name),
                            "D",
                        ));
                    }
                }
                entries.push(PaletteEntry::new(
                    A::BackToProjects,
                    "back to projects",
                    "esc",
                ));
            }
            PaletteContext::Review => {
                entries.push(PaletteEntry::new(A::ExitReview, "exit review", "esc"));
                entries.push(PaletteEntry::new(A::ReloadReview, "reload review", "r"));
            }
            PaletteContext::History => {
                if let Some(commit) = state.selected_commit() {
                    entries.push(PaletteEntry::new(
                        A::CopyCommitHash,
                        format!("copy commit hash · {}", commit.hash),
                        "",
                    ));
                }
                if let Some((index, stash)) = state.selected_stash() {
                    entries.push(PaletteEntry::new(
                        A::PopStash(index),
                        format!("pop {}", stash.reference),
                        "",
                    ));
                    entries.push(PaletteEntry::new(
                        A::ApplyStash(index),
                        format!("apply {}", stash.reference),
                        "",
                    ));
                    entries.push(PaletteEntry::new(
                        A::DropStash(index),
                        format!("drop {}", stash.reference),
                        "",
                    ));
                }
            }
        }
        entries.push(PaletteEntry::new(A::StashAll, "stash all changes", "S"));
        entries.push(PaletteEntry::new(A::Refresh, "refresh projects", "r"));
        entries.push(PaletteEntry::new(A::Quit, "quit", "q"));
        entries
    }

    /// In fzf the prompt keeps focus while the arrow keys move the list; do the same here.
    fn navigate_from_filter(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        if self.state.borrow().confirm.is_some() {
            if key.matches("enter") || key.matches("linefeed") {
                self.confirm_accept();
            } else if key.matches("esc") || key.matches("ctrl+c") {
                self.state.borrow_mut().confirm = None;
                self.sync();
            }
            cx.stop_propagation();
            return;
        }
        if self.filter_focused() && key.matches("ctrl+k") {
            self.open_palette();
            cx.stop_propagation();
            return;
        }
        if self.filter_focused() {
            if key.matches("ctrl+v") {
                self.start_review();
                cx.stop_propagation();
                return;
            }
            if key.code == KeyCode::Char('!') {
                self.open_command();
                cx.stop_propagation();
                return;
            }
            if key.matches("ctrl+f") {
                self.run_project_action(git::fetch, "fetch");
                cx.stop_propagation();
                return;
            }
            if key.matches("ctrl+p") {
                self.run_project_action(git::pull, "pull");
                cx.stop_propagation();
                return;
            }
            if key.matches("shift+p") || key.matches("P") {
                self.push_selected();
                cx.stop_propagation();
                return;
            }
        }
        if self.state.borrow().palette.is_some() {
            if key.matches("tab") || key.matches("shift+tab") {
                cx.stop_propagation();
                return;
            }
            if !self
                .app
                .focused()
                .is_some_and(|focused| focused.is(&self.ui.palette_input))
            {
                return;
            }
            let action = if key.matches("up") || key.matches("ctrl+p") {
                SelectAction::MoveUp
            } else if key.matches("down") || key.matches("ctrl+n") {
                SelectAction::MoveDown
            } else if key.matches("pageup") {
                SelectAction::PageUp
            } else if key.matches("pagedown") {
                SelectAction::PageDown
            } else {
                return;
            };
            self.ui.palette_list.perform(action);
            cx.stop_propagation();
            return;
        }
        if key.matches("tab") || key.code == KeyCode::Char('\t') {
            self.app.focus_next();
            self.sync();
            cx.stop_propagation();
            return;
        }
        if key.matches("shift+tab") || key.matches("backtab") || key.code == KeyCode::BackTab {
            self.app.focus_previous();
            self.sync();
            cx.stop_propagation();
            return;
        }
        if !self.filter_focused() {
            return;
        }
        let action = if key.matches("up") {
            TableAction::MoveUp
        } else if key.matches("down") {
            TableAction::MoveDown
        } else if key.matches("pageup") {
            TableAction::PageUp
        } else if key.matches("pagedown") {
            TableAction::PageDown
        } else {
            return;
        };
        let nav = self.state.borrow().nav;
        match nav {
            Nav::Projects => {
                if self.branches_focused() {
                    self.ui.branches.perform(action);
                } else {
                    self.ui.projects.perform(action);
                }
            }
            Nav::Review => {
                self.ui.review.perform(action);
            }
        };
        cx.stop_propagation();
    }

    fn confirm_accept(self: &Rc<Self>) {
        let confirm = self.state.borrow_mut().confirm.take();
        match confirm {
            Some(Confirm::Discard(index)) => self.discard(index),
            Some(Confirm::DropStash(index)) => self.drop_stash(index),
            Some(Confirm::DeleteBranch(branch)) => self.delete_branch(branch),
            None => {}
        }
        self.sync();
    }

    fn history_focused(&self) -> bool {
        self.app
            .focused()
            .is_some_and(|focused| focused.is(&self.ui.commits_view))
    }

    fn branches_focused(&self) -> bool {
        self.app
            .focused()
            .is_some_and(|focused| focused.is(&self.ui.branches))
    }

    fn select_history(&self, index: usize) {
        let state = self.state.borrow();
        if state.nav != Nav::Projects || index >= state.history_len() {
            return;
        }
        drop(state);
        {
            let mut state = self.state.borrow_mut();
            state.history_sel = index;
            state.reveal_history();
        }
        self.ui.commits_view.focus();
        self.sync();
        self.schedule_preview();
        self.maybe_load_more_commits();
    }

    fn navigate_history(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        {
            let state = self.state.borrow();
            if state.confirm.is_some() || state.prompt.is_some() {
                return;
            }
        }
        if !self.history_focused() {
            return;
        }
        let len = self.state.borrow().history_len();
        if len == 0 {
            return;
        }
        if key.matches("up") || key.matches("k") {
            let mut state = self.state.borrow_mut();
            state.history_sel = state.history_sel.saturating_sub(1);
            state.reveal_history();
            drop(state);
            self.sync();
            self.schedule_preview();
            self.maybe_load_more_commits();
            cx.stop_propagation();
        } else if key.matches("down") || key.matches("j") {
            let mut state = self.state.borrow_mut();
            state.history_sel = (state.history_sel + 1).min(len - 1);
            state.reveal_history();
            drop(state);
            self.sync();
            self.schedule_preview();
            self.maybe_load_more_commits();
            cx.stop_propagation();
        } else if key.matches("esc") {
            self.ui.filter.focus();
            self.sync();
            cx.stop_propagation();
        }
    }

    /// Restores the terminal for a git command that may prompt (signing, credentials, hooks).
    fn suspend(self: &Rc<Self>, task: impl FnOnce(&Controller) + 'static) {
        let controller = self.clone();
        self.app.release_terminal(move |_cx| task(&controller));
    }

    fn current_repo(&self) -> Option<PathBuf> {
        self.state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone())
    }

    fn report(&self, text: impl Into<String>, error: bool) {
        self.state.borrow_mut().message(text, error);
        self.sync();
    }

    fn select_project(&self, display: usize) {
        let target = {
            let state = self.state.borrow();
            let count = state.visible.len();
            if count == 0 {
                return;
            }
            let recent = state.recent_count();
            let separator = recent > 0 && recent < count;
            if separator && display == recent {
                if state.project_sel < recent {
                    recent
                } else {
                    recent - 1
                }
            } else if separator && display > recent {
                (display - 1).min(count - 1)
            } else {
                display.min(count - 1)
            }
        };
        {
            let mut state = self.state.borrow_mut();
            state.project_sel = target;
            state.load_files();
            state.diff.clear();
            state.diff_label.clear();
            state.commits.clear();
            state.branch_commits.clear();
            state.branch_loading = false;
            state.branches.clear();
            state.branch_sel = 0;
            state.branch_tab = BranchTab::Local;
            state.remote_branches.clear();
            state.remote_branch_sel = 0;
            state.base_branch = None;
            state.pipelines.clear();
            state.ci_error = None;
            state.ci_log = None;
            state.ci_jobs.clear();
            state.preview = None;
            state.preview_sel = 0;
            state.preview_loading = false;
            state.preview_diff_loading = false;
            state.history_sel = 0;
            state.history_offset = 0;
            state.commits_loading_more = false;
            state.loading = true;
            if let Some(path) = state.selected_project().map(|project| project.path.clone())
                && let Some((commits, stashes)) = self.history_cache.borrow().get(&path).cloned()
            {
                state.commits = commits;
                state.stashes = stashes;
                state.clamp_history_sel();
            }
        }
        self.sync();
        self.schedule_load(true);
        self.schedule_fetch();
        self.schedule_git_poll();
    }

    fn select_change(&self, index: usize) {
        if self.state.borrow().preview_active() {
            let target = {
                let state = self.state.borrow();
                let count = state.preview_nodes().len();
                if count == 0 {
                    return;
                }
                index.min(count - 1)
            };
            self.state.borrow_mut().preview_sel = target;
            self.sync();
            self.schedule_preview_diff();
            return;
        }
        let target = {
            let state = self.state.borrow();
            let count = state.change_nodes().len();
            if count == 0 {
                return;
            }
            index.min(count - 1)
        };
        {
            let mut state = self.state.borrow_mut();
            state.file_sel = target;
            state.history_sel = 0;
            state.diff.clear();
            state.diff_label.clear();
        }
        self.sync();
        self.schedule_load(false);
    }

    fn load_diff(&self) {
        let target = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| (project.path.clone(), state.history_target()))
        };
        let Some((repo, Some(target))) = target else {
            let mut state = self.state.borrow_mut();
            state.diff.clear();
            state.diff_label.clear();
            return;
        };
        match &target {
            HistoryTarget::WorkingTree => {
                self.clear_preview();
                self.load_working_diff(&repo);
            }
            HistoryTarget::Commit(hash) => self.load_commit_preview(&repo, hash),
            HistoryTarget::Stash(reference) => self.load_stash_preview(&repo, reference),
        }
    }

    fn load_working_diff(&self, repo: &Path) {
        let file = self.state.borrow().selected_file().cloned();
        let Some(file) = file else {
            let mut state = self.state.borrow_mut();
            state.diff.clear();
            state.diff_label.clear();
            return;
        };
        let diff = git::diff(repo, &file);
        let mut state = self.state.borrow_mut();
        match diff {
            Ok(diff) => state.diff = diff,
            Err(error) => {
                state.message(error.clone(), true);
                state.diff = error;
            }
        }
        state.diff_label = file.path.clone();
    }

    fn load_commit_preview(&self, repo: &Path, hash: &str) {
        match build_commit_preview(repo, hash) {
            Ok(data) => self.set_preview_data(data),
            Err(error) => {
                self.clear_preview();
                self.report(error, true);
            }
        }
    }

    fn load_stash_preview(&self, repo: &Path, reference: &str) {
        let title = self
            .state
            .borrow()
            .stashes
            .iter()
            .find(|stash| stash.reference == reference)
            .map(|stash| stash.message.clone())
            .unwrap_or_else(|| reference.to_string());
        match build_stash_preview(repo, reference, title) {
            Ok(data) => self.set_preview_data(data),
            Err(error) => {
                self.clear_preview();
                self.report(error, true);
            }
        }
    }

    fn set_preview_data(&self, data: PreviewData) {
        let mut state = self.state.borrow_mut();
        state.preview = Some(data.preview);
        state.preview_sel = 0;
        state.preview_loading = false;
        state.preview_diff_loading = false;
        state.diff = data.diff;
        state.diff_label = data.file.unwrap_or_default();
        drop(state);
        self.sync();
    }

    fn clear_preview(&self) {
        let mut state = self.state.borrow_mut();
        state.preview = None;
        state.preview_sel = 0;
        state.preview_loading = false;
        state.preview_diff_loading = false;
        state.diff.clear();
        state.diff_label.clear();
    }

    fn schedule_preview(&self) {
        if let Some(timer) = self.preview_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        {
            let mut state = self.state.borrow_mut();
            state.ci_log = None;
            state.ci_jobs.clear();
        }
        let target = {
            let state = self.state.borrow();
            state.selected_project().map(|project| {
                (
                    project.path.clone(),
                    state.history_target(),
                    state
                        .stashes
                        .iter()
                        .find(|stash| {
                            matches!(
                                state.history_target(),
                                Some(HistoryTarget::Stash(reference)) if reference == stash.reference
                            )
                        })
                        .map(|stash| stash.message.clone()),
                )
            })
        };
        let Some((path, Some(target), stash_title)) = target else {
            return;
        };
        if matches!(target, HistoryTarget::WorkingTree) {
            self.clear_preview();
            self.state.borrow_mut().preview_diff_loading = true;
            self.sync();
            self.schedule_load(false);
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.preview = None;
            state.preview_sel = 0;
            state.preview_loading = true;
            state.preview_diff_loading = false;
            state.diff.clear();
            state.diff_label.clear();
        }
        self.sync();
        let proxy = self.app.proxy();
        let timer = self
            .app
            .set_timeout(Duration::from_millis(100), move |_cx| {
                std::thread::spawn(move || {
                    let result = match &target {
                        HistoryTarget::Commit(hash) => build_commit_preview(&path, hash),
                        HistoryTarget::Stash(reference) => {
                            build_stash_preview(&path, reference, stash_title.unwrap_or_default())
                        }
                        HistoryTarget::WorkingTree => return,
                    };
                    let _ = proxy.send(PreviewLoaded {
                        path,
                        target,
                        result,
                    });
                });
            });
        *self.preview_timer.borrow_mut() = Some(timer);
    }

    fn apply_preview_loaded(&self, message: &PreviewLoaded) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && state.history_target().as_ref() == Some(&message.target)
        };
        if !current {
            return;
        }
        match &message.result {
            Ok(data) => {
                let mut state = self.state.borrow_mut();
                state.preview = Some(data.preview.clone());
                state.preview_sel = 0;
                state.preview_loading = false;
                state.preview_diff_loading = false;
                state.diff = data.diff.clone();
                state.diff_label = data.file.clone().unwrap_or_default();
            }
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.preview = None;
                state.preview_sel = 0;
                state.preview_loading = false;
                state.preview_diff_loading = false;
                state.diff.clear();
                state.diff_label.clear();
                state.message(error.clone(), true);
            }
        }
        self.sync();
    }

    fn schedule_preview_diff(&self) {
        if let Some(timer) = self.preview_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        let target = {
            let state = self.state.borrow();
            state.selected_project().map(|project| {
                (
                    project.path.clone(),
                    state.history_target(),
                    state.preview_diff_file().map(|file| file.path.clone()),
                )
            })
        };
        let Some((path, Some(target), Some(file))) = target else {
            return;
        };
        if matches!(target, HistoryTarget::WorkingTree) {
            return;
        }
        self.state.borrow_mut().preview_diff_loading = true;
        let proxy = self.app.proxy();
        let timer = self.app.set_timeout(Duration::from_millis(60), move |_cx| {
            std::thread::spawn(move || {
                let result = build_preview_diff(&path, &target, &file);
                let _ = proxy.send(PreviewDiffLoaded {
                    path,
                    target,
                    file,
                    result,
                });
            });
        });
        *self.preview_timer.borrow_mut() = Some(timer);
    }

    fn apply_preview_diff(&self, message: &PreviewDiffLoaded) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && state.history_target().as_ref() == Some(&message.target)
                && state
                    .preview_diff_file()
                    .is_some_and(|file| file.path == message.file)
        };
        if !current {
            return;
        }
        let mut state = self.state.borrow_mut();
        state.preview_diff_loading = false;
        match &message.result {
            Ok(diff) => {
                state.diff = diff.clone();
                state.diff_label = message.file.clone();
            }
            Err(error) => {
                state.diff = error.clone();
                state.diff_label = message.file.clone();
                state.message(error.clone(), true);
            }
        }
        drop(state);
        self.sync();
    }

    fn load_commits(&self) {
        let commits = self
            .current_repo()
            .and_then(|repo| git::commits_limit(&repo, "HEAD", HISTORY_BATCH).ok())
            .unwrap_or_default();
        self.state.borrow_mut().commits = commits;
    }

    fn cancel_timers(&self) {
        if let Some(timer) = self.data_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.preview_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.ci_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.ci_poll_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.git_poll_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.fetch_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
    }

    /// Re-reads the selected repository's status once a second so commits, checkouts, and edits
    /// made in another terminal show up without waiting for the terminal to report focus.
    fn schedule_git_poll(&self) {
        if let Some(timer) = self.git_poll_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        let Some(path) = self.current_repo() else {
            return;
        };
        let proxy = self.app.proxy();
        let timer = self.app.set_timeout(GIT_POLL_INTERVAL, move |_cx| {
            std::thread::spawn(move || {
                let raw = git::status_raw(&path);
                let _ = proxy.send(GitPoll { path, raw });
            });
        });
        *self.git_poll_timer.borrow_mut() = Some(timer);
    }

    fn apply_git_poll(&self, poll: &GitPoll) {
        let mut changed = false;
        {
            let mut state = self.state.borrow_mut();
            let Some(index) = state.selected_project_index() else {
                return;
            };
            if state.projects[index].path != poll.path {
                return;
            }
            if let Ok(raw) = &poll.raw
                && *raw != state.projects[index].raw
            {
                state.projects[index].raw = raw.clone();
                changed = true;
            }
        }
        if changed {
            self.schedule_load(true);
        }
        self.schedule_git_poll();
    }

    fn schedule_ci_poll(&self, path: PathBuf, active: bool) {
        if let Some(timer) = self.ci_poll_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if !active {
            return;
        }
        let proxy = self.app.proxy();
        let timer = self.app.set_timeout(Duration::from_secs(15), move |_cx| {
            let _ = proxy.send(CiPoll { path });
        });
        *self.ci_poll_timer.borrow_mut() = Some(timer);
    }

    fn refresh_on_focus(&self) {
        if self.state.borrow().nav == Nav::Review {
            self.reload_review();
            return;
        }
        let Some(path) = self.current_repo() else {
            return;
        };
        self.schedule_load(true);
        self.schedule_ci(path);
        self.refresh_branch_commits();
    }

    fn refresh_branch_commits(&self) {
        let target = {
            let state = self.state.borrow();
            if state.branch_current() {
                return;
            }
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(branch) = state.selected_branch() else {
                return;
            };
            (project.path.clone(), branch.name.clone())
        };
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = git::commits_for(&target.0, &target.1);
            let _ = proxy.send(BranchCommitsLoaded {
                path: target.0,
                branch: target.1,
                result,
            });
        });
    }

    fn schedule_ci(&self, path: PathBuf) {
        if let Some(timer) = self.preview_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.ci_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.ci_poll_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        let proxy = self.app.proxy();
        let fetching = self.ci_fetching.clone();
        let timer = self.app.set_timeout(Duration::from_millis(20), move |_cx| {
            if !fetching.borrow_mut().insert(path.clone()) {
                return;
            }
            let path = path.clone();
            std::thread::spawn(move || {
                let result =
                    ci::Client::from_repo(&path).and_then(|client| client.recent_pipelines(100));
                let _ = proxy.send(CiLoaded { path, result });
            });
        });
        *self.ci_timer.borrow_mut() = Some(timer);
    }

    fn apply_ci(&self, message: &CiLoaded) {
        self.ci_fetching.borrow_mut().remove(&message.path);
        let selected = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        if selected.as_deref() != Some(message.path.as_path()) {
            return;
        }
        let mut state = self.state.borrow_mut();
        match &message.result {
            Ok(pipelines) => {
                self.ci_cache
                    .borrow_mut()
                    .insert(message.path.clone(), pipelines.clone());
                state.pipelines.clear();
                state.ci_error = None;
                for pipeline in pipelines {
                    state
                        .pipelines
                        .entry(pipeline.sha.clone())
                        .and_modify(|current| {
                            if pipeline.id > current.id {
                                *current = pipeline.clone();
                            }
                        })
                        .or_insert_with(|| pipeline.clone());
                }
            }
            Err(error) => state.ci_error = Some(error.clone()),
        }
        let active = message.result.is_ok()
            && state.pipelines.values().any(|pipeline| {
                matches!(
                    pipeline.status.as_str(),
                    "created" | "pending" | "running" | "preparing" | "waiting_for_resource"
                )
            });
        let selected = state
            .selected_project()
            .map(|project| project.path.clone())
            .as_deref()
            == Some(message.path.as_path());
        drop(state);
        self.sync();
        if selected {
            self.schedule_ci_poll(message.path.clone(), active);
        }
    }

    fn ci_log_focused(&self) -> bool {
        self.app
            .focused()
            .is_some_and(|focused| focused.is(&self.ui.ci_log))
    }

    fn open_ci_logs(&self) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            state
                .selected_pipeline()
                .map(|pipeline| (project.path.clone(), pipeline.id, pipeline.status.clone()))
        };
        let Some((path, pipeline_id, status)) = target else {
            self.report("no pipeline for the selected commit", true);
            return;
        };
        if status != "failed" {
            self.report(format!("pipeline is {status}"), false);
            return;
        }
        self.state.borrow_mut().message("loading CI jobs…", false);
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result =
                ci::Client::from_repo(&path).and_then(|client| client.job_list(pipeline_id));
            let _ = proxy.send(CiJobsLoaded {
                path,
                pipeline_id,
                result,
            });
        });
    }

    fn apply_ci_jobs(&self, message: &CiJobsLoaded) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && state
                    .selected_pipeline()
                    .is_some_and(|pipeline| pipeline.id == message.pipeline_id)
        };
        if !current {
            return;
        }
        let jobs = match &message.result {
            Ok(jobs) => jobs.clone(),
            Err(error) => {
                self.report(error.clone(), true);
                return;
            }
        };
        self.state.borrow_mut().ci_jobs = jobs.clone();
        let failed: Vec<ci::Job> = jobs
            .into_iter()
            .filter(|job| job.status == "failed")
            .collect();
        if failed.is_empty() {
            self.report("no failed jobs in this pipeline", false);
            return;
        }
        if failed.len() == 1 {
            self.fetch_ci_trace(message.path.clone(), message.pipeline_id, failed[0].clone());
            return;
        }
        let entries: Vec<PaletteEntry> = failed
            .into_iter()
            .map(|job| {
                PaletteEntry::new(
                    PaletteAction::CiLog(job.id),
                    format!("logs · {}", job.name),
                    job.stage,
                )
            })
            .collect();
        self.state.borrow_mut().palette = Some(Palette::new(PaletteContext::History, entries));
        self.sync();
        self.ui.palette_input.set_value("");
        self.ui.palette_input.focus();
        self.sync();
    }

    fn show_ci_log(&self, job_id: u64) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(pipeline) = state.selected_pipeline() else {
                return;
            };
            state
                .ci_jobs
                .iter()
                .find(|job| job.id == job_id)
                .map(|job| (project.path.clone(), pipeline.id, job.clone()))
        };
        let Some((path, pipeline_id, job)) = target else {
            self.report("unknown CI job", true);
            return;
        };
        self.fetch_ci_trace(path, pipeline_id, job);
    }

    fn fetch_ci_trace(&self, path: PathBuf, pipeline_id: u64, job: ci::Job) {
        self.state
            .borrow_mut()
            .message(format!("loading {}…", job.name), false);
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = ci::Client::from_repo(&path).and_then(|client| client.trace(job.id));
            let _ = proxy.send(CiTraceLoaded {
                path,
                pipeline_id,
                job,
                result,
            });
        });
    }

    fn apply_ci_trace(&self, message: &CiTraceLoaded) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && state
                    .selected_pipeline()
                    .is_some_and(|pipeline| pipeline.id == message.pipeline_id)
        };
        if !current {
            return;
        }
        match &message.result {
            Ok(trace) => {
                let text = String::from_utf8_lossy(trace).into_owned();
                let mut state = self.state.borrow_mut();
                state.ci_log = Some(crate::state::CiLogView {
                    job: message.job.name.clone(),
                    status: message.job.status.clone(),
                    text,
                });
                state.message = None;
            }
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.ci_log = None;
                state.message = Some(crate::state::Message {
                    text: error.clone(),
                    error: true,
                });
            }
        }
        self.sync();
        self.ui.ci_log.focus();
        self.sync();
    }

    fn close_ci_log(&self) {
        self.state.borrow_mut().ci_log = None;
        self.sync();
        self.ui.commits_view.focus();
        self.sync();
    }

    fn maybe_load_more_commits(&self) {
        let target = {
            let state = self.state.borrow();
            if state.nav != Nav::Projects {
                return;
            }
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(commit) = state.selected_commit() else {
                return;
            };
            let current = state.branch_current();
            let commits = state.history_commits();
            if commits.len() < if current { HISTORY_BATCH } else { 50 } {
                return;
            }
            let index = commits
                .iter()
                .position(|candidate| candidate.sha == commit.sha)
                .unwrap_or(0);
            if index + 10 < commits.len() {
                return;
            }
            let revision = if current {
                "HEAD".to_string()
            } else {
                state
                    .selected_branch()
                    .map(|branch| branch.name.clone())
                    .unwrap_or_else(|| "HEAD".to_string())
            };
            (project.path.clone(), revision, commits.len() + 40)
        };
        let (path, revision, limit) = target;
        if !self.loading_commits.borrow_mut().insert(path.clone()) {
            return;
        }
        self.state.borrow_mut().commits_loading_more = true;
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = git::commits_limit(&path, &revision, limit);
            let _ = proxy.send(MoreCommitsLoaded {
                path,
                revision,
                result,
            });
        });
    }

    fn apply_more_commits(&self, message: &MoreCommitsLoaded) {
        self.loading_commits.borrow_mut().remove(&message.path);
        self.state.borrow_mut().commits_loading_more = false;
        let selected = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        if selected.as_deref() != Some(message.path.as_path()) {
            return;
        }
        let Ok(commits) = &message.result else {
            return;
        };
        let mut state = self.state.borrow_mut();
        let current = state.branch_current();
        let revision_matches = if current {
            message.revision == "HEAD"
        } else {
            state
                .selected_branch()
                .is_some_and(|branch| branch.name == message.revision)
        };
        if !revision_matches {
            return;
        }
        if current {
            state.commits = commits.clone();
        } else {
            state.branch_commits = commits.clone();
        }
        state.clamp_history_sel();
        state.reveal_history();
        let stashes = state.stashes.clone();
        drop(state);
        if current {
            self.history_cache
                .borrow_mut()
                .insert(message.path.clone(), (commits.clone(), stashes));
        }
        self.sync();
        self.maybe_load_more_commits();
    }

    /// Reads the selected project (and file diff) off the UI thread after the selection settles.
    fn schedule_load(&self, project: bool) {
        if let Some(timer) = self.data_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        let target = {
            let state = self.state.borrow();
            let Some(selected) = state.selected_project() else {
                return;
            };
            let history = state.history_target();
            let file = if history == Some(HistoryTarget::WorkingTree) {
                state.selected_file().cloned()
            } else {
                None
            };
            (
                selected.path.clone(),
                file,
                project || state.loading,
                history,
            )
        };
        let (path, file, project, history) = target;
        if project {
            self.schedule_ci(path.clone());
        }
        let proxy = self.app.proxy();
        let timer = self.app.set_timeout(Duration::from_millis(40), move |_cx| {
            std::thread::spawn(move || {
                let (
                    status,
                    last_commit,
                    commits,
                    stashes,
                    branches,
                    remote_branches,
                    base,
                    diff,
                ) = std::thread::scope(|scope| {
                    let status = project.then(|| scope.spawn(|| git::status_raw(&path)));
                    let last_commit = project.then(|| scope.spawn(|| git::last_commit(&path)));
                    let commits = project.then(|| {
                        scope.spawn(|| {
                            git::commits_limit(&path, "HEAD", HISTORY_BATCH).unwrap_or_default()
                        })
                    });
                    let stashes =
                        project.then(|| scope.spawn(|| git::stashes(&path).unwrap_or_default()));
                    let branches =
                        project.then(|| scope.spawn(|| git::branches(&path).unwrap_or_default()));
                    let remote_branches = project
                        .then(|| scope.spawn(|| git::remote_branches(&path).unwrap_or_default()));
                    let base = project.then(|| scope.spawn(|| git::base_branch(&path)));
                    let diff = file
                        .as_ref()
                        .map(|file| scope.spawn(|| git::diff(&path, file)));
                    (
                        status.map(|handle| handle.join().expect("status")),
                        last_commit.map(|handle| handle.join().expect("last commit")),
                        commits.map(|handle| handle.join().expect("commits")),
                        stashes.map(|handle| handle.join().expect("stashes")),
                        branches.map(|handle| handle.join().expect("branches")),
                        remote_branches.map(|handle| handle.join().expect("remote branches")),
                        base.map(|handle| handle.join().expect("base")),
                        diff.map(|handle| handle.join().expect("diff")),
                    )
                });
                let key = file.as_ref().map(|file| (file.path.clone(), file.staged));
                let raw = status.and_then(Result::ok);
                let snapshot = raw
                    .as_deref()
                    .and_then(|raw| git::parse_snapshot(raw).ok());
                let _ = proxy.send(Loaded {
                    path,
                    snapshot,
                    raw,
                    last_commit,
                    commits,
                    stashes,
                    branches,
                    remote_branches,
                    base: base.flatten(),
                    file: key,
                    diff,
                    history,
                });
            });
        });
        *self.data_timer.borrow_mut() = Some(timer);
    }

    /// Fetch the selected project once it has been selected for two seconds.
    fn schedule_fetch(&self) {
        if let Some(timer) = self.fetch_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        let Some(path) = self.current_repo() else {
            return;
        };
        let proxy = self.app.proxy();
        let fetching = self.fetching.clone();
        let timer = self.app.set_timeout(Duration::from_secs(2), move |_cx| {
            if !fetching.borrow_mut().insert(path.clone()) {
                return;
            }
            std::thread::spawn(move || {
                let result = git::fetch(&path);
                let raw = git::status_raw(&path).ok();
                let snapshot = raw
                    .as_deref()
                    .and_then(|raw| git::parse_snapshot(raw).ok());
                let last_commit = git::last_commit(&path);
                let commits = git::commits_limit(&path, "HEAD", HISTORY_BATCH).ok();
                let remote_branches = git::remote_branches(&path).ok();
                let _ = proxy.send(Fetched {
                    path,
                    result,
                    snapshot,
                    raw,
                    last_commit,
                    commits,
                    remote_branches,
                });
            });
        });
        *self.fetch_timer.borrow_mut() = Some(timer);
    }

    fn apply_loaded(&self, loaded: &Loaded) {
        if let (Some(commits), Some(stashes)) = (&loaded.commits, &loaded.stashes) {
            self.history_cache
                .borrow_mut()
                .insert(loaded.path.clone(), (commits.clone(), stashes.clone()));
        }
        let mut reschedule = false;
        {
            let mut state = self.state.borrow_mut();
            let Some(index) = state
                .projects
                .iter()
                .position(|project| project.path == loaded.path)
            else {
                return;
            };
            if let Some(snapshot) = &loaded.snapshot {
                state.projects[index].snapshot = Some(snapshot.clone());
                state.projects[index].error = None;
            }
            if let Some(raw) = &loaded.raw {
                state.projects[index].raw = raw.clone();
            }
            if let Some(last_commit) = loaded.last_commit {
                state.projects[index].last_commit = last_commit;
            }
            if loaded.snapshot.is_some() || loaded.last_commit.is_some() {
                state.sort_projects();
            }
            let selected = state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(loaded.path.as_path());
            if selected {
                let keep = state
                    .selected_file()
                    .map(|file| (file.path.clone(), file.staged));
                if loaded.snapshot.is_some() {
                    state.load_files();
                    let had_file = keep.is_some();
                    let found = keep.as_ref().is_some_and(|(path, staged)| {
                        state
                            .files
                            .iter()
                            .any(|file| file.path == *path && file.staged == *staged)
                    });
                    if had_file && !found {
                        state.diff.clear();
                        state.diff_label.clear();
                    }
                    if let Some((path, staged)) = &keep {
                        state.select_change_entry(path, Some(*staged));
                    } else {
                        state.clamp_change_sel();
                    }
                }
                if let Some(commits) = &loaded.commits {
                    state.commits = commits.clone();
                    state.loading = false;
                }
                if let Some(stashes) = &loaded.stashes {
                    state.stashes = stashes.clone();
                }
                if let Some(branches) = &loaded.branches {
                    state.base_branch = loaded.base.clone();
                    let selected = state
                        .branches
                        .get(state.branch_sel)
                        .map(|branch| branch.name.clone());
                    state.branches = branches.clone();
                    state.branch_sel = selected
                        .and_then(|name| branches.iter().position(|branch| branch.name == name))
                        .or_else(|| branches.iter().position(|branch| branch.current))
                        .unwrap_or(0);
                }
                if let Some(remote_branches) = &loaded.remote_branches {
                    let selected = state
                        .remote_branches
                        .get(state.remote_branch_sel)
                        .map(|branch| branch.name.clone());
                    state.remote_branches = remote_branches.clone();
                    state.remote_branch_sel = selected
                        .and_then(|name| {
                            remote_branches
                                .iter()
                                .position(|branch| branch.name == name)
                        })
                        .unwrap_or(0);
                }
                state.clamp_history_sel();
                let current = state.history_target();
                if loaded.history.as_ref() == current.as_ref() {
                    match &current {
                        Some(HistoryTarget::WorkingTree) => {
                            let file_applies =
                                loaded.file.as_ref().is_some_and(|(path, staged)| {
                                    state.selected_file().map(|file| (&file.path, file.staged))
                                        == Some((path, *staged))
                                });
                            if file_applies
                                && let (Some((path, _)), Some(diff)) = (&loaded.file, &loaded.diff)
                            {
                                state.preview_diff_loading = false;
                                match diff {
                                    Ok(diff) => {
                                        state.diff = diff.clone();
                                        state.diff_label = path.clone();
                                    }
                                    Err(error) => {
                                        state.diff = error.clone();
                                        state.diff_label = path.clone();
                                        state.message(error.clone(), true);
                                    }
                                }
                            } else if state.selected_file().is_some() {
                                reschedule = true;
                            }
                        }
                        Some(HistoryTarget::Stash(_)) | Some(HistoryTarget::Commit(_)) => {}
                        None => {}
                    }
                } else {
                    reschedule = true;
                }
            }
        }
        self.sync();
        if reschedule {
            self.schedule_load(false);
        }
    }

    fn apply_fetched(&self, fetched: &Fetched) {
        self.fetching.borrow_mut().remove(&fetched.path);
        let selected = self.current_repo().as_deref() == Some(fetched.path.as_path());
        let keep = {
            let state = self.state.borrow();
            state
                .selected_file()
                .map(|file| (file.path.clone(), file.staged))
        };
        let mut diff_lost = false;
        let mut refresh_diff = false;
        {
            let mut state = self.state.borrow_mut();
            if let Some(index) = state
                .projects
                .iter()
                .position(|project| project.path == fetched.path)
            {
                if let Some(snapshot) = &fetched.snapshot {
                    state.projects[index].snapshot = Some(snapshot.clone());
                    state.projects[index].error = None;
                }
                if let Some(raw) = &fetched.raw {
                    state.projects[index].raw = raw.clone();
                }
                state.projects[index].last_commit = fetched.last_commit;
                state.sort_projects();
                if selected {
                    state.load_files();
                    if let Some((path, staged)) = &keep {
                        state.select_change_entry(path, Some(*staged));
                    } else {
                        state.clamp_change_sel();
                    }
                    let current = state
                        .selected_file()
                        .map(|file| (file.path.clone(), file.staged));
                    if keep != current {
                        state.diff.clear();
                        state.diff_label.clear();
                        diff_lost = true;
                    }
                    if let Some(commits) = &fetched.commits {
                        state.commits = commits.clone();
                        state.loading = false;
                    }
                    if let Some(remote_branches) = &fetched.remote_branches {
                        let selected = state
                            .remote_branches
                            .get(state.remote_branch_sel)
                            .map(|branch| branch.name.clone());
                        state.remote_branches = remote_branches.clone();
                        state.remote_branch_sel = selected
                            .and_then(|name| {
                                remote_branches
                                    .iter()
                                    .position(|branch| branch.name == name)
                            })
                            .unwrap_or(0);
                    }
                    state.clamp_history_sel();
                    refresh_diff = state.working_tree_selected() && state.selected_file().is_some();
                }
            }
        }
        if selected {
            let (message, error) = match &fetched.result {
                Ok(message) => (message.clone(), false),
                Err(error) => (error.clone(), true),
            };
            self.state.borrow_mut().message(message, error);
        }
        self.sync();
        if diff_lost || refresh_diff {
            self.schedule_load(false);
        }
        if selected {
            self.schedule_ci(fetched.path.clone());
        }
    }

    fn set_filter(&self, filter: String) {
        if self.state.borrow().nav == Nav::Review {
            {
                let mut state = self.state.borrow_mut();
                state.filter = filter;
                let query = state.filter.clone();
                if let Some(review) = state.review.as_mut() {
                    review.apply_filter(&query);
                }
            }
            self.load_review_diff();
            self.sync();
            return;
        }
        let before = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        {
            let mut state = self.state.borrow_mut();
            state.filter = filter;
            state.apply_filter();
        }
        let after = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        if before != after {
            {
                let mut state = self.state.borrow_mut();
                state.load_files();
                state.diff.clear();
                state.diff_label.clear();
                state.commits.clear();
                state.pipelines.clear();
                state.ci_error = None;
                state.ci_log = None;
                state.ci_jobs.clear();
                state.preview = None;
                state.preview_sel = 0;
                state.preview_loading = false;
                state.preview_diff_loading = false;
                state.history_sel = 0;
                state.history_offset = 0;
                state.commits_loading_more = false;
                state.loading = after.is_some();
            }
            self.sync();
            if after.is_some() {
                self.schedule_load(true);
                self.schedule_fetch();
                self.schedule_git_poll();
            } else {
                self.cancel_timers();
            }
        } else {
            self.sync();
        }
    }

    fn activate_nav(self: &Rc<Self>) {
        let nav = self.state.borrow().nav;
        match nav {
            Nav::Projects => {
                if self.branches_focused() {
                    self.checkout_selected();
                } else {
                    self.launch();
                }
            }
            Nav::Review => {
                self.ui.diff.code_views().0.focus();
                self.sync();
            }
        }
    }

    fn launch(&self) {
        self.run_session(SessionAction::Start);
    }

    fn stop_session(&self) {
        self.run_session(SessionAction::Stop);
    }

    fn run_session(&self, action: SessionAction) {
        let Some(path) = self.current_repo() else {
            return;
        };
        if !self.launching.borrow_mut().insert(path.clone()) {
            self.state
                .borrow_mut()
                .message(format!("session already {}…", action.starting()), false);
            self.sync();
            return;
        }
        let script = match std::env::var(action.env()) {
            Ok(script) => script,
            Err(_) => {
                self.launching.borrow_mut().remove(&path);
                self.state
                    .borrow_mut()
                    .message(format!("{} is not set", action.env()), true);
                self.sync();
                return;
            }
        };
        self.state
            .borrow_mut()
            .message(format!("{} session…", action.starting()), false);
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = match std::process::Command::new(&script).arg(&path).output() {
                Ok(output) if output.status.success() => {
                    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if text.is_empty() {
                        Ok(format!("session {} · {}", action.started(), path.display()))
                    } else {
                        Ok(text)
                    }
                }
                Ok(output) => {
                    let text = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    if text.is_empty() {
                        Err(format!("session command failed: {}", output.status))
                    } else {
                        Err(text)
                    }
                }
                Err(error) => Err(format!("{} session: {error}", action.verb())),
            };
            let _ = proxy.send(SessionResult { path, result });
        });
    }

    fn apply_session(&self, message: &SessionResult) {
        self.launching.borrow_mut().remove(&message.path);
        let (text, error) = match &message.result {
            Ok(text) => (text.clone(), false),
            Err(text) => (text.clone(), true),
        };
        self.state.borrow_mut().message(text, error);
        self.sync();
    }

    fn open_commit(&self, amend: bool) {
        if self.current_repo().is_none() {
            return;
        }
        self.state.borrow_mut().prompt = Some(Prompt::Commit { amend });
        self.ui.commit.set_value("");
        self.sync();
        self.ui.commit.focus();
    }

    fn open_new_branch(&self) {
        if self.current_repo().is_none() {
            return;
        }
        self.state.borrow_mut().prompt = Some(Prompt::NewBranch);
        self.ui.commit.set_value("");
        self.sync();
        self.ui.commit.focus();
    }

    fn open_command(&self) {
        if self.current_repo().is_none() {
            return;
        }
        self.state.borrow_mut().prompt = Some(Prompt::Command);
        self.ui.command.set_value("");
        self.sync();
        self.ui.command.focus();
    }

    fn open_squash_commit(&self, repo: PathBuf, branch: String, base: String, default: String) {
        self.state.borrow_mut().prompt = Some(Prompt::SquashCommit);
        self.ui.commit.set_value(&default);
        self.sync();
        self.ui.commit.focus();
        if self.app.is_headless() {
            return;
        }
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let text = ai_squash_message(&repo, &branch, &base);
            let _ = proxy.send(AiCommitSuggestion {
                path: repo,
                default,
                text,
            });
        });
    }

    fn apply_ai_suggestion(&self, message: &AiCommitSuggestion) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && matches!(state.prompt, Some(Prompt::SquashCommit))
        };
        if !current || self.ui.commit.value() != message.default {
            return;
        }
        if let Some(text) = &message.text {
            self.ui.commit.set_value(text);
            self.sync();
        }
    }

    fn close_prompt(&self) {
        self.state.borrow_mut().prompt = None;
        self.sync();
        self.ui.files.focus();
        self.sync();
    }

    fn run_command(self: &Rc<Self>, text: &str) {
        if !matches!(self.state.borrow().prompt, Some(Prompt::Command)) {
            return;
        }
        let command = text.trim().to_string();
        if command.is_empty() {
            self.close_prompt();
            return;
        }
        let Some(repo) = self.current_repo() else {
            self.close_prompt();
            return;
        };
        self.close_prompt();
        self.suspend(move |controller| {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".to_string());
            let status = Command::new(shell)
                .arg("-c")
                .arg(&command)
                .current_dir(&repo)
                .status();
            let (text, error) = match status {
                Ok(status) if status.success() => ("command finished".to_string(), false),
                Ok(status) => (format!("command failed: {status}"), true),
                Err(error) => (format!("command failed: {error}"), true),
            };
            controller.state.borrow_mut().message(text, error);
            controller.refresh_path(&repo, None);
        });
    }

    fn submit_prompt(self: &Rc<Self>, text: &str) {
        let prompt = self.state.borrow().prompt;
        match prompt {
            Some(Prompt::Commit { .. } | Prompt::SquashCommit) => self.commit(text),
            Some(Prompt::NewBranch) => self.create_branch(text),
            Some(Prompt::Command) | None => {}
        }
    }

    fn commit(self: &Rc<Self>, text: &str) {
        let prompt = self.state.borrow().prompt;
        let Some(prompt) = prompt else { return };
        let amend = matches!(prompt, Prompt::Commit { amend: true });
        let message = text.trim().to_string();
        if !amend && message.is_empty() {
            self.close_prompt();
            return;
        }
        let Some(repo) = self.current_repo() else {
            self.close_prompt();
            return;
        };
        self.close_prompt();
        self.suspend(move |controller| {
            match git::commit(&repo, &message, amend) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.refresh_path(&repo, None);
        });
    }

    fn toggle_stage(&self) {
        if self.state.borrow().preview_active() {
            return;
        }
        let Some(repo) = self.current_repo() else {
            return;
        };
        enum Target {
            File(git::FileRow),
            Dir { paths: Vec<String>, staged: bool },
            None,
        }
        let target = {
            let state = self.state.borrow();
            match state.change_nodes().get(state.file_sel) {
                Some(crate::state::PathNode::File { row, .. }) => {
                    Target::File(state.files[*row].clone())
                }
                Some(crate::state::PathNode::Dir { rows, .. }) => Target::Dir {
                    paths: rows
                        .iter()
                        .map(|row| state.files[*row].path.clone())
                        .collect(),
                    staged: rows.iter().all(|row| state.files[*row].staged),
                },
                _ => Target::None,
            }
        };
        match target {
            Target::File(file) => match git::toggle_stage(&repo, &file) {
                Ok(()) => self.refresh_current(Some(file.path)),
                Err(error) => self.report(error, true),
            },
            Target::Dir { paths, staged } => match git::stage_paths(&repo, &paths, !staged) {
                Ok(()) => self.refresh_current(None),
                Err(error) => self.report(error, true),
            },
            Target::None => {}
        }
    }

    fn ask_discard(&self) {
        if self.state.borrow().preview_active() {
            return;
        }
        let row = {
            let state = self.state.borrow();
            match state.change_nodes().get(state.file_sel) {
                Some(crate::state::PathNode::File { row, .. }) => Some(*row),
                _ => None,
            }
        };
        let Some(row) = row else {
            return;
        };
        self.state.borrow_mut().confirm = Some(Confirm::Discard(row));
        self.sync();
    }

    fn discard(&self, index: usize) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(file) = state.files.get(index) else {
                return;
            };
            (project.path.clone(), file.clone())
        };
        match git::discard(&target.0, &target.1) {
            Ok(()) => {
                self.state
                    .borrow_mut()
                    .message(format!("discarded {}", target.1.path), false);
                self.refresh_current(Some(target.1.path.clone()));
            }
            Err(error) => self.report(error, true),
        }
    }

    fn select_branch_tab(&self, index: usize) {
        let tab = BranchTab::from_index(index);
        let mut state = self.state.borrow_mut();
        if state.branch_tab == tab {
            return;
        }
        state.branch_tab = tab;
        let index = state.branch_index();
        drop(state);
        self.select_branch(index);
    }

    fn select_branch(&self, index: usize) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            state
                .active_branches()
                .get(index)
                .map(|branch| (project.path.clone(), branch.name.clone(), branch.current))
        };
        {
            let mut state = self.state.borrow_mut();
            state.set_branch_index(index);
            state.history_sel = 0;
            state.history_offset = 0;
            state.ci_log = None;
            state.ci_jobs.clear();
            state.preview = None;
            state.preview_loading = false;
            state.preview_diff_loading = false;
            state.branch_commits.clear();
            state.branch_loading = target.as_ref().is_some_and(|(_, _, current)| !current);
        }
        self.state.borrow_mut().clamp_history_sel();
        self.sync();
        let Some((path, branch, current)) = target else {
            return;
        };
        if current {
            self.schedule_preview();
            return;
        }
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = git::commits_for(&path, &branch);
            let _ = proxy.send(BranchCommitsLoaded {
                path,
                branch,
                result,
            });
        });
    }

    fn apply_branch_commits(&self, message: &BranchCommitsLoaded) {
        let current = {
            let state = self.state.borrow();
            state
                .selected_project()
                .map(|project| project.path.clone())
                .as_deref()
                == Some(message.path.as_path())
                && !state.branch_current()
                && state
                    .selected_branch()
                    .is_some_and(|branch| branch.name == message.branch)
        };
        if !current {
            return;
        }
        match &message.result {
            Ok(commits) => {
                let mut state = self.state.borrow_mut();
                let selected = state.selected_commit().map(|commit| commit.sha.clone());
                state.branch_commits = commits.clone();
                if let Some(selected) = selected
                    && let Some(index) = state
                        .branch_commits
                        .iter()
                        .position(|commit| commit.sha == selected)
                {
                    state.history_sel = index;
                }
                state.branch_loading = false;
                state.clamp_history_sel();
                state.reveal_history();
            }
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.branch_loading = false;
                state.message(error.clone(), true);
            }
        }
        self.sync();
        self.schedule_preview();
    }

    fn start_review(&self) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        let head = {
            let state = self.state.borrow();
            state.selected_branch().map(|branch| branch.name.clone())
        };
        let Some(head) = head else {
            return;
        };
        let base = {
            let state = self.state.borrow();
            state
                .base_branch
                .clone()
                .or_else(|| git::default_branch(&repo))
        };
        let Some(base) = base else {
            self.report("no default branch (main or develop)", true);
            return;
        };
        let summary = match git::review_summary(&repo, &base, &head) {
            Ok(summary) => summary,
            Err(error) => {
                self.report(error, true);
                return;
            }
        };
        match git::review_files(&repo, &base, &head) {
            Ok(files) => {
                let mut state = self.state.borrow_mut();
                state.filter.clear();
                let mut review = crate::state::Review {
                    base,
                    head,
                    files,
                    visible: Vec::new(),
                    selected: 0,
                    diff: String::new(),
                    diff_label: String::new(),
                    authors: summary.authors,
                    additions: summary.additions,
                    deletions: summary.deletions,
                };
                review.apply_filter("");
                state.review = Some(review);
                state.nav = Nav::Review;
            }
            Err(error) => {
                self.report(error, true);
                return;
            }
        }
        self.ui.filter.set_value("");
        self.load_review_diff();
        self.sync();
        self.ui.filter.focus();
        self.sync();
    }

    fn reload_review(&self) {
        let (repo, base, head) = {
            let state = self.state.borrow();
            let Some(review) = state.review.as_ref() else {
                return;
            };
            let Some(project) = state.selected_project() else {
                return;
            };
            (
                project.path.clone(),
                review.base.clone(),
                review.head.clone(),
            )
        };
        let summary = match git::review_summary(&repo, &base, &head) {
            Ok(summary) => summary,
            Err(error) => {
                self.report(error, true);
                return;
            }
        };
        match git::review_files(&repo, &base, &head) {
            Ok(files) => {
                let mut state = self.state.borrow_mut();
                let filter = state.filter.clone();
                let selected = state
                    .review
                    .as_ref()
                    .and_then(|review| review.selected_file().map(|file| file.path.clone()));
                if let Some(review) = state.review.as_mut() {
                    review.files = files;
                    review.authors = summary.authors;
                    review.additions = summary.additions;
                    review.deletions = summary.deletions;
                    review.apply_filter(&filter);
                    if let Some(path) = selected {
                        review.select_file(&path);
                    }
                }
            }
            Err(error) => {
                self.report(error, true);
                return;
            }
        }
        self.load_review_diff();
        self.sync();
    }

    fn exit_review(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.review = None;
            state.nav = Nav::Projects;
            state.filter.clear();
        }
        self.ui.filter.set_value("");
        self.sync();
        self.ui.branches.focus();
        self.sync();
    }

    fn select_review(&self, index: usize) {
        {
            let mut state = self.state.borrow_mut();
            let Some(review) = state.review.as_mut() else {
                return;
            };
            if index >= review.nodes().len() {
                return;
            }
            review.selected = index;
        }
        self.load_review_diff();
        self.sync();
    }

    fn load_review_diff(&self) {
        let target = {
            let state = self.state.borrow();
            state.review.as_ref().and_then(|review| {
                review
                    .selected_file()
                    .map(|file| (review.base.clone(), review.head.clone(), file.path.clone()))
            })
        };
        let Some((base, head, path)) = target else {
            return;
        };
        let Some(repo) = self.current_repo() else {
            return;
        };
        match git::review_diff(&repo, &base, &head, &path) {
            Ok(diff) => {
                let mut state = self.state.borrow_mut();
                if let Some(review) = state.review.as_mut() {
                    review.diff = diff;
                    review.diff_label = path;
                }
            }
            Err(error) => self.report(error, true),
        }
    }

    fn close_nav(&self) {
        self.state.borrow_mut().nav = Nav::Projects;
        self.sync();
        self.ui.filter.focus();
        self.sync();
    }

    fn mark_base(&self) {
        let target = {
            let state = self.state.borrow();
            if state.branch_tab != BranchTab::Local {
                return;
            }
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(branch) = state.selected_branch() else {
                return;
            };
            (project.path.clone(), branch.name.clone())
        };
        match git::set_base_branch(&target.0, &target.1) {
            Ok(()) => {
                self.state.borrow_mut().base_branch = Some(target.1.clone());
                self.state
                    .borrow_mut()
                    .message(format!("base is {}", target.1), false);
            }
            Err(error) => self.report(error, true),
        }
        self.sync();
    }

    fn merge_selected(self: &Rc<Self>) {
        let target = {
            let state = self.state.borrow();
            if state.branch_tab != BranchTab::Local {
                return;
            }
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(branch) = state.selected_branch() else {
                return;
            };
            let current = state
                .branches
                .iter()
                .find(|branch| branch.current)
                .map(|branch| branch.name.clone())
                .unwrap_or_default();
            let base = state.base_branch.clone().unwrap_or_else(|| current.clone());
            if branch.name == base {
                drop(state);
                self.report("select another branch to merge", false);
                return;
            }
            (project.path.clone(), branch.name.clone(), current, base)
        };
        let (repo, branch, current, base) = target;
        self.suspend(move |controller| {
            if current != base
                && let Err(error) = git::checkout(&repo, &base)
            {
                controller.state.borrow_mut().message(error, true);
                controller.sync();
                return;
            }
            let merged = git::merge_squash(&repo, &branch);
            if let Ok(branches) = git::branches(&repo) {
                let selected = branches
                    .iter()
                    .position(|branch| branch.current)
                    .unwrap_or(0);
                let mut state = controller.state.borrow_mut();
                state.branches = branches;
                state.branch_sel = selected;
                state.branch_commits.clear();
                state.history_sel = 0;
                state.history_offset = 0;
            }
            match merged {
                Ok(summary) => {
                    controller
                        .state
                        .borrow_mut()
                        .message(format!("{summary} into {base}"), false);
                    controller.refresh_path(&repo, None);
                    let default = format!("merge {branch} into {base}");
                    controller.open_squash_commit(repo, branch, base, default);
                }
                Err(error) => {
                    controller.state.borrow_mut().message(error, true);
                    controller.refresh_path(&repo, None);
                    controller.sync();
                }
            }
        });
    }

    fn create_branch(self: &Rc<Self>, name: &str) {
        if !matches!(self.state.borrow().prompt, Some(Prompt::NewBranch)) {
            return;
        }
        let name = name.trim().to_string();
        self.state.borrow_mut().prompt = None;
        if name.is_empty() {
            self.sync();
            self.ui.branches.focus();
            self.sync();
            return;
        }
        let Some(repo) = self.current_repo() else {
            self.sync();
            return;
        };
        self.state
            .borrow_mut()
            .message(format!("creating {name}…"), false);
        self.sync();
        self.suspend(move |controller| {
            let result = git::create_branch(&repo, &name);
            let branches = git::branches(&repo);
            match result {
                Ok(summary) => {
                    let branches = match branches {
                        Ok(branches) => branches,
                        Err(error) => {
                            controller.state.borrow_mut().message(error, true);
                            controller.sync();
                            return;
                        }
                    };
                    {
                        let mut state = controller.state.borrow_mut();
                        state.branch_tab = BranchTab::Local;
                        state.branch_sel =
                            branches.iter().position(|branch| branch.name == name).unwrap_or(0);
                        state.branches = branches;
                        state.branch_commits.clear();
                        state.branch_loading = false;
                        state.history_sel = 0;
                        state.history_offset = 0;
                        state.message(summary, false);
                    }
                    controller.refresh_path(&repo, None);
                    controller.ui.branches.focus();
                    controller.sync();
                }
                Err(error) => {
                    controller.state.borrow_mut().message(error, true);
                    controller.sync();
                }
            }
        });
    }

    fn ask_delete_branch(&self) {
        let branch = {
            let state = self.state.borrow();
            if state.branch_tab != BranchTab::Local {
                return;
            }
            let Some(branch) = state.selected_branch() else {
                return;
            };
            if branch.current {
                return;
            }
            branch.name.clone()
        };
        self.state.borrow_mut().confirm = Some(Confirm::DeleteBranch(branch));
        self.sync();
    }

    fn delete_branch(self: &Rc<Self>, branch: String) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        self.state
            .borrow_mut()
            .message(format!("deleting {branch}…"), false);
        self.sync();
        self.suspend(move |controller| {
            let result = git::delete_branch(&repo, &branch);
            let branches = git::branches(&repo);
            match result {
                Ok(summary) => {
                    let clear_base =
                        controller.state.borrow().base_branch.as_deref() == Some(&branch);
                    if clear_base {
                        let _ = git::clear_base_branch(&repo);
                    }
                    {
                        let mut state = controller.state.borrow_mut();
                        state.message(summary, false);
                        if clear_base {
                            state.base_branch = None;
                        }
                        if let Ok(branches) = branches {
                            state.branches = branches;
                            state.branch_sel =
                                state.branch_sel.min(state.branches.len().saturating_sub(1));
                            state.branch_commits.clear();
                            state.branch_loading = false;
                            state.history_sel = 0;
                            state.history_offset = 0;
                        }
                    }
                    controller.refresh_branch_commits();
                }
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.refresh_path(&repo, None);
        });
    }

    fn checkout_selected(self: &Rc<Self>) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(branch) = state.selected_branch() else {
                return;
            };
            if branch.current {
                return;
            }
            (
                project.path.clone(),
                branch.name.clone(),
                state.branch_tab == BranchTab::Remote,
            )
        };
        self.state
            .borrow_mut()
            .message(format!("checking out {}…", target.1), false);
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = if target.2 {
                git::checkout_remote(&target.0, &target.1)
            } else {
                git::checkout(&target.0, &target.1)
            };
            let snapshot = git::snapshot(&target.0).ok();
            let last_commit = git::last_commit(&target.0);
            let commits = git::commits_limit(&target.0, "HEAD", HISTORY_BATCH).unwrap_or_default();
            let branches = git::branches(&target.0).unwrap_or_default();
            let base = git::base_branch(&target.0);
            let _ = proxy.send(CheckoutResult {
                path: target.0,
                result,
                snapshot,
                last_commit,
                commits,
                branches,
                base,
            });
        });
    }

    fn apply_checkout(&self, message: &CheckoutResult) {
        let selected = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        if selected.as_deref() != Some(message.path.as_path()) {
            return;
        }
        if let Err(error) = &message.result {
            let mut state = self.state.borrow_mut();
            state.message(error.clone(), true);
            drop(state);
            self.sync();
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            if let Some(index) = state
                .projects
                .iter()
                .position(|project| project.path == message.path)
            {
                if let Some(snapshot) = &message.snapshot {
                    state.projects[index].snapshot = Some(snapshot.clone());
                    state.projects[index].error = None;
                }
                state.projects[index].last_commit = message.last_commit;
            }
            state.sort_projects();
            state.commits = message.commits.clone();
            state.branches = message.branches.clone();
            state.base_branch = message.base.clone();
            state.branch_tab = BranchTab::Local;
            state.branch_sel = message
                .branches
                .iter()
                .position(|branch| branch.current)
                .unwrap_or(0);
            state.branch_commits.clear();
            state.branch_loading = false;
            state.history_sel = 0;
            state.history_offset = 0;
            state.preview = None;
            state.preview_sel = 0;
            state.preview_loading = false;
            state.preview_diff_loading = false;
            state.load_files();
            state.file_sel = 0;
            state.diff.clear();
            state.diff_label.clear();
            if let Ok(summary) = &message.result {
                state.message(summary.clone(), false);
            }
            let cached = (message.commits.clone(), state.stashes.clone());
            drop(state);
            self.history_cache
                .borrow_mut()
                .insert(message.path.clone(), cached);
        }
        self.sync();
        self.schedule_load(false);
    }

    fn stash_push(self: &Rc<Self>) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        self.suspend(move |controller| {
            match git::stash_push(&repo) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.refresh_path(&repo, None);
        });
    }

    fn stash_pop(self: &Rc<Self>, index: usize) {
        let (reference, repo) = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(stash) = state.stashes.get(index) else {
                return;
            };
            (stash.reference.clone(), project.path.clone())
        };
        self.suspend(move |controller| {
            match git::stash_pop(&repo, &reference) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.refresh_path(&repo, None);
        });
    }

    fn stash_apply(self: &Rc<Self>, index: usize) {
        let (reference, repo) = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(stash) = state.stashes.get(index) else {
                return;
            };
            (stash.reference.clone(), project.path.clone())
        };
        self.suspend(move |controller| {
            match git::stash_apply(&repo, &reference) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.refresh_path(&repo, None);
        });
    }

    fn ask_drop_stash(&self, index: usize) {
        if self.state.borrow().stashes.get(index).is_none() {
            return;
        }
        self.state.borrow_mut().confirm = Some(Confirm::DropStash(index));
        self.sync();
    }

    fn drop_stash(self: &Rc<Self>, index: usize) {
        let (reference, repo) = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(stash) = state.stashes.get(index) else {
                return;
            };
            (stash.reference.clone(), project.path.clone())
        };
        self.suspend(move |controller| {
            match git::stash_drop(&repo, &reference) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.load_stashes(&repo);
            controller.load_diff();
            controller.sync();
        });
    }

    fn load_stashes(&self, repo: &Path) {
        match git::stashes(repo) {
            Ok(stashes) => {
                let mut state = self.state.borrow_mut();
                state.stashes = stashes;
                state.clamp_history_sel();
            }
            Err(error) => self.state.borrow_mut().message(error, true),
        }
    }

    fn run_project_action(
        &self,
        action: impl Fn(&Path) -> Result<String, String> + Send + 'static,
        label: &str,
    ) {
        let Some(path) = self.current_repo() else {
            return;
        };
        if !self.fetching.borrow_mut().insert(path.clone()) {
            self.state
                .borrow_mut()
                .message(format!("{label} already running…"), false);
            self.sync();
            return;
        }
        self.state.borrow_mut().message(format!("{label}…"), false);
        self.sync();
        let proxy = self.app.proxy();
        std::thread::spawn(move || {
            let result = action(&path);
            let raw = git::status_raw(&path).ok();
            let snapshot = raw
                .as_deref()
                .and_then(|raw| git::parse_snapshot(raw).ok());
            let last_commit = git::last_commit(&path);
            let commits = git::commits_limit(&path, "HEAD", HISTORY_BATCH).ok();
            let remote_branches = git::remote_branches(&path).ok();
            let _ = proxy.send(Fetched {
                path,
                result,
                snapshot,
                raw,
                last_commit,
                commits,
                remote_branches,
            });
        });
    }

    /// Pushes the branch selected in the branches panel, or the checked-out branch
    /// when no other local branch is selected.
    fn push_selected(&self) {
        let branch = {
            let state = self.state.borrow();
            match state.branch_tab {
                BranchTab::Local => state
                    .selected_branch()
                    .filter(|branch| !branch.current)
                    .map(|branch| branch.name.clone()),
                BranchTab::Remote => None,
            }
        };
        self.run_project_action(move |repo| git::push(repo, branch.as_deref()), "push");
    }

    fn refresh_current(&self, keep: Option<String>) {
        let Some(path) = self.current_repo() else {
            return;
        };
        self.refresh_path(&path, keep);
    }

    /// Refreshes one repository, whether or not it is still the selected one.
    fn refresh_path(&self, path: &Path, keep: Option<String>) {
        let Some(index) = self
            .state
            .borrow()
            .projects
            .iter()
            .position(|project| project.path == path)
        else {
            return;
        };
        let last_commit = git::last_commit(path);
        match git::status_raw(path).and_then(|raw| Ok((git::parse_snapshot(&raw)?, raw))) {
            Ok((snapshot, raw)) => {
                let mut state = self.state.borrow_mut();
                state.projects[index].snapshot = Some(snapshot);
                state.projects[index].raw = raw;
                state.projects[index].error = None;
            }
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.projects[index].error = Some(error.clone());
                state.message(error, true);
            }
        }
        {
            let mut state = self.state.borrow_mut();
            state.projects[index].last_commit = last_commit;
            state.sort_projects();
        }
        let selected = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        if selected.as_deref() != Some(path) {
            self.sync();
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.load_files();
            if let Some(path) = keep {
                state.select_change_path(&path);
            } else {
                state.clamp_change_sel();
            }
            state.diff.clear();
            state.diff_label.clear();
        }
        self.load_diff();
        self.load_commits();
        self.load_stashes(path);
        self.state.borrow_mut().clamp_history_sel();
        self.state.borrow_mut().loading = false;
        self.sync();
    }

    fn scan_async(&self) {
        let root = self.state.borrow().root.clone();
        {
            let mut state = self.state.borrow_mut();
            if state.scanning {
                return;
            }
            state.scanning = true;
        }
        self.sync();
        let proxy = self.app.proxy();
        let cache_root = root.clone();
        std::thread::spawn(move || {
            let projects = state::scan(&root);
            crate::cache::save(&cache_root, &projects);
            let _ = proxy.send(ScanResult(projects));
        });
    }

    fn apply_scan(&self, projects: &[Project]) {
        let selected = self
            .state
            .borrow()
            .selected_project()
            .map(|project| project.path.clone());
        let keep = {
            let state = self.state.borrow();
            state
                .selected_file()
                .map(|file| (file.path.clone(), file.staged))
        };
        {
            let mut state = self.state.borrow_mut();
            state.replace_projects(projects.to_vec(), selected.clone());
            state.scanning = false;
            let same = state.selected_project().map(|project| &project.path) == selected.as_ref();
            state.load_files();
            if same {
                let had_file = keep.is_some();
                let found = keep.as_ref().is_some_and(|(path, staged)| {
                    state
                        .files
                        .iter()
                        .any(|file| file.path == *path && file.staged == *staged)
                });
                if had_file && !found {
                    state.diff.clear();
                    state.diff_label.clear();
                }
                if let Some((path, staged)) = keep {
                    state.select_change_entry(&path, Some(staged));
                } else {
                    state.clamp_change_sel();
                }
            } else {
                state.clamp_change_sel();
                state.diff.clear();
                state.diff_label.clear();
                state.commits.clear();
                state.pipelines.clear();
                state.ci_error = None;
                state.ci_log = None;
                state.ci_jobs.clear();
                state.preview = None;
                state.preview_sel = 0;
                state.preview_loading = false;
                state.preview_diff_loading = false;
                state.history_sel = 0;
                state.history_offset = 0;
                state.commits_loading_more = false;
            }
            state.clamp_history_sel();
            state.loading = state.selected_project().is_some();
        }
        let has_selection = self.state.borrow().selected_project().is_some();
        self.sync();
        if has_selection {
            self.schedule_load(true);
            self.schedule_fetch();
            self.schedule_git_poll();
        } else {
            self.cancel_timers();
        }
    }

    /// Loads once on the calling thread. The real app scans on a thread instead.
    pub fn load_blocking(&self) {
        let root = self.state.borrow().root.clone();
        self.apply_scan(&state::scan(&root));
        self.cancel_timers();
        self.load_diff();
        self.load_commits();
        if let Some(path) = self.current_repo() {
            self.load_stashes(&path);
            if let Ok(branches) = git::branches(&path) {
                let selected = branches
                    .iter()
                    .position(|branch| branch.current)
                    .unwrap_or(0);
                let mut state = self.state.borrow_mut();
                state.branches = branches;
                state.branch_sel = selected;
                state.remote_branches = git::remote_branches(&path).unwrap_or_default();
                state.base_branch = git::base_branch(&path);
            }
        }
        self.state.borrow_mut().clamp_history_sel();
        self.state.borrow_mut().loading = false;
        self.sync();
        self.schedule_git_poll();
        self.ui.filter.focus();
        self.sync();
    }

    pub fn start(&self) {
        self.ui.projects.focusable(false);
        self.ui.filter.focus();
        self.sync();
        let loading = self.state.borrow().selected_project().is_some();
        self.state.borrow_mut().loading = loading;
        self.sync();
        self.schedule_load(true);
        self.schedule_fetch();
        self.schedule_git_poll();
        self.scan_async();
    }

    fn handle_key(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        if self.state.borrow().palette.is_some() {
            if key.matches("esc") {
                self.close_palette();
            }
            return;
        }

        if self.state.borrow().prompt.is_some() {
            if key.matches("esc") {
                self.close_prompt();
            }
            return;
        }

        if self.ci_log_focused() {
            if key.matches("esc") {
                self.close_ci_log();
                cx.stop_propagation();
            }
            return;
        }

        if key.matches("l") && self.history_focused() {
            self.open_ci_logs();
            cx.stop_propagation();
            return;
        }

        if self.state.borrow().nav == Nav::Projects
            && !self.branches_focused()
            && (key.matches("enter") || key.matches("linefeed"))
        {
            self.launch();
            cx.stop_propagation();
            return;
        }

        if key.matches("ctrl+k") {
            self.open_palette();
            return;
        }

        if key.matches("q") {
            cx.quit();
            return;
        }
        if key.matches("r") {
            if self.state.borrow().nav == Nav::Review {
                self.reload_review();
            } else {
                self.scan_async();
            }
            return;
        }
        if key.matches("/") {
            self.focus_filter();
            return;
        }
        if key.code == KeyCode::Char(':') {
            self.open_palette();
            return;
        }

        let nav = self.state.borrow().nav;
        match nav {
            Nav::Projects => {
                if key.matches("space") {
                    if self.branches_focused() {
                        self.checkout_selected();
                    } else {
                        self.toggle_stage();
                    }
                } else if self.branches_focused() && (key.matches("]") || key.matches("right")) {
                    self.ui.branch_tabs.perform(TabSelectAction::MoveRight);
                } else if self.branches_focused() && (key.matches("[") || key.matches("left")) {
                    self.ui.branch_tabs.perform(TabSelectAction::MoveLeft);
                } else if self.branches_focused() && key.matches("b") {
                    self.open_new_branch();
                } else if self.branches_focused() && key.matches("D") {
                    self.ask_delete_branch();
                } else if key.matches("d") {
                    self.ask_discard();
                } else if key.matches("c") {
                    self.open_commit(false);
                } else if key.matches("C") {
                    self.open_commit(true);
                } else if key.code == KeyCode::Char('!') {
                    self.open_command();
                } else if key.matches("ctrl+v") {
                    self.start_review();
                } else if key.matches("ctrl+m") && self.branches_focused() {
                    self.merge_selected();
                } else if key.matches("ctrl+space") && self.branches_focused() {
                    self.mark_base();
                } else if key.matches("S") {
                    self.stash_push();
                } else if key.matches("f") {
                    self.run_project_action(git::fetch, "fetch");
                } else if key.matches("p") {
                    self.run_project_action(git::pull, "pull");
                } else if key.matches("P") {
                    self.push_selected();
                } else if key.matches("esc") {
                    if self.branches_focused() {
                        self.ui.filter.focus();
                        self.sync();
                    } else {
                        let filter_focused = self
                            .app
                            .focused()
                            .is_some_and(|focused| focused.is(&self.ui.filter));
                        if filter_focused {
                            self.ui.filter.set_value("");
                            self.set_filter(String::new());
                        }
                    }
                }
            }
            Nav::Review => {
                if key.matches("esc") {
                    self.exit_review();
                }
            }
        }
    }
}
