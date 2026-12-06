mod cli;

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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return match cli::run(&args) {
            Ok(()) => Ok(()),
            Err(cli::CliError::Usage(message)) => {
                eprintln!("fp: {message}\n\nRun `fp --help` for usage.");
                std::process::exit(2);
            }
            Err(cli::CliError::Failure(message)) => {
                eprintln!("fp: {message}");
                std::process::exit(1);
            }
        };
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
