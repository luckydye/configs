use fp::ci::Pipeline;
use fp::controller::Controller;
use fp::state::{BranchTab, Nav};
use opentui::prelude::{MouseButton, MouseEventKind};
use opentui::testing::TestApp;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(name: &str) -> Self {
        let counter = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("fp-test-{name}-{}-{counter}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git_at(dir: &Path, args: &[&str], date: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn git(dir: &Path, args: &[&str]) -> String {
    git_at(dir, args, "2020-01-01T00:00:00Z")
}

fn repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).expect("repo dir");
    git(&path, &["init", "-q"]);
    git(&path, &["config", "user.name", "Test"]);
    git(&path, &["config", "user.email", "test@example.com"]);
    git(&path, &["config", "commit.gpgsign", "false"]);
    fs::write(path.join("notes.txt"), "one\n").expect("write notes");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-qm", "init"]);
    path
}

fn modified(root: &Path) -> PathBuf {
    let repo = repo(root, "alpha");
    fs::write(repo.join("notes.txt"), "one\ntwo\n").expect("modify notes");
    fs::write(repo.join("fresh.txt"), "new\n").expect("write fresh");
    repo
}

fn repo_with_remote(root: &Path, name: &str) -> PathBuf {
    let bare = root.join(format!("{name}-remote.git"));
    fs::create_dir_all(&bare).expect("bare dir");
    git(&bare, &["init", "--bare", "-q"]);
    let repo = repo(root, name);
    git(
        &repo,
        &["remote", "add", "origin", bare.to_str().expect("bare path")],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    repo
}

fn app_for(root: &Path) -> (TestApp, std::rc::Rc<Controller>) {
    let app = TestApp::new(160, 42);
    let controller = Controller::new(&app, root.to_path_buf(), Vec::new());
    controller.load_blocking();
    (app, controller)
}

fn settle_preview(app: &TestApp, controller: &Controller) {
    app.advance(Duration::from_millis(200));
    assert!(app.wait_until(Duration::from_secs(2), || {
        let state = controller.state();
        let state = state.borrow();
        !state.preview_loading && !state.preview_diff_loading
    }));
}

#[test]
fn review_shows_projects_files_and_diff() {
    let root = TempRoot::new("review");
    modified(root.path());
    let (app, _controller) = app_for(root.path());

    let screen = app.render().text();
    assert!(screen.contains("alpha"), "{screen}");
    assert!(screen.contains("notes.txt"), "{screen}");
    assert!(screen.contains("fresh.txt"), "{screen}");
    assert!(screen.contains("new"), "diff is not on screen:\n{screen}");
    assert!(screen.contains("History"), "{screen}");
    assert!(screen.contains("init"), "{screen}");
}

#[test]
fn stage_then_unstage_a_file() {
    let root = TempRoot::new("stage");
    let repo = modified(root.path());
    let (app, _controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("tab");
    app.press("down");
    app.press("space");
    assert!(git(&repo, &["diff", "--cached", "--name-only"]).contains("notes.txt"));

    app.press("space");
    assert!(!git(&repo, &["diff", "--cached", "--name-only"]).contains("notes.txt"));
}

#[test]
fn commit_typed_message() {
    let root = TempRoot::new("commit");
    let repo = modified(root.path());
    let (app, _controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("space");
    app.press("c");
    app.type_text("add second line");
    app.press("enter");

    assert_eq!(
        git(&repo, &["log", "-1", "--pretty=%s"]).trim(),
        "add second line"
    );
}

#[test]
fn commits_from_outside_fp_refresh_the_project() {
    let root = TempRoot::new("outside-commit");
    let repo = modified(root.path());
    let (app, controller) = app_for(root.path());

    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "outside commit"]);

    let refreshed = app.wait_until(Duration::from_secs(5), || {
        app.advance(Duration::from_millis(250));
        let state = controller.state();
        let state = state.borrow();
        state
            .commits
            .first()
            .is_some_and(|commit| commit.subject == "outside commit")
    });
    assert!(refreshed, "history did not pick up the outside commit");

    let state = controller.state();
    let state = state.borrow();
    assert_eq!(state.projects[0].change_count(), 0);
    assert!(app.render().text().contains("outside commit"));
}

#[test]
fn filter_narrows_projects_and_branch_panel_toggles() {
    let root = TempRoot::new("filter");
    repo(root.path(), "alpha");
    repo(root.path(), "beta");
    let (app, controller) = app_for(root.path());
    assert_eq!(controller.state().borrow().visible.len(), 2);

    app.type_text("bet");
    let state = controller.state();
    assert_eq!(state.borrow().visible.len(), 1);
    assert!(app.render().text().contains("beta"));

    app.press("tab");
    app.press("tab");
    app.press("b");
    assert!(matches!(state.borrow().nav, Nav::Projects));
    assert!(!state.borrow().branches.is_empty());
    app.press("esc");
    assert!(matches!(state.borrow().nav, Nav::Projects));
}

#[test]
fn discard_asks_before_touching_the_worktree() {
    let root = TempRoot::new("discard");
    let repo = modified(root.path());
    let (app, _controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("tab");
    app.press("down");
    app.press("d");
    let screen = app.render().text();
    assert!(screen.contains("Discard all changes"), "{screen}");
    assert!(screen.contains("enter confirm"), "{screen}");
    app.press("esc");
    assert_eq!(
        fs::read_to_string(repo.join("notes.txt")).expect("read notes"),
        "one\ntwo\n"
    );

    app.press("d");
    app.press("enter");
    assert_eq!(
        fs::read_to_string(repo.join("notes.txt")).expect("read notes"),
        "one\n"
    );
}

#[test]
fn stash_all_then_pop() {
    let root = TempRoot::new("stash");
    let repo = modified(root.path());
    let (app, _controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("S");
    assert!(git(&repo, &["stash", "list"]).contains("stash@{0}"));
    assert!(app.render().text().contains("stash@{0}"));

    app.press("down");
    app.press(":");
    app.type_text("pop");
    app.press("enter");
    let notes = fs::read_to_string(repo.join("notes.txt")).expect("read notes");
    let status = git(&repo, &["status", "--short"]);
    let stashes = git(&repo, &["stash", "list"]);
    assert_eq!(notes, "one\ntwo\n", "status:\n{status}stashes:\n{stashes}");
}

#[test]
fn branch_panel_checks_out_the_selected_branch() {
    let root = TempRoot::new("branch");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["branch", "feature"]);
    let (app, controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("b");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current branch"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature branch"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    app.press("space");
    assert!(app.wait_until(Duration::from_secs(2), || {
        git(&repo, &["branch", "--show-current"]).trim() == "feature"
    }));
    assert_eq!(git(&repo, &["branch", "--show-current"]).trim(), "feature");
}

#[test]
fn enter_starts_the_session_without_leaving_the_tui() {
    let root = TempRoot::new("launch");
    repo(root.path(), "alpha");
    let beta = repo(root.path(), "beta");
    let marker = root.path().join("session");
    let script = root.path().join("session.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", marker.display()),
    )
    .expect("write session script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod session script");

    // SAFETY: no other test reads or writes FP_SESSION.
    unsafe { std::env::set_var("FP_SESSION", &script) };
    let (app, _controller) = app_for(root.path());
    app.press("down");
    app.press("tab");
    app.press("tab");
    app.press("enter");

    assert!(!app.is_quitting());
    assert!(
        app.wait_until(Duration::from_secs(2), || marker.exists()),
        "session command did not run"
    );
    assert_eq!(
        fs::read_to_string(&marker).expect("read session marker"),
        beta.to_string_lossy()
    );
    // SAFETY: no other test reads or writes FP_SESSION.
    unsafe { std::env::remove_var("FP_SESSION") };
}

#[test]
fn project_actions_stop_the_session_without_leaving_the_tui() {
    let root = TempRoot::new("stop-session");
    let repo = repo(root.path(), "alpha");
    let marker = root.path().join("stopped");
    let script = root.path().join("stop.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", marker.display()),
    )
    .expect("write stop script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod stop script");

    // SAFETY: no other test reads or writes FP_STOP_SESSION.
    unsafe { std::env::set_var("FP_STOP_SESSION", &script) };
    let (app, _controller) = app_for(root.path());
    app.press("ctrl+k");
    app.type_text("stop session");
    app.press("enter");

    assert!(!app.is_quitting());
    assert!(
        app.wait_until(Duration::from_secs(2), || marker.exists()),
        "stop script did not run"
    );
    assert_eq!(
        fs::read_to_string(&marker).expect("read stop marker"),
        repo.to_string_lossy()
    );
    // SAFETY: no other test reads or writes FP_STOP_SESSION.
    unsafe { std::env::remove_var("FP_STOP_SESSION") };
}

#[test]
fn arrows_move_the_projects_while_the_filter_has_focus() {
    let root = TempRoot::new("filter-nav");
    repo(root.path(), "alpha");
    repo(root.path(), "beta");
    repo(root.path(), "gamma");
    let (app, controller) = app_for(root.path());

    app.press("down");
    assert_eq!(controller.state().borrow().project_sel, 1);
    app.press("up");
    assert_eq!(controller.state().borrow().project_sel, 0);

    app.type_text("ga");
    assert_eq!(controller.state().borrow().visible.len(), 1);
    assert_eq!(
        controller
            .state()
            .borrow()
            .selected_project()
            .unwrap()
            .label,
        "gamma"
    );

    app.press("esc");
    assert!(controller.state().borrow().filter.is_empty());
}

#[test]
fn palette_shows_actions_for_the_focused_panel_and_runs_one() {
    let root = TempRoot::new("palette");
    let repo = modified(root.path());
    let (app, controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    app.press("tab");
    app.press("down");
    app.press(":");
    {
        let state = controller.state();
        let state = state.borrow();
        let palette = state.palette.as_ref().expect("palette");
        let labels: Vec<&str> = palette
            .entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect();
        assert!(
            labels
                .iter()
                .any(|label| label.starts_with("stage notes.txt")),
            "{labels:?}"
        );
        assert!(
            !labels.iter().any(|label| label.starts_with("open session")),
            "{labels:?}"
        );
    }

    app.type_text("stage notes");
    app.press("enter");
    assert!(git(&repo, &["diff", "--cached", "--name-only"]).contains("notes.txt"));
    assert!(controller.state().borrow().palette.is_none());
}

#[test]
fn palette_from_projects_offers_the_session_and_closes_with_escape() {
    let root = TempRoot::new("palette-project");
    repo(root.path(), "alpha");
    let (app, controller) = app_for(root.path());

    app.press("ctrl+k");
    {
        let state = controller.state();
        let state = state.borrow();
        let palette = state.palette.as_ref().expect("palette");
        let labels: Vec<&str> = palette
            .entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect();
        assert!(
            labels.iter().any(|label| label.starts_with("open session")),
            "{labels:?}"
        );
        assert!(
            !labels.iter().any(|label| label.starts_with("stage ")),
            "{labels:?}"
        );
    }
    app.press("esc");
    assert!(controller.state().borrow().palette.is_none());

    app.type_text("be");
    assert_eq!(controller.state().borrow().filter, "be");
}

#[test]
fn cache_round_trips_and_preloads_the_list() {
    let root = TempRoot::new("cache");
    modified(root.path());
    let projects = fp::state::scan(root.path());
    fp::cache::save(root.path(), &projects);

    let cached = fp::cache::load(root.path());
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].label, "alpha");
    assert_eq!(cached[0].change_count(), projects[0].change_count());
    assert!(cached[0].last_commit > 0);

    let app = TestApp::new(160, 42);
    let _controller = Controller::new(&app, root.path().to_path_buf(), cached);
    let screen = app.render().text();
    assert!(screen.contains("alpha"), "{screen}");
    assert!(screen.contains("notes.txt"), "{screen}");
    assert!(!screen.contains("scanning"), "{screen}");

    fp::cache::clear(root.path());
}

#[test]
fn projects_sort_by_last_commit_descending() {
    let root = TempRoot::new("sort");
    repo(root.path(), "alpha");
    let zeta = repo(root.path(), "zeta");
    fs::write(zeta.join("notes.txt"), "newer\n").expect("write notes");
    git(&zeta, &["add", "."]);
    git_at(&zeta, &["commit", "-qm", "newer"], "2024-01-01T00:00:00Z");

    let projects = fp::state::scan(root.path());
    assert_eq!(projects[0].label, "zeta");
    assert_eq!(projects[1].label, "alpha");
    assert!(projects[0].last_commit > projects[1].last_commit);
}

#[test]
fn separator_sits_between_recent_and_old_projects() {
    let root = TempRoot::new("separator");
    repo(root.path(), "old");
    let recent = repo(root.path(), "recent");
    fs::write(recent.join("notes.txt"), "recent\n").expect("write notes");
    git(&recent, &["add", "."]);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    git_at(
        &recent,
        &["commit", "-qm", "recent"],
        &format!("@{now} +0000"),
    );

    let (app, controller) = app_for(root.path());
    assert_eq!(
        controller
            .state()
            .borrow()
            .selected_project()
            .expect("selected")
            .label,
        "recent"
    );
    let screen = app.render().text();
    assert!(screen.lines().any(|line| line.contains('─')), "{screen}");

    app.press("down");
    assert_eq!(
        controller
            .state()
            .borrow()
            .selected_project()
            .expect("selected")
            .label,
        "old"
    );
    app.press("up");
    assert_eq!(
        controller
            .state()
            .borrow()
            .selected_project()
            .expect("selected")
            .label,
        "recent"
    );
}

#[test]
fn commits_carry_author_initials_and_branch() {
    let root = TempRoot::new("commit-meta");
    let repo = repo(root.path(), "alpha");
    let branch = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string();
    let commits = fp::git::commits(&repo).expect("commits");
    assert_eq!(commits[0].initials, "TE");
    assert_eq!(commits[0].subject, "init");
    assert_eq!(commits[0].branch.as_deref(), Some(branch.as_str()));
    assert!(commits[0].hash.len() <= 8 && !commits[0].hash.is_empty());
}

#[test]
fn filter_actions_do_not_type_into_the_query() {
    let root = TempRoot::new("filter-actions");
    repo(root.path(), "alpha");
    let (app, controller) = app_for(root.path());

    app.press("ctrl+p");
    assert!(controller.state().borrow().filter.is_empty());
    app.press("shift+p");
    assert!(controller.state().borrow().filter.is_empty());
    app.press("ctrl+f");
    assert!(controller.state().borrow().filter.is_empty());
}

#[test]
fn history_selects_stashes_and_commits() {
    let root = TempRoot::new("history");
    let repo = modified(root.path());
    git(&repo, &["stash", "push", "-u", "-m", "wip"]);
    let (app, controller) = app_for(root.path());

    app.press("tab");
    app.press("tab");
    {
        let state = controller.state();
        let state = state.borrow();
        assert!(state.history_len() >= 3);
        assert!(state.working_tree_selected());
        assert!(state.selected_stash().is_none());
    }

    app.press("down");
    settle_preview(&app, &controller);
    assert!(controller.state().borrow().selected_stash().is_some());
    let screen = app.render().text();
    assert!(screen.contains("Files · stash@{0}"), "{screen}");
    assert!(screen.contains("Diff · notes.txt"), "{screen}");
    assert!(screen.contains("two"), "{screen}");
    app.press("down");
    settle_preview(&app, &controller);
    assert!(controller.state().borrow().selected_stash().is_none());
    app.press("up");
    settle_preview(&app, &controller);
    assert!(controller.state().borrow().selected_stash().is_some());
    app.press("enter");
    let stashes = git(&repo, &["stash", "list"]);
    assert!(stashes.contains("wip"), "{stashes}");

    app.press("ctrl+k");
    {
        let state = controller.state();
        let state = state.borrow();
        let palette = state.palette.as_ref().expect("palette");
        let labels: Vec<&str> = palette
            .entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect();
        assert!(
            labels
                .iter()
                .any(|label| label.starts_with("pop stash@{0}")),
            "{labels:?}"
        );
        assert!(
            !labels
                .iter()
                .any(|label| label.starts_with("pop stash@{1}")),
            "{labels:?}"
        );
    }
    app.press("esc");
}

#[test]
fn clicking_history_rows_selects_them() {
    let root = TempRoot::new("history-click");
    let repo = modified(root.path());
    git(&repo, &["stash", "push", "-u", "-m", "wip"]);
    let (app, controller) = app_for(root.path());

    let screen = app.render().text();
    let stash_y = screen
        .lines()
        .position(|line| line.contains("stash@{0}"))
        .expect("stash row") as u16;
    let commit_y = screen
        .lines()
        .position(|line| line.contains("init"))
        .expect("commit row") as u16;

    app.mouse(MouseEventKind::Down(MouseButton::Left), 40, stash_y);
    assert!(controller.state().borrow().selected_stash().is_some());
    app.mouse(MouseEventKind::Up(MouseButton::Left), 40, stash_y);
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Files · stash@{0}"), "{screen}");
    assert!(screen.contains("Diff · notes.txt"), "{screen}");

    app.click(40, commit_y);
    assert!(controller.state().borrow().selected_stash().is_none());
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Diff · notes.txt"), "{screen}");

    app.click(40, stash_y);
    assert!(controller.state().borrow().selected_stash().is_some());
}

#[test]
fn review_branch_shows_the_pr_diff() {
    let root = TempRoot::new("review");
    let repo = repo(root.path(), "alpha");
    let base = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string();
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("notes.txt"), "one\nfeature line\n").expect("write notes");
    fs::write(repo.join("new.txt"), "new\n").expect("write new");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", &base]);

    let (app, controller) = app_for(root.path());
    app.press("tab");

    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    app.press("ctrl+v");

    assert!(matches!(controller.state().borrow().nav, Nav::Review));
    let screen = app.render().text();
    assert!(screen.contains("review"), "{screen}");
    assert!(screen.contains(&format!("{base}...feature")), "{screen}");
    assert!(
        screen.contains("new.txt") || screen.contains("notes.txt"),
        "{screen}"
    );
    {
        let state = controller.state();
        let state = state.borrow();
        let review = state.review.as_ref().expect("review");
        assert!(
            review.diff.contains("+new") || review.diff.contains("feature line"),
            "{}",
            review.diff
        );
    }

    app.press("esc");
    assert!(matches!(controller.state().borrow().nav, Nav::Projects));
    assert!(!controller.state().borrow().branches.is_empty());
}

#[test]
fn clicking_a_project_focuses_the_filter() {
    let root = TempRoot::new("project-click");
    repo(root.path(), "alpha");
    repo(root.path(), "beta");
    let (app, controller) = app_for(root.path());

    app.press("tab");
    let screen = app.render().text();
    let y = screen
        .lines()
        .position(|line| line.contains("beta") && line.contains("main"))
        .expect("beta row") as u16;
    app.click(3, y);
    app.type_text("a");
    assert_eq!(controller.state().borrow().filter, "a");
}

#[test]
fn tab_focuses_the_branches_panel() {
    let root = TempRoot::new("branches-shortcut");
    repo(root.path(), "alpha");
    let (app, controller) = app_for(root.path());

    app.press("tab");
    assert!(matches!(controller.state().borrow().nav, Nav::Projects));
    assert!(!controller.state().borrow().branches.is_empty());
    assert!(app.render().text().contains("Branches"));
}

#[test]
fn changes_are_a_compacted_tree_and_stage_by_directory() {
    let root = TempRoot::new("tree");
    let repo = repo(root.path(), "alpha");
    fs::create_dir_all(repo.join("src/deep/inner")).expect("src dirs");
    fs::create_dir_all(repo.join("docs")).expect("docs dir");
    fs::write(repo.join("src/deep/inner/b.rs"), "one\n").expect("write b");
    fs::write(repo.join("docs/readme.md"), "doc\n").expect("write readme");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "init"]);
    fs::write(repo.join("src/deep/inner/b.rs"), "one\ntwo\n").expect("modify b");
    fs::write(repo.join("docs/readme.md"), "doc\nmore\n").expect("modify readme");

    let (app, _controller) = app_for(root.path());
    let screen = app.render().text();
    assert!(screen.contains("src/deep/inner"), "{screen}");
    assert!(!screen.contains("Staged"), "{screen}");

    app.press("tab");
    app.press("tab");
    app.press("space");
    let staged = git(&repo, &["diff", "--cached", "--name-only"]);
    assert!(staged.contains("docs/readme.md"), "{staged}");
    assert!(!staged.contains("b.rs"), "{staged}");
    let screen = app.render().text();
    assert!(screen.contains("●M"), "{screen}");
}

#[test]
fn history_shows_commit_diff_when_not_on_the_working_tree() {
    let root = TempRoot::new("history-diff");
    modified(root.path());
    let (app, controller) = app_for(root.path());

    let screen = app.render().text();
    assert!(screen.contains("Working tree"), "{screen}");
    assert!(screen.contains("new"), "{screen}");

    app.press("tab");
    app.press("tab");
    app.press("down");
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Diff · notes.txt"), "{screen}");
    assert!(!screen.contains("two"), "{screen}");
    assert!(screen.contains("one"), "{screen}");

    app.press("up");
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Diff · fresh.txt"), "{screen}");
    assert!(screen.contains("new"), "{screen}");
}

#[test]
fn review_files_use_a_compacted_tree() {
    let root = TempRoot::new("review-tree");
    let repo = repo(root.path(), "alpha");
    let base = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string();
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::create_dir_all(repo.join("src/deep/inner")).expect("review dirs");
    fs::write(repo.join("src/deep/inner/b.php"), "new\n").expect("write b");
    fs::write(repo.join("new.txt"), "new\n").expect("write new");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", &base]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    app.press("ctrl+v");

    let screen = app.render().text();
    assert!(screen.contains("src/deep/inner/"), "{screen}");
    assert!(screen.contains("b.php"), "{screen}");
    assert!(!screen.contains("src/deep/inner/b.php"), "{screen}");
}

#[test]
fn branches_show_the_selected_branch_commits() {
    let root = TempRoot::new("branch-commits");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("feature.txt"), "feature\n").expect("write feature");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", "main"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let screen = app.render().text();
    assert!(
        screen.contains("main") && screen.contains("feature"),
        "{screen}"
    );
    assert!(!screen.contains("feature work"), "{screen}");

    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    assert!(app.wait_until(Duration::from_secs(2), || {
        let state = controller.state();
        let state = state.borrow();
        !state.branch_loading && !state.branch_commits.is_empty()
    }));
    let screen = app.render().text();
    assert!(screen.contains("History"), "{screen}");
    assert!(screen.contains("feature work"), "{screen}");
}

#[test]
fn branch_commits_show_more_than_ten() {
    let root = TempRoot::new("branch-many");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["checkout", "-qb", "feature"]);
    for index in 0..12 {
        fs::write(repo.join("work.txt"), format!("{index}\n")).expect("write work");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", &format!("branch commit {index}")]);
    }
    git(&repo, &["checkout", "-q", "main"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    assert!(app.wait_until(Duration::from_secs(2), || {
        let state = controller.state();
        let state = state.borrow();
        !state.branch_loading && state.branch_commits.len() >= 12
    }));
    let screen = app.render().text();
    let shown = screen
        .lines()
        .filter(|line| line.contains("branch commit"))
        .count();
    assert!(shown >= 10, "{screen}");
}

#[test]
fn focus_marker_follows_the_focused_pane() {
    let root = TempRoot::new("focus-marker");
    modified(root.path());
    let (app, _controller) = app_for(root.path());

    let screen = app.render().text();
    assert!(screen.contains("▌ Projects"), "{screen}");
    app.press("tab");
    let screen = app.render().text();
    assert!(screen.contains("Branches Local   Remote"), "{screen}");
    app.press("tab");
    let screen = app.render().text();
    assert!(screen.contains("▌ History"), "{screen}");
    assert!(!screen.contains("Remote"), "{screen}");
    app.press("tab");
    let screen = app.render().text();
    assert!(screen.contains("▌ Changes"), "{screen}");
    app.press("tab");
    let screen = app.render().text();
    assert!(screen.contains("▌ Diff"), "{screen}");
}

#[test]
fn list_prints_projects_for_rex() {
    let root = TempRoot::new("list");
    repo(root.path(), "alpha");
    let output = Command::new(env!("CARGO_BIN_EXE_fp"))
        .arg("--list")
        .env("FP_ROOT", root.path())
        .output()
        .expect("run fp --list");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("alpha\talpha\tmain\t0\t"), "{stdout}");
}

#[test]
fn help_prints_usage_without_opening_the_tui() {
    let output = Command::new(env!("CARGO_BIN_EXE_fp"))
        .arg("--help")
        .output()
        .expect("run fp --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("USAGE"), "{stdout}");
    assert!(stdout.contains("--list"), "{stdout}");
    assert!(stdout.contains("tab-separated"), "{stdout}");
}

fn fp_cli(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_fp"))
        .args(args)
        .env("FP_ROOT", root)
        .output()
        .expect("run fp");
    assert!(
        output.status.success(),
        "fp {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn agent_context_lists_changes_commits_and_stashes() {
    let root = TempRoot::new("agent-context");
    let repo = modified(root.path());
    git(&repo, &["stash", "push", "-u", "-m", "wip"]);

    let context = fp_cli(root.path(), &["context", repo.to_str().expect("repo path")]);
    assert!(context.contains("\"branch\":\"main\""), "{context}");
    assert!(context.contains("\"stashes\":[{"), "{context}");
    assert!(context.contains("\"subject\":\"init\""), "{context}");
    assert!(context.contains("\"clean\":true"), "{context}");

    let listed = fp_cli(root.path(), &["--list", "--json"]);
    assert!(listed.contains("\"label\":\"alpha\""), "{listed}");
}

#[test]
fn agent_review_diff_log_and_refs_emit_json() {
    let root = TempRoot::new("agent-git");
    let repo = repo(root.path(), "alpha");
    let base = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string();
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("new.txt"), "new\n").expect("write new");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", &base]);
    fs::write(repo.join("notes.txt"), "changed\n").expect("write notes");
    git(&repo, &["add", "notes.txt"]);

    let path = repo.to_str().expect("repo path");
    let review = fp_cli(
        root.path(),
        &[
            "review", path, "--base", &base, "--head", "feature", "--patch",
        ],
    );
    assert!(review.contains("\"path\":\"new.txt\""), "{review}");
    assert!(review.contains("\"status\":\"A\""), "{review}");
    assert!(review.contains("\"additions\":1"), "{review}");
    assert!(review.contains("\"patch\":\"diff --git"), "{review}");

    let diff = fp_cli(
        root.path(),
        &["diff", path, "--staged", "--file", "notes.txt"],
    );
    assert!(diff.contains("\"staged_only\":true"), "{diff}");
    assert!(diff.contains("\"path\":\"notes.txt\""), "{diff}");
    assert!(diff.contains("\"patch\":\"diff --git"), "{diff}");

    let log = fp_cli(root.path(), &["log", path, "-n", "1"]);
    assert!(log.contains("\"subject\":\"init\""), "{log}");
    assert!(log.contains("\"author\":\"Test\""), "{log}");

    let branches = fp_cli(root.path(), &["branches", path]);
    assert!(branches.contains("\"name\":\"feature\""), "{branches}");
    assert!(branches.contains("\"current\":true"), "{branches}");

    let stashes = fp_cli(root.path(), &["stashes", path]);
    assert_eq!(stashes.trim(), "[]");
}

#[test]
fn history_shows_pipeline_state_for_commits() {
    let root = TempRoot::new("pipeline");
    modified(root.path());
    let (app, controller) = app_for(root.path());
    let commit = {
        let state = controller.state();
        let state = state.borrow();
        state.commits[0].clone()
    };
    controller.state().borrow_mut().pipelines.insert(
        commit.sha.clone(),
        Pipeline {
            id: 42,
            status: "success".to_string(),
            sha: commit.sha.clone(),
            web_url: "https://gitlab.test/jobs/42".to_string(),
        },
    );

    app.press("tab");
    app.press("tab");
    let screen = app.render().text();
    let line = screen
        .lines()
        .find(|line| line.contains(&commit.hash))
        .expect("commit row");
    assert!(line.contains('✓'), "{screen}");

    app.press("down");
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("CI #42 success"), "{screen}");
}

#[test]
fn commit_preview_shows_message_stats_and_each_file() {
    let root = TempRoot::new("commit-preview");
    let repo = repo(root.path(), "alpha");
    fs::write(repo.join("a.rs"), "fn a() {}\n").expect("write a");
    fs::write(repo.join("b.rs"), "fn b() {}\n").expect("write b");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "init"]);
    fs::write(repo.join("a.rs"), "fn a() { println!(\"a\"); }\n").expect("modify a");
    fs::write(repo.join("b.rs"), "fn b() { println!(\"b\"); }\n").expect("modify b");
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "commit",
            "-qm",
            "feat: two files",
            "-m",
            "This is the commit body.",
        ],
    );

    let (app, controller) = app_for(root.path());
    app.press("tab");
    app.press("tab");
    app.press("down");
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Files · "), "{screen}");
    assert!(screen.contains("feat: two files"), "{screen}");
    assert!(screen.contains("This is the commit body."), "{screen}");
    assert!(screen.contains("2 files · +"), "{screen}");
    assert!(screen.contains("Diff · a.rs"), "{screen}");

    app.press("tab");
    app.press("down");
    settle_preview(&app, &controller);
    let screen = app.render().text();
    assert!(screen.contains("Diff · b.rs"), "{screen}");
}

#[test]
fn history_loads_more_commits_when_scrolling_past_twenty() {
    let root = TempRoot::new("history-more");
    let repo = repo(root.path(), "alpha");
    for index in 0..65 {
        fs::write(repo.join("work.txt"), format!("{index}\n")).expect("write work");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", &format!("commit {index:02}")]);
    }

    let (app, controller) = app_for(root.path());
    app.press("tab");
    app.press("tab");
    for _ in 0..52 {
        app.press("down");
    }
    assert!(app.wait_until(Duration::from_secs(3), || {
        controller.state().borrow().commits.len() > 60
    }));
    for _ in 0..13 {
        app.press("down");
    }
    assert_eq!(controller.state().borrow().history_sel, 65);
    let screen = app.render().text();
    assert!(screen.contains("commit 00"), "{screen}");
}

#[test]
fn staging_a_file_does_not_reorder_the_change_tree() {
    let root = TempRoot::new("stable-order");
    modified(root.path());
    let (app, controller) = app_for(root.path());

    let paths = |controller: &Controller| {
        let state = controller.state();
        let state = state.borrow();
        state
            .change_nodes()
            .iter()
            .filter_map(|node| match node {
                fp::state::PathNode::File { row, .. } => Some(state.files[*row].path.clone()),
                _ => None,
            })
            .collect::<Vec<String>>()
    };
    let before = paths(&controller);

    app.press("tab");
    app.press("tab");
    app.press("space");

    assert_eq!(before, paths(&controller));
}

#[test]
fn branches_panel_shows_four_rows_and_scrolls() {
    let root = TempRoot::new("branch-panel");
    let repo = repo(root.path(), "alpha");
    for name in ["feature", "one", "two", "three", "four"] {
        git(&repo, &["branch", name]);
    }

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let screen = app.render().text();
    let start = screen
        .lines()
        .position(|line| line.contains("▌ Branches"))
        .expect("branches label");
    let end = screen
        .lines()
        .position(|line| line.contains("History"))
        .expect("history label");
    assert!(end > start);
    assert!(end - start <= 7, "{screen}");

    let count = controller.state().borrow().branches.len();
    for _ in 0..count.saturating_sub(1) {
        app.press("down");
    }
    assert_eq!(
        controller.state().borrow().branch_sel,
        count.saturating_sub(1)
    );

    app.press("esc");
    app.press("ctrl+v");
    assert!(matches!(controller.state().borrow().nav, Nav::Review));
}

#[test]
fn remote_tab_lists_and_checks_out_remote_branches() {
    let root = TempRoot::new("remote-branches");
    let repo = repo_with_remote(root.path(), "alpha");
    git(&repo, &["checkout", "-qb", "feature/remote"]);
    fs::write(repo.join("remote.txt"), "remote\n").expect("write remote");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "remote work"]);
    git(&repo, &["push", "-q", "-u", "origin", "feature/remote"]);
    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["branch", "-q", "-D", "feature/remote"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let screen = app.render().text();
    assert!(
        screen.contains("Local") && screen.contains("Remote"),
        "{screen}"
    );

    app.press("]");
    assert_eq!(controller.state().borrow().branch_tab, BranchTab::Remote);
    assert!(app.wait_until(Duration::from_secs(2), || {
        let state = controller.state();
        let state = state.borrow();
        state
            .branch_commits
            .iter()
            .any(|commit| commit.subject == "remote work")
    }));
    let screen = app.render().text();
    assert!(screen.contains("origin/feature/remote"), "{screen}");
    assert!(screen.contains("remote work"), "{screen}");

    app.press("space");
    assert!(app.wait_until(Duration::from_secs(2), || {
        let state = controller.state();
        let state = state.borrow();
        state.branch_tab == BranchTab::Local
            && state
                .branches
                .iter()
                .any(|branch| branch.current && branch.name == "feature/remote")
    }));
    assert_eq!(
        git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
        "feature/remote"
    );
    assert_eq!(
        git(
            &repo,
            &["rev-parse", "--abbrev-ref", "feature/remote@{upstream}"]
        )
        .trim(),
        "origin/feature/remote"
    );

    app.press("[");
    assert_eq!(controller.state().borrow().branch_tab, BranchTab::Remote);
    app.press("[");
    assert_eq!(controller.state().borrow().branch_tab, BranchTab::Local);
}

#[test]
fn typing_v_in_the_filter_does_not_start_review() {
    let root = TempRoot::new("filter-v");
    repo(root.path(), "alpha");
    let (app, controller) = app_for(root.path());

    app.type_text("v");
    assert_eq!(controller.state().borrow().filter, "v");
    assert!(matches!(controller.state().borrow().nav, Nav::Projects));
}

#[test]
fn bang_runs_a_command_in_the_project_directory() {
    let root = TempRoot::new("bang-command");
    let repo = modified(root.path());
    let (app, _controller) = app_for(root.path());

    app.press("!");
    app.type_text("printf ran > made.txt");
    app.press("enter");

    assert_eq!(
        fs::read_to_string(repo.join("made.txt")).expect("read command output"),
        "ran"
    );
}

#[test]
fn branch_panel_merges_the_selected_branch() {
    let root = TempRoot::new("branch-merge");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("feature.txt"), "feature\n").expect("write feature");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", "main"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    app.press("ctrl+m");
    assert!(matches!(
        controller.state().borrow().prompt,
        Some(fp::state::Prompt::SquashCommit)
    ));
    assert!(app.render().text().contains("merge feature into main"));
    app.press("enter");

    assert_eq!(
        fs::read_to_string(repo.join("feature.txt")).expect("merged file"),
        "feature\n"
    );
    assert_eq!(
        git(&repo, &["log", "-1", "--pretty=%s"]).trim(),
        "merge feature into main"
    );
}

#[test]
fn branch_panel_creates_a_local_branch() {
    let root = TempRoot::new("branch-new");
    let repo = repo(root.path(), "alpha");

    let (app, controller) = app_for(root.path());
    app.press("tab");
    app.press("b");
    app.type_text("feature");
    app.press("enter");

    assert!(git(&repo, &["branch", "--format=%(refname:short)"]).contains("feature"));
    let state = controller.state();
    let state = state.borrow();
    assert!(state.branches.iter().any(|branch| branch.name == "feature"));
    assert!(
        state
            .branches
            .iter()
            .any(|branch| branch.name == "feature" && branch.current)
    );
}

#[test]
fn branch_panel_deletes_the_selected_branch() {
    let root = TempRoot::new("branch-delete");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("feature.txt"), "feature\n").expect("write feature");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["merge", "-q", "--no-ff", "-m", "merge feature", "feature"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let (current, feature) = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let key = if feature < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(feature) {
        app.press(key);
    }
    app.press("D");
    assert!(app.render().text().contains("Delete branch feature?"));
    app.press("enter");

    let state = controller.state();
    let state = state.borrow();
    assert!(state.branches.iter().all(|branch| branch.name != "feature"));
}

#[test]
fn ctrl_space_marks_a_persistent_base_and_merges_into_it() {
    let root = TempRoot::new("base-branch");
    let repo = repo(root.path(), "alpha");
    git(&repo, &["branch", "develop"]);
    git(&repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("feature.txt"), "feature\n").expect("write feature");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "feature work"]);
    git(&repo, &["checkout", "-q", "main"]);

    let (app, controller) = app_for(root.path());
    app.press("tab");
    let positions = {
        let state = controller.state();
        let state = state.borrow();
        (
            state
                .branches
                .iter()
                .position(|branch| branch.current)
                .expect("current"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "develop")
                .expect("develop"),
            state
                .branches
                .iter()
                .position(|branch| branch.name == "feature")
                .expect("feature"),
        )
    };
    let (current, develop, feature) = positions;
    let key = if develop < current { "k" } else { "j" };
    for _ in 0..current.abs_diff(develop) {
        app.press(key);
    }
    app.press("ctrl+space");
    assert_eq!(
        controller.state().borrow().base_branch.as_deref(),
        Some("develop")
    );
    assert_eq!(
        git(&repo, &["config", "--get", "fp.baseBranch"]).trim(),
        "develop"
    );

    let key = if feature < develop { "k" } else { "j" };
    for _ in 0..develop.abs_diff(feature) {
        app.press(key);
    }
    app.press("ctrl+v");
    assert_eq!(
        controller
            .state()
            .borrow()
            .review
            .as_ref()
            .expect("review")
            .base,
        "develop"
    );

    app.press("esc");
    app.press("ctrl+m");
    assert!(matches!(
        controller.state().borrow().prompt,
        Some(fp::state::Prompt::SquashCommit)
    ));
    app.press("enter");
    assert_eq!(git(&repo, &["branch", "--show-current"]).trim(), "develop");
    assert_eq!(
        fs::read_to_string(repo.join("feature.txt")).expect("merged file"),
        "feature\n"
    );
}
