use crate::git;
use crate::state::{
    self, Confirm, Nav, Palette, PaletteAction, PaletteContext, PaletteEntry, Project, Prompt,
    State,
};
use crate::ui::{self, Ui};
use opentui::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// Delivered from the background scan thread.
pub struct ScanResult(pub Vec<Project>);

/// Delivered after the selected project, its commits, and the selected file's diff are read.
pub struct Loaded {
    pub path: PathBuf,
    pub snapshot: Option<git::Snapshot>,
    pub last_commit: Option<i64>,
    pub commits: Option<Vec<git::Commit>>,
    pub file: Option<(String, bool)>,
    pub diff: Option<Result<String, String>>,
}

/// Delivered after a background fetch of a selected project.
pub struct Fetched {
    pub path: PathBuf,
    pub result: Result<String, String>,
    pub snapshot: Option<git::Snapshot>,
    pub last_commit: i64,
}

pub struct Controller {
    app: App,
    ui: Ui,
    state: Rc<RefCell<State>>,
    data_timer: RefCell<Option<TimerId>>,
    fetch_timer: RefCell<Option<TimerId>>,
    fetching: Rc<RefCell<HashSet<PathBuf>>>,
}

impl Controller {
    pub fn new(app: &App, root: PathBuf, cached: Vec<Project>) -> Rc<Self> {
        let state = Rc::new(RefCell::new(State::new(root)));
        if !cached.is_empty() {
            let mut state = state.borrow_mut();
            state.replace_projects(cached, None);
            state.load_files();
            state.file_sel = 0;
        }
        let ui = ui::build(app);
        let controller = Rc::new(Self {
            app: app.clone(),
            ui,
            state,
            data_timer: RefCell::new(None),
            fetch_timer: RefCell::new(None),
            fetching: Rc::new(RefCell::new(HashSet::new())),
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
            .on_select(move |cx, _index| c.launch(cx));

        let c = controller.clone();
        controller
            .ui
            .files
            .on_change(move |_cx, index| c.select_file(index));

        let c = controller.clone();
        controller.ui.files.on_select(move |_cx, _index| {
            c.ui.diff.code_views().0.focus();
        });

        let c = controller.clone();
        controller.ui.branches.on_change(move |_cx, index| {
            c.state.borrow_mut().branch_sel = index;
            c.sync();
        });

        let c = controller.clone();
        controller
            .ui
            .branches
            .on_select(move |_cx, _index| c.checkout_selected());

        let c = controller.clone();
        controller.ui.stashes.on_change(move |_cx, index| {
            c.state.borrow_mut().stash_sel = index;
            c.sync();
        });

        let c = controller.clone();
        controller
            .ui
            .stashes
            .on_select(move |_cx, _index| c.stash_pop_selected());

        let c = controller.clone();
        controller
            .ui
            .filter
            .on_change(move |_cx, text| c.set_filter(text.to_string()));

        let c = controller.clone();
        controller
            .ui
            .filter
            .on_submit(move |cx, _text| c.activate_nav(cx));

        let c = controller.clone();
        controller
            .ui
            .commit
            .on_submit(move |_cx, text| c.commit(text));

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
        if self.state.borrow().nav != Nav::Projects {
            self.state.borrow_mut().nav = Nav::Projects;
            self.sync();
        }
        self.ui.filter.focus();
    }

    fn current_context(&self) -> PaletteContext {
        let Some(focused) = self.app.focused() else {
            return PaletteContext::Projects;
        };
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
        if focused.is(&self.ui.stashes) {
            return PaletteContext::Stashes;
        }
        PaletteContext::Projects
    }

    fn focus_context(&self, context: PaletteContext) {
        match context {
            PaletteContext::Projects => self.ui.filter.focus(),
            PaletteContext::Branches => self.ui.branches.focus(),
            PaletteContext::Stashes => self.ui.stashes.focus(),
            PaletteContext::Files => self.ui.files.focus(),
            PaletteContext::Diff => self.ui.diff.code_views().0.focus(),
        }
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
        let action = {
            let state = self.state.borrow();
            let Some(palette) = state.palette.as_ref() else {
                return;
            };
            let Some(entry) = palette.selected_entry() else {
                return;
            };
            entry.action
        };
        self.close_palette();
        match action {
            PaletteAction::OpenSession => self.launch(cx),
            PaletteAction::Stage => self.toggle_stage(),
            PaletteAction::Discard => self.ask_discard(),
            PaletteAction::Commit => self.open_commit(false),
            PaletteAction::Amend => self.open_commit(true),
            PaletteAction::ShowBranches => self.open_branches(),
            PaletteAction::ShowStashes => self.open_stashes(),
            PaletteAction::Checkout => self.checkout_selected(),
            PaletteAction::PopStash => self.stash_pop_selected(),
            PaletteAction::ApplyStash => self.stash_apply_selected(),
            PaletteAction::DropStash => self.ask_drop_stash(),
            PaletteAction::StashAll => self.stash_push(),
            PaletteAction::Fetch => self.run_project_action(git::fetch),
            PaletteAction::Pull => self.run_project_action(git::pull),
            PaletteAction::Push => self.run_project_action(git::push),
            PaletteAction::Filter => self.focus_filter(),
            PaletteAction::FocusChanges => self.ui.files.focus(),
            PaletteAction::FocusDiff => self.ui.diff.code_views().0.focus(),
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
                }
                entries.push(PaletteEntry::new(A::Fetch, "fetch", "f"));
                entries.push(PaletteEntry::new(A::Pull, "pull", "p"));
                entries.push(PaletteEntry::new(A::Push, "push", "P"));
                entries.push(PaletteEntry::new(A::Filter, "filter projects", "/"));
                entries.push(PaletteEntry::new(A::ShowBranches, "branches", "b"));
                entries.push(PaletteEntry::new(A::ShowStashes, "stashes", "z"));
            }
            PaletteContext::Files => {
                if let Some(file) = state.selected_file() {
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
                    entries.push(PaletteEntry::new(A::FocusDiff, "show diff", "enter"));
                }
                entries.push(PaletteEntry::new(A::Commit, "commit staged changes", "c"));
                entries.push(PaletteEntry::new(A::Amend, "amend last commit", "C"));
                entries.push(PaletteEntry::new(A::StashAll, "stash all changes", "S"));
            }
            PaletteContext::Diff => {
                entries.push(PaletteEntry::new(
                    A::FocusChanges,
                    "focus changes",
                    "shift+tab",
                ));
                entries.push(PaletteEntry::new(A::Commit, "commit staged changes", "c"));
                entries.push(PaletteEntry::new(A::Amend, "amend last commit", "C"));
                entries.push(PaletteEntry::new(A::StashAll, "stash all changes", "S"));
            }
            PaletteContext::Branches => {
                if let Some(branch) = state.branches.get(state.branch_sel) {
                    entries.push(PaletteEntry::new(
                        A::Checkout,
                        format!("checkout {}", branch.name),
                        "enter",
                    ));
                }
                entries.push(PaletteEntry::new(A::Fetch, "fetch", "f"));
                entries.push(PaletteEntry::new(A::Pull, "pull", "p"));
                entries.push(PaletteEntry::new(A::Push, "push", "P"));
                entries.push(PaletteEntry::new(
                    A::BackToProjects,
                    "back to projects",
                    "b/esc",
                ));
            }
            PaletteContext::Stashes => {
                if let Some(stash) = state.stashes.get(state.stash_sel) {
                    entries.push(PaletteEntry::new(
                        A::PopStash,
                        format!("pop {}", stash.reference),
                        "enter",
                    ));
                    entries.push(PaletteEntry::new(
                        A::ApplyStash,
                        format!("apply {}", stash.reference),
                        "a",
                    ));
                    entries.push(PaletteEntry::new(
                        A::DropStash,
                        format!("drop {}", stash.reference),
                        "d",
                    ));
                }
                entries.push(PaletteEntry::new(A::StashAll, "stash all changes", "S"));
                entries.push(PaletteEntry::new(
                    A::BackToProjects,
                    "back to projects",
                    "z/esc",
                ));
            }
        }
        entries.push(PaletteEntry::new(A::Refresh, "refresh projects", "r"));
        entries.push(PaletteEntry::new(A::Quit, "quit", "q"));
        entries
    }

    /// In fzf the prompt keeps focus while the arrow keys move the list; do the same here.
    fn navigate_from_filter(&self, cx: &mut Cx<'_>, key: &KeyEvent) {
        if self.filter_focused() && key.matches("ctrl+k") {
            self.open_palette();
            cx.stop_propagation();
            return;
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
        if !self.filter_focused() {
            return;
        }
        let action = if key.matches("up") || key.matches("ctrl+p") {
            TableAction::MoveUp
        } else if key.matches("down") || key.matches("ctrl+n") {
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
            Nav::Projects => self.ui.projects.perform(action),
            Nav::Branches => self.ui.branches.perform(action),
            Nav::Stashes => self.ui.stashes.perform(action),
        };
        cx.stop_propagation();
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

    fn current_target(&self) -> Option<(PathBuf, crate::git::FileRow)> {
        let state = self.state.borrow();
        Some((
            state.selected_project()?.path.clone(),
            state.selected_file()?.clone(),
        ))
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
            state.file_sel = 0;
            state.diff.clear();
            state.diff_label.clear();
            state.commits.clear();
            state.loading = true;
        }
        self.sync();
        self.schedule_load(true);
        self.schedule_fetch();
    }

    fn select_file(&self, index: usize) {
        {
            let mut state = self.state.borrow_mut();
            if index >= state.files.len() {
                return;
            }
            state.file_sel = index;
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
                .map(|project| (project.path.clone(), state.selected_file().cloned()))
        };
        let Some((repo, Some(file))) = target else {
            let mut state = self.state.borrow_mut();
            state.diff.clear();
            state.diff_label.clear();
            return;
        };
        match git::diff(&repo, &file) {
            Ok(diff) => {
                let mut state = self.state.borrow_mut();
                state.diff = diff;
                state.diff_label = file.path.clone();
            }
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.diff = error.clone();
                state.diff_label = file.path.clone();
                state.message(error, true);
            }
        }
    }

    fn load_commits(&self) {
        let commits = self
            .current_repo()
            .and_then(|repo| git::commits(&repo).ok())
            .unwrap_or_default();
        self.state.borrow_mut().commits = commits;
    }

    fn cancel_timers(&self) {
        if let Some(timer) = self.data_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
        if let Some(timer) = self.fetch_timer.borrow_mut().take() {
            self.app.cancel_timer(timer);
        }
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
            (
                selected.path.clone(),
                state.selected_file().cloned(),
                project || state.loading,
            )
        };
        let (path, file, project) = target;
        let proxy = self.app.proxy();
        let timer = self
            .app
            .set_timeout(Duration::from_millis(120), move |_cx| {
                std::thread::spawn(move || {
                    let mut snapshot = None;
                    let mut last_commit = None;
                    let mut commits = None;
                    if project {
                        snapshot = git::snapshot(&path).ok();
                        last_commit = Some(git::last_commit(&path));
                        commits = Some(git::commits(&path).unwrap_or_default());
                    }
                    let key = file.as_ref().map(|file| (file.path.clone(), file.staged));
                    let diff = file.as_ref().map(|file| git::diff(&path, file));
                    let _ = proxy.send(Loaded {
                        path,
                        snapshot,
                        last_commit,
                        commits,
                        file: key,
                        diff,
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
                let snapshot = git::snapshot(&path).ok();
                let last_commit = git::last_commit(&path);
                let _ = proxy.send(Fetched {
                    path,
                    result,
                    snapshot,
                    last_commit,
                });
            });
        });
        *self.fetch_timer.borrow_mut() = Some(timer);
    }

    fn apply_loaded(&self, loaded: &Loaded) {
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
                    let position = keep.and_then(|key| {
                        state
                            .files
                            .iter()
                            .position(|file| (file.path.clone(), file.staged) == key)
                    });
                    if had_file && position.is_none() {
                        state.diff.clear();
                        state.diff_label.clear();
                    }
                    state.file_sel = position.unwrap_or(0);
                }
                if let Some(commits) = &loaded.commits {
                    state.commits = commits.clone();
                    state.loading = false;
                }
                let file_applies = loaded.file.as_ref().is_some_and(|(path, staged)| {
                    state.selected_file().map(|file| (&file.path, file.staged))
                        == Some((path, *staged))
                });
                if file_applies && let (Some((path, _)), Some(diff)) = (&loaded.file, &loaded.diff)
                {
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
                state.projects[index].last_commit = fetched.last_commit;
                state.sort_projects();
                if selected {
                    state.load_files();
                    state.file_sel = keep
                        .clone()
                        .and_then(|key| {
                            state
                                .files
                                .iter()
                                .position(|file| (file.path.clone(), file.staged) == key)
                        })
                        .unwrap_or(0);
                    let current = state
                        .selected_file()
                        .map(|file| (file.path.clone(), file.staged));
                    if keep != current {
                        state.diff.clear();
                        state.diff_label.clear();
                        diff_lost = true;
                    }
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
        if diff_lost {
            self.schedule_load(false);
        }
    }

    fn set_filter(&self, filter: String) {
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
                state.file_sel = 0;
                state.diff.clear();
                state.diff_label.clear();
                state.commits.clear();
                state.loading = true;
            }
            self.sync();
            self.schedule_load(true);
            self.schedule_fetch();
        } else {
            self.sync();
        }
    }

    fn activate_nav(self: &Rc<Self>, cx: &mut Cx<'_>) {
        let nav = self.state.borrow().nav;
        match nav {
            Nav::Projects => self.launch(cx),
            Nav::Branches => self.checkout_selected(),
            Nav::Stashes => self.stash_pop_selected(),
        }
    }

    fn launch(&self, cx: &mut Cx<'_>) {
        let path = self.current_repo();
        if let Some(path) = path {
            self.state.borrow_mut().pending_launch = Some(path);
            cx.quit();
        }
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

    fn close_prompt(&self) {
        self.state.borrow_mut().prompt = None;
        self.sync();
        self.ui.files.focus();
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
        let Some((repo, file)) = self.current_target() else {
            return;
        };
        match git::toggle_stage(&repo, &file) {
            Ok(()) => {
                let keep = Some(file.path.clone());
                self.refresh_current(keep);
            }
            Err(error) => self.report(error, true),
        }
    }

    fn ask_discard(&self) {
        let index = self.state.borrow().file_sel;
        if self.state.borrow().files.get(index).is_none() {
            return;
        }
        self.state.borrow_mut().confirm = Some(Confirm::Discard(index));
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

    fn open_branches(&self) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        match git::branches(&repo) {
            Ok(branches) => {
                let selected = branches
                    .iter()
                    .position(|branch| branch.current)
                    .unwrap_or(0);
                let mut state = self.state.borrow_mut();
                state.branches = branches;
                state.branch_sel = selected;
                state.nav = Nav::Branches;
            }
            Err(error) => {
                self.report(error, true);
                return;
            }
        }
        self.sync();
        self.ui.branches.focus();
    }

    fn open_stashes(&self) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        match git::stashes(&repo) {
            Ok(stashes) => {
                let mut state = self.state.borrow_mut();
                state.stashes = stashes;
                state.stash_sel = 0;
                state.nav = Nav::Stashes;
            }
            Err(error) => {
                self.report(error, true);
                return;
            }
        }
        self.sync();
        self.ui.stashes.focus();
    }

    fn close_nav(&self) {
        self.state.borrow_mut().nav = Nav::Projects;
        self.sync();
        self.ui.filter.focus();
    }

    fn checkout_selected(self: &Rc<Self>) {
        let target = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(branch) = state.branches.get(state.branch_sel) else {
                return;
            };
            (project.path.clone(), branch.name.clone())
        };
        self.suspend(move |controller| {
            match git::checkout(&target.0, &target.1) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => {
                    controller.state.borrow_mut().message(error, true);
                    controller.sync();
                    return;
                }
            }
            controller.reload_branches(&target.0);
            controller.refresh_path(&target.0, None);
        });
    }

    fn reload_branches(&self, repo: &Path) {
        match git::branches(repo) {
            Ok(branches) => {
                let selected = branches
                    .iter()
                    .position(|branch| branch.current)
                    .unwrap_or(0);
                let mut state = self.state.borrow_mut();
                state.branches = branches;
                state.branch_sel = selected;
            }
            Err(error) => {
                self.state.borrow_mut().message(error, true);
            }
        }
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

    fn stash_pop_selected(self: &Rc<Self>) {
        let (reference, repo) = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(stash) = state.stashes.get(state.stash_sel) else {
                return;
            };
            (stash.reference.clone(), project.path.clone())
        };
        self.suspend(move |controller| {
            match git::stash_pop(&repo, &reference) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.reload_stashes(&repo);
            controller.refresh_path(&repo, None);
        });
    }

    fn stash_apply_selected(self: &Rc<Self>) {
        let (reference, repo) = {
            let state = self.state.borrow();
            let Some(project) = state.selected_project() else {
                return;
            };
            let Some(stash) = state.stashes.get(state.stash_sel) else {
                return;
            };
            (stash.reference.clone(), project.path.clone())
        };
        self.suspend(move |controller| {
            match git::stash_apply(&repo, &reference) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => controller.state.borrow_mut().message(error, true),
            }
            controller.reload_stashes(&repo);
            controller.refresh_path(&repo, None);
        });
    }

    fn ask_drop_stash(&self) {
        let index = self.state.borrow().stash_sel;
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
            controller.reload_stashes(&repo);
            controller.sync();
        });
    }

    fn reload_stashes(&self, repo: &Path) {
        match git::stashes(repo) {
            Ok(stashes) => {
                let mut state = self.state.borrow_mut();
                state.stashes = stashes;
                state.stash_sel = state.stash_sel.min(state.stashes.len().saturating_sub(1));
            }
            Err(error) => {
                self.state.borrow_mut().message(error, true);
            }
        }
    }

    fn run_project_action(self: &Rc<Self>, action: fn(&Path) -> Result<String, String>) {
        let Some(repo) = self.current_repo() else {
            return;
        };
        let keep = self
            .state
            .borrow()
            .selected_file()
            .map(|file| file.path.clone());
        self.suspend(move |controller| {
            match action(&repo) {
                Ok(summary) => controller.state.borrow_mut().message(summary, false),
                Err(error) => {
                    controller.state.borrow_mut().message(error, true);
                    controller.sync();
                    return;
                }
            }
            controller.refresh_path(&repo, keep);
        });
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
        match git::snapshot(path) {
            Ok(snapshot) => {
                let mut state = self.state.borrow_mut();
                state.projects[index].snapshot = Some(snapshot);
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
            state.file_sel = match keep {
                Some(path) => state
                    .files
                    .iter()
                    .position(|file| file.path == path)
                    .unwrap_or(0),
                None => 0,
            };
            state.diff.clear();
            state.diff_label.clear();
        }
        self.load_diff();
        self.load_commits();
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
                let position = keep.and_then(|key| {
                    state
                        .files
                        .iter()
                        .position(|file| (file.path.clone(), file.staged) == key)
                });
                if had_file && position.is_none() {
                    state.diff.clear();
                    state.diff_label.clear();
                }
                state.file_sel = position.unwrap_or(0);
            } else {
                state.file_sel = 0;
                state.diff.clear();
                state.diff_label.clear();
                state.commits.clear();
            }
            state.loading = selected.is_some();
        }
        self.sync();
        if selected.is_some() {
            self.schedule_load(true);
            self.schedule_fetch();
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
        self.state.borrow_mut().loading = false;
        self.sync();
        self.ui.filter.focus();
    }

    pub fn start(&self) {
        self.ui.projects.focusable(false);
        self.ui.filter.focus();
        let loading = self.state.borrow().selected_project().is_some();
        self.state.borrow_mut().loading = loading;
        self.sync();
        self.schedule_load(true);
        self.schedule_fetch();
        self.scan_async();
    }

    fn handle_key(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        if self.state.borrow().palette.is_some() {
            if key.matches("esc") {
                self.close_palette();
            }
            return;
        }

        let confirm = self.state.borrow().confirm;
        if let Some(confirm) = confirm {
            if key.matches("y") {
                self.state.borrow_mut().confirm = None;
                match confirm {
                    Confirm::Discard(index) => self.discard(index),
                    Confirm::DropStash(index) => {
                        self.drop_stash(index);
                        self.sync();
                    }
                }
            } else if key.matches("n") || key.matches("esc") {
                self.state.borrow_mut().confirm = None;
                self.sync();
            }
            return;
        }

        if self.state.borrow().prompt.is_some() {
            if key.matches("esc") {
                self.close_prompt();
            }
            return;
        }

        if key.matches("q") {
            cx.quit();
            return;
        }
        if key.matches("r") {
            self.scan_async();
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
                    self.toggle_stage();
                } else if key.matches("d") {
                    self.ask_discard();
                } else if key.matches("c") {
                    self.open_commit(false);
                } else if key.matches("C") {
                    self.open_commit(true);
                } else if key.matches("b") {
                    self.open_branches();
                } else if key.matches("z") {
                    self.open_stashes();
                } else if key.matches("S") {
                    self.stash_push();
                } else if key.matches("f") {
                    self.run_project_action(git::fetch);
                } else if key.matches("p") {
                    self.run_project_action(git::pull);
                } else if key.matches("P") {
                    self.run_project_action(git::push);
                } else if key.matches("esc") {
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
            Nav::Branches => {
                if key.matches("b") || key.matches("esc") {
                    self.close_nav();
                } else if key.matches("f") {
                    self.run_project_action(git::fetch);
                } else if key.matches("p") {
                    self.run_project_action(git::pull);
                } else if key.matches("P") {
                    self.run_project_action(git::push);
                }
            }
            Nav::Stashes => {
                if key.matches("z") || key.matches("esc") {
                    self.close_nav();
                } else if key.matches("S") {
                    self.stash_push();
                } else if key.matches("a") {
                    self.stash_apply_selected();
                } else if key.matches("d") {
                    self.ask_drop_stash();
                }
            }
        }
    }
}
