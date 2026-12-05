use fp::controller::Controller;
use opentui::prelude::*;
use std::path::PathBuf;

fn project_root() -> PathBuf {
    match std::env::var_os("FP_ROOT") {
        Some(root) => PathBuf::from(root),
        None => {
            let home = std::env::var_os("HOME").expect("HOME is not set");
            PathBuf::from(home).join("source")
        }
    }
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--list") {
        list_projects();
        return Ok(());
    }

    let mut options = AppOptions::default()
        .with_theme(fp::ui::theme())
        .with_title("fp");
    options.palette_size = 16;
    let app = App::new(options)?;
    let root = project_root();
    let cached = fp::cache::load(&root);
    let controller = Controller::new(&app, root, cached);
    controller.start();
    app.run()?;

    Ok(())
}

fn list_projects() {
    let mut projects = fp::state::scan(&project_root());
    projects.sort_by(|a, b| {
        b.last_commit
            .cmp(&a.last_commit)
            .then_with(|| a.label.cmp(&b.label))
    });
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
