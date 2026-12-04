use crate::git::{self, Branch, Commit, FileRow, Snapshot, Stash};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Projects,
    Branches,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    /// `amend` keeps the previous message when the input is left empty.
    Commit { amend: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Discard(usize),
    DropStash(usize),
}

pub struct Message {
    pub text: String,
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    OpenSession,
    Stage,
    Discard,
    Commit,
    Amend,
    ShowBranches,
    Checkout,
    PopStash(usize),
    ApplyStash(usize),
    DropStash(usize),
    StashAll,
    Fetch,
    Pull,
    Push,
    Filter,
    FocusChanges,
    FocusDiff,
    BackToProjects,
    Refresh,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteContext {
    Projects,
    Branches,
    Files,
    Diff,
    History,
}

/// Rows shown in the combined stashes and commits panel.
pub const HISTORY_ROWS: usize = 24;

pub struct PaletteEntry {
    pub action: PaletteAction,
    pub label: String,
    pub hint: String,
    pub search: String,
}

impl PaletteEntry {
    pub fn new(action: PaletteAction, label: impl Into<String>, hint: impl Into<String>) -> Self {
        let label = label.into();
        let hint = hint.into();
        let search = format!("{label} {hint}").to_lowercase();
        Self {
            action,
            label,
            hint,
            search,
        }
    }

    pub fn line(&self) -> String {
        if self.hint.is_empty() {
            self.label.clone()
        } else {
            format!("{:<38} {}", self.label, self.hint)
        }
    }
}

pub struct Palette {
    pub context: PaletteContext,
    pub entries: Vec<PaletteEntry>,
    pub visible: Vec<usize>,
    pub query: String,
    pub selected: usize,
}

impl Palette {
    pub fn new(context: PaletteContext, entries: Vec<PaletteEntry>) -> Self {
        let visible = (0..entries.len()).collect();
        Self {
            context,
            entries,
            visible,
            query: String::new(),
            selected: 0,
        }
    }

    pub fn apply_query(&mut self) {
        let needle = self.query.to_lowercase();
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| needle.is_empty() || entry.search.contains(&needle))
            .map(|(index, _)| index)
            .collect();
        self.selected = self.selected.min(self.visible.len().saturating_sub(1));
    }

    pub fn selected_entry(&self) -> Option<&PaletteEntry> {
        self.visible
            .get(self.selected)
            .map(|index| &self.entries[*index])
    }
}

#[derive(Clone)]
pub struct Project {
    pub path: PathBuf,
    pub label: String,
    pub snapshot: Option<Snapshot>,
    pub error: Option<String>,
    /// The raw `git status` output, reused to write the startup cache.
    pub raw: String,
    /// Unix time of the newest commit, for sorting by recent activity.
    pub last_commit: i64,
}

impl Project {
    pub fn load(path: PathBuf, root: &Path) -> Self {
        let last_commit = git::last_commit(&path);
        match git::status_raw(&path) {
            Ok(raw) => Self::from_raw(path, root, raw, last_commit),
            Err(error) => Self::with_error(path, root, error, last_commit),
        }
    }

    pub fn from_raw(path: PathBuf, root: &Path, raw: String, last_commit: i64) -> Self {
        let label = Self::label(&path, root);
        match git::parse_snapshot(&raw) {
            Ok(snapshot) => Self {
                label,
                path,
                snapshot: Some(snapshot),
                error: None,
                raw,
                last_commit,
            },
            Err(error) => Self {
                label,
                path,
                snapshot: None,
                error: Some(error),
                raw,
                last_commit,
            },
        }
    }

    fn with_error(path: PathBuf, root: &Path, error: String, last_commit: i64) -> Self {
        let label = Self::label(&path, root);
        Self {
            label,
            path,
            snapshot: None,
            error: Some(error),
            raw: String::new(),
            last_commit,
        }
    }

    fn label(path: &Path, root: &Path) -> String {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    pub fn branch(&self) -> &str {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str())
            .unwrap_or("-")
    }

    pub fn sync(&self) -> String {
        let Some(snapshot) = &self.snapshot else {
            return String::new();
        };
        match (snapshot.ahead, snapshot.behind) {
            (0, 0) => String::new(),
            (ahead, 0) => format!("↑{ahead}"),
            (0, behind) => format!("↓{behind}"),
            (ahead, behind) => format!("↑{ahead} ↓{behind}"),
        }
    }

    pub fn file_rows(&self) -> Vec<FileRow> {
        self.snapshot
            .as_ref()
            .map(git::file_rows)
            .unwrap_or_default()
    }

    pub fn change_count(&self) -> usize {
        self.file_rows().len()
    }
}

pub struct State {
    pub root: PathBuf,
    pub projects: Vec<Project>,
    /// Indexes into `projects` that match the filter, in display order.
    pub visible: Vec<usize>,
    /// Index into `visible`.
    pub project_sel: usize,
    pub files: Vec<FileRow>,
    pub file_sel: usize,
    pub diff: String,
    pub diff_label: String,
    pub nav: Nav,
    pub branches: Vec<Branch>,
    pub branch_sel: usize,
    pub commits: Vec<Commit>,
    pub stashes: Vec<Stash>,
    /// Index into the combined stashes-then-commits list.
    pub history_sel: usize,
    pub filter: String,
    pub prompt: Option<Prompt>,
    pub confirm: Option<Confirm>,
    pub message: Option<Message>,
    pub scanning: bool,
    pub loading: bool,
    pub pending_launch: Option<PathBuf>,
    pub palette: Option<Palette>,
}

impl State {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            projects: Vec::new(),
            visible: Vec::new(),
            project_sel: 0,
            files: Vec::new(),
            file_sel: 0,
            diff: String::new(),
            diff_label: String::new(),
            nav: Nav::Projects,
            branches: Vec::new(),
            branch_sel: 0,
            commits: Vec::new(),
            stashes: Vec::new(),
            history_sel: 0,
            filter: String::new(),
            prompt: None,
            confirm: None,
            message: None,
            scanning: false,
            loading: false,
            pending_launch: None,
            palette: None,
        }
    }

    pub fn selected_project(&self) -> Option<&Project> {
        self.visible
            .get(self.project_sel)
            .and_then(|index| self.projects.get(*index))
    }

    pub fn selected_project_index(&self) -> Option<usize> {
        self.visible.get(self.project_sel).copied()
    }

    pub fn history_len(&self) -> usize {
        (self.stashes.len() + self.commits.len()).min(HISTORY_ROWS)
    }

    pub fn clamp_history_sel(&mut self) {
        self.history_sel = self.history_sel.min(self.history_len().saturating_sub(1));
    }

    pub fn selected_stash(&self) -> Option<(usize, &Stash)> {
        if self.history_sel < self.stashes.len() && self.history_sel < self.history_len() {
            Some((self.history_sel, &self.stashes[self.history_sel]))
        } else {
            None
        }
    }

    pub fn selected_file(&self) -> Option<&FileRow> {
        self.files.get(self.file_sel)
    }

    pub fn apply_filter(&mut self) {
        let selected = self.selected_project().map(|project| project.path.clone());
        self.rebuild_visible(selected);
    }

    /// How many visible projects were modified within the last 14 days.
    /// Projects are sorted newest first, so they form a prefix of `visible`.
    pub fn recent_count(&self) -> usize {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        let cutoff = now - 14 * 24 * 60 * 60;
        self.visible
            .iter()
            .take_while(|index| self.projects[**index].last_commit >= cutoff)
            .count()
    }

    pub fn replace_projects(&mut self, projects: Vec<Project>, selected: Option<PathBuf>) {
        self.projects = projects;
        self.rebuild_visible(selected);
    }

    /// Most recently committed first, with the label as a stable tie-breaker.
    pub fn sort_projects(&mut self) {
        let selected = self.selected_project().map(|project| project.path.clone());
        self.projects.sort_by(|a, b| {
            b.last_commit
                .cmp(&a.last_commit)
                .then_with(|| a.label.cmp(&b.label))
        });
        self.rebuild_visible(selected);
    }

    fn rebuild_visible(&mut self, selected: Option<PathBuf>) {
        let needle = self.filter.to_lowercase();
        self.visible = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, project)| {
                needle.is_empty() || project.label.to_lowercase().contains(&needle)
            })
            .map(|(index, _)| index)
            .collect();
        self.project_sel = selected
            .and_then(|path| {
                self.visible
                    .iter()
                    .position(|index| self.projects[*index].path == path)
            })
            .unwrap_or(0)
            .min(self.visible.len().saturating_sub(1));
    }

    pub fn load_files(&mut self) {
        self.files = self
            .selected_project()
            .map(Project::file_rows)
            .unwrap_or_default();
        self.file_sel = self.file_sel.min(self.files.len().saturating_sub(1));
        if self.files.is_empty() {
            self.file_sel = 0;
        }
    }

    pub fn message(&mut self, text: impl Into<String>, error: bool) {
        self.message = Some(Message {
            text: text.into(),
            error,
        });
    }
}

/// Loads every repository under `root` with a small pool of workers.
pub fn scan(root: &Path) -> Vec<Project> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let paths = git::discover(root);
    if paths.is_empty() {
        return Vec::new();
    }
    let next = AtomicUsize::new(0);
    let projects = Mutex::new(Vec::with_capacity(paths.len()));
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(8)
        .min(16);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(paths.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = paths.get(index) else { break };
                    let project = Project::load(path.clone(), root);
                    projects.lock().expect("scan results").push(project);
                }
            });
        }
    });
    let mut projects = projects.into_inner().expect("scan results");
    projects.sort_by(|a, b| {
        b.last_commit
            .cmp(&a.last_commit)
            .then_with(|| a.label.cmp(&b.label))
    });
    projects
}
