use crate::state::Project;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 7] = b"FPSTAT2";

fn path_for(root: &Path) -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".cache"),
    };
    let mut hasher = DefaultHasher::new();
    root.hash(&mut hasher);
    Some(
        base.join("fp")
            .join(format!("status-{:016x}.cache", hasher.finish())),
    )
}

/// Projects and their raw status from the previous scan, so the picker opens full.
pub fn load(root: &Path) -> Vec<Project> {
    let Some(path) = path_for(root) else {
        return Vec::new();
    };
    let Ok(bytes) = fs::read(&path) else {
        return Vec::new();
    };
    let mut cursor = Cursor::new(bytes);
    let mut magic = [0u8; 7];
    if cursor.read_exact(&mut magic).is_err() || &magic != MAGIC {
        return Vec::new();
    }
    let mut projects = Vec::new();
    while let (Some(repo), Some(raw)) = (read_string(&mut cursor), read_string(&mut cursor)) {
        let Some(last_commit) = read_i64(&mut cursor) else {
            break;
        };
        let repo = PathBuf::from(repo);
        if repo.is_dir() {
            projects.push(Project::from_raw(repo, root, raw, last_commit));
        }
    }
    projects.sort_by(|a, b| {
        b.last_commit
            .cmp(&a.last_commit)
            .then_with(|| a.label.cmp(&b.label))
    });
    projects
}

pub fn save(root: &Path, projects: &[Project]) {
    let Some(path) = path_for(root) else { return };
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    for project in projects {
        if project.raw.is_empty() {
            continue;
        }
        let repo = project.path.to_string_lossy();
        out.extend_from_slice(&(repo.len() as u32).to_le_bytes());
        out.extend_from_slice(repo.as_bytes());
        out.extend_from_slice(&(project.raw.len() as u32).to_le_bytes());
        out.extend_from_slice(project.raw.as_bytes());
        out.extend_from_slice(&project.last_commit.to_le_bytes());
    }
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, &out).is_err() {
        return;
    }
    let _ = fs::rename(&tmp, &path);
}

pub fn clear(root: &Path) {
    if let Some(path) = path_for(root) {
        let _ = fs::remove_file(path);
    }
}

fn read_i64(cursor: &mut Cursor<Vec<u8>>) -> Option<i64> {
    let mut bytes = [0u8; 8];
    cursor.read_exact(&mut bytes).ok()?;
    Some(i64::from_le_bytes(bytes))
}

fn read_string(cursor: &mut Cursor<Vec<u8>>) -> Option<String> {
    let mut size = [0u8; 4];
    cursor.read_exact(&mut size).ok()?;
    let size = u32::from_le_bytes(size);
    if size > 16 * 1024 * 1024 {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    cursor.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}
