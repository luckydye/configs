use crate::ci::Pipeline;
use crate::git::{self, Branch, Commit, FileRow, ReviewFile, Snapshot, Stash};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Projects,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchTab {
    Local,
    Remote,
}

impl BranchTab {
    pub fn index(self) -> usize {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
        }
    }

    pub fn from_index(index: usize) -> Self {
        if index == 1 {
            Self::Remote
        } else {
            Self::Local
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum HistoryTarget {
    WorkingTree,
    Stash(String),
    Commit(String),
}

#[derive(Clone)]
pub enum PathNode {
    Dir {
        label: String,
        depth: usize,
        rows: Vec<usize>,
    },
    File {
        row: usize,
        name: String,
        depth: usize,
    },
}

#[derive(Default)]
struct PathTree {
    files: Vec<usize>,
    dirs: BTreeMap<String, PathTree>,
}

impl PathTree {
    fn insert(&mut self, path: &str, row: usize) {
        let mut parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let Some(name) = parts.pop() else {
            self.files.push(row);
            return;
        };
        let mut node = self;
        for part in parts {
            node = node.dirs.entry(part.to_string()).or_default();
        }
        node.files.push(row);
        let _ = name;
    }
}

fn collect_rows(tree: &PathTree, rows: &mut Vec<usize>) {
    rows.extend(tree.files.iter().copied());
    for child in tree.dirs.values() {
        collect_rows(child, rows);
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn compact(label: String, node: &PathTree) -> (String, &PathTree) {
    let mut label = label;
    let mut node = node;
    while node.files.is_empty() && node.dirs.len() == 1 {
        let (next, next_node) = node.dirs.iter().next().expect("one child");
        label.push('/');
        label.push_str(next);
        node = next_node;
    }
    (label, node)
}

fn flatten_tree(
    tree: &PathTree,
    depth: usize,
    name: &dyn Fn(usize) -> String,
    nodes: &mut Vec<PathNode>,
) {
    if tree.files.is_empty() && tree.dirs.len() == 1 {
        let (child_name, child) = tree.dirs.iter().next().expect("one child");
        let (label, node) = compact(child_name.clone(), child);
        let mut rows = Vec::new();
        collect_rows(node, &mut rows);
        rows.sort_unstable();
        nodes.push(PathNode::Dir { label, depth, rows });
        flatten_tree(node, depth + 1, name, nodes);
        return;
    }
    for row in tree.files.clone() {
        nodes.push(PathNode::File {
            row,
            name: name(row),
            depth,
        });
    }
    for (label, child) in &tree.dirs {
        let (label, node) = compact(label.clone(), child);
        let mut rows = Vec::new();
        collect_rows(node, &mut rows);
        rows.sort_unstable();
        nodes.push(PathNode::Dir { label, depth, rows });
        flatten_tree(node, depth + 1, name, nodes);
    }
}

fn build_path_nodes<'a>(
    items: impl IntoIterator<Item = (usize, &'a str)>,
    name: impl Fn(usize) -> String,
) -> Vec<PathNode> {
    let mut tree = PathTree::default();
    let mut any = false;
    for (row, path) in items {
        any = true;
        tree.insert(path, row);
    }
    if !any {
        return Vec::new();
    }
    let mut nodes = Vec::new();
    flatten_tree(&tree, 1, &name, &mut nodes);
    nodes
}

pub struct Review {
    pub base: String,
    pub head: String,
    pub files: Vec<ReviewFile>,
    pub visible: Vec<usize>,
    pub selected: usize,
    pub diff: String,
    pub diff_label: String,
    pub authors: Vec<String>,
    pub additions: u64,
    pub deletions: u64,
}

impl Review {
    pub fn apply_filter(&mut self, filter: &str) {
        let needle = filter.to_lowercase();
        self.visible = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| needle.is_empty() || file.path.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect();
        self.selected = self.selected.min(self.nodes().len().saturating_sub(1));
    }

    pub fn nodes(&self) -> Vec<PathNode> {
        build_path_nodes(
            self.visible
                .iter()
                .map(|index| (*index, self.files[*index].path.as_str())),
            |row| basename(&self.files[row].path).to_string(),
        )
    }

    pub fn selected_file(&self) -> Option<&ReviewFile> {
        let row = match self.nodes().get(self.selected)? {
            PathNode::File { row, .. } => *row,
            PathNode::Dir { rows, .. } => *rows.first()?,
        };
        self.files.get(row)
    }

    pub fn select_file(&mut self, path: &str) {
        self.selected = self
            .nodes()
            .iter()
            .position(
                |node| matches!(node, PathNode::File { row, .. } if self.files[*row].path == path),
            )
            .unwrap_or(0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    /// `amend` keeps the previous message when the input is left empty.
    Commit {
        amend: bool,
    },
    SquashCommit,
    NewBranch,
    Command,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Confirm {
    Discard(usize),
    DropStash(usize),
    DeleteBranch(String),
}

pub struct Message {
    pub text: String,
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    OpenSession,
    StopSession,
    Stage,
    Discard,
    Commit,
    Amend,
    Review,
    ExitReview,
    ReloadReview,
    Checkout,
    Merge,
    NewBranch,
    DeleteBranch,
    MarkBase,
    CopyCommitHash,
    PopStash(usize),
    ApplyStash(usize),
    CiLog(u64),
    DropStash(usize),
    StashAll,
    Fetch,
    Pull,
    Push,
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
    Review,
}

/// Rows shown in the combined stashes and commits panel.
pub const HISTORY_ROWS: usize = 50;
pub const PROJECT_HISTORY_ROWS: usize = 18;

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

#[derive(Clone)]
pub struct CiLogView {
    pub job: String,
    pub status: String,
    pub text: String,
}

#[derive(Clone)]
pub struct Preview {
    pub label: String,
    pub title: String,
    pub body: String,
    pub author: String,
    pub when: String,
    pub files: Vec<git::FileChange>,
    pub additions: u64,
    pub deletions: u64,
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
    pub branch_tab: BranchTab,
    pub branches: Vec<Branch>,
    pub branch_sel: usize,
    pub remote_branches: Vec<Branch>,
    pub remote_branch_sel: usize,
    pub commits: Vec<Commit>,
    pub branch_commits: Vec<Commit>,
    pub branch_loading: bool,
    pub base_branch: Option<String>,
    pub pipelines: HashMap<String, Pipeline>,
    pub ci_error: Option<String>,
    pub ci_jobs: Vec<crate::ci::Job>,
    pub ci_log: Option<CiLogView>,
    pub preview: Option<Preview>,
    pub preview_sel: usize,
    pub preview_loading: bool,
    pub preview_diff_loading: bool,
    pub stashes: Vec<Stash>,
    /// Index into the combined stashes-then-commits list.
    pub history_sel: usize,
    pub history_offset: usize,
    pub commits_loading_more: bool,
    pub filter: String,
    pub prompt: Option<Prompt>,
    pub confirm: Option<Confirm>,
    pub message: Option<Message>,
    pub scanning: bool,
    pub loading: bool,
    pub palette: Option<Palette>,
    pub review: Option<Review>,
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
            branch_tab: BranchTab::Local,
            branches: Vec::new(),
            branch_sel: 0,
            remote_branches: Vec::new(),
            remote_branch_sel: 0,
            commits: Vec::new(),
            branch_commits: Vec::new(),
            branch_loading: false,
            base_branch: None,
            pipelines: HashMap::new(),
            ci_error: None,
            ci_jobs: Vec::new(),
            ci_log: None,
            preview: None,
            preview_sel: 0,
            preview_loading: false,
            preview_diff_loading: false,
            stashes: Vec::new(),
            history_sel: 0,
            history_offset: 0,
            commits_loading_more: false,
            filter: String::new(),
            prompt: None,
            confirm: None,
            message: None,
            scanning: false,
            loading: false,
            palette: None,
            review: None,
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

    pub fn active_branches(&self) -> &[Branch] {
        match self.branch_tab {
            BranchTab::Local => &self.branches,
            BranchTab::Remote => &self.remote_branches,
        }
    }

    pub fn branch_index(&self) -> usize {
        match self.branch_tab {
            BranchTab::Local => self.branch_sel,
            BranchTab::Remote => self.remote_branch_sel,
        }
    }

    pub fn set_branch_index(&mut self, index: usize) {
        let len = self.active_branches().len();
        let index = if len == 0 { 0 } else { index.min(len - 1) };
        match self.branch_tab {
            BranchTab::Local => self.branch_sel = index,
            BranchTab::Remote => self.remote_branch_sel = index,
        }
    }

    pub fn selected_branch(&self) -> Option<&Branch> {
        self.active_branches().get(self.branch_index())
    }

    pub fn branch_current(&self) -> bool {
        match self.branch_tab {
            BranchTab::Local => self
                .branches
                .get(self.branch_sel)
                .map(|branch| branch.current)
                .unwrap_or(true),
            BranchTab::Remote => false,
        }
    }

    pub fn history_commits(&self) -> &[Commit] {
        if self.branch_current() {
            &self.commits
        } else {
            &self.branch_commits
        }
    }

    /// The working tree entry is first only on the checked-out branch.
    pub fn history_len(&self) -> usize {
        if self.branch_current() {
            1 + self.stashes.len() + self.commits.len()
        } else {
            self.branch_commits.len()
        }
    }

    pub fn clamp_history_sel(&mut self) {
        self.history_sel = self.history_sel.min(self.history_len().saturating_sub(1));
        self.clamp_history_offset();
    }

    pub fn clamp_history_offset(&mut self) {
        self.history_offset = self
            .history_offset
            .min(self.history_len().saturating_sub(PROJECT_HISTORY_ROWS));
    }

    pub fn reveal_history(&mut self) {
        if self.history_sel < self.history_offset {
            self.history_offset = self.history_sel;
        } else if self.history_sel >= self.history_offset + PROJECT_HISTORY_ROWS {
            self.history_offset = self.history_sel + 1 - PROJECT_HISTORY_ROWS;
        }
        self.clamp_history_offset();
    }

    pub fn working_tree_selected(&self) -> bool {
        self.branch_current() && self.history_sel == 0
    }

    pub fn history_target(&self) -> Option<HistoryTarget> {
        if !self.branch_current() {
            return self
                .branch_commits
                .get(self.history_sel)
                .map(|commit| HistoryTarget::Commit(commit.hash.clone()));
        }
        match self.history_sel {
            0 => Some(HistoryTarget::WorkingTree),
            index => {
                let index = index - 1;
                if index < self.stashes.len() {
                    Some(HistoryTarget::Stash(self.stashes[index].reference.clone()))
                } else {
                    self.commits
                        .get(index - self.stashes.len())
                        .map(|commit| HistoryTarget::Commit(commit.hash.clone()))
                }
            }
        }
    }

    pub fn selected_stash(&self) -> Option<(usize, &Stash)> {
        if !self.branch_current() {
            return None;
        }
        let index = self.history_sel.checked_sub(1)?;
        if index < self.stashes.len() && self.history_sel < self.history_len() {
            Some((index, &self.stashes[index]))
        } else {
            None
        }
    }

    pub fn commit_pipeline(&self, commit: &Commit) -> Option<&Pipeline> {
        self.pipelines.get(&commit.sha)
    }

    pub fn selected_pipeline(&self) -> Option<&Pipeline> {
        self.selected_commit()
            .and_then(|commit| self.commit_pipeline(commit))
    }

    pub fn selected_commit(&self) -> Option<&Commit> {
        if !self.branch_current() {
            return self.branch_commits.get(self.history_sel);
        }
        let index = self
            .history_sel
            .checked_sub(1)?
            .checked_sub(self.stashes.len())?;
        self.commits.get(index)
    }

    pub fn preview_active(&self) -> bool {
        self.preview.is_some()
    }

    pub fn preview_nodes(&self) -> Vec<PathNode> {
        let Some(preview) = &self.preview else {
            return Vec::new();
        };
        build_path_nodes(
            preview
                .files
                .iter()
                .enumerate()
                .map(|(row, file)| (row, file.path.as_str())),
            |row| basename(&preview.files[row].path).to_string(),
        )
    }

    pub fn clamp_preview_sel(&mut self) {
        self.preview_sel = self
            .preview_sel
            .min(self.preview_nodes().len().saturating_sub(1));
    }

    pub fn preview_diff_file(&self) -> Option<&git::FileChange> {
        let preview = self.preview.as_ref()?;
        match self.preview_nodes().get(self.preview_sel)? {
            PathNode::File { row, .. } => preview.files.get(*row),
            PathNode::Dir { rows, .. } => preview.files.get(*rows.first()?),
        }
    }

    pub fn select_preview_path(&mut self, path: &str) {
        let nodes = self.preview_nodes();
        self.preview_sel = nodes
            .iter()
            .position(|node| {
                matches!(node, PathNode::File { row, .. }
                    if self.preview.as_ref().is_some_and(|preview| preview.files[*row].path == path))
            })
            .unwrap_or(0);
        self.clamp_preview_sel();
    }

    pub fn selected_file(&self) -> Option<&FileRow> {
        self.change_diff_row().and_then(|row| self.files.get(row))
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
        self.clamp_change_sel();
    }

    pub fn change_nodes(&self) -> Vec<PathNode> {
        build_path_nodes(
            self.files
                .iter()
                .enumerate()
                .map(|(row, file)| (row, file.path.as_str())),
            |row| basename(&self.files[row].path).to_string(),
        )
    }

    pub fn clamp_change_sel(&mut self) {
        self.file_sel = self
            .file_sel
            .min(self.change_nodes().len().saturating_sub(1));
    }

    pub fn select_change_path(&mut self, path: &str) {
        self.select_change_entry(path, None);
    }

    pub fn select_change_entry(&mut self, path: &str, staged: Option<bool>) {
        let nodes = self.change_nodes();
        self.file_sel = nodes
            .iter()
            .position(|node| {
                matches!(node, PathNode::File { row, .. }
                    if self.files[*row].path == path
                        && staged.is_none_or(|staged| self.files[*row].staged == staged))
            })
            .unwrap_or(0);
        self.clamp_change_sel();
    }

    pub fn change_diff_row(&self) -> Option<usize> {
        let nodes = self.change_nodes();
        match nodes.get(self.file_sel) {
            Some(PathNode::File { row, .. }) => Some(*row),
            Some(PathNode::Dir { rows, .. }) => rows.first().copied(),
            _ => None,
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
