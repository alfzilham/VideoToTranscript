//! Finished downloads on disk: `<root>/<date>/<job_id>/manifest.json` (the legacy layout).
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
}

fn load(directory: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).ok()?).ok()
}

/// Write through a temporary file so readers never see half a document.
pub fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(temporary, path)
}

impl Library {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn subfolders(path: &Path) -> impl Iterator<Item = PathBuf> {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            // Links are not followed, so nothing outside the root is listed.
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .map(|entry| entry.path())
    }

    pub fn directory(&self, job_id: &str) -> Option<PathBuf> {
        let id = uuid::Uuid::parse_str(job_id).ok()?.to_string();
        Self::subfolders(&self.root)
            .map(|day| day.join(&id))
            .find(|dir| dir.is_dir())
    }

    pub fn save(&self, directory: &Path, manifest: &Value) -> std::io::Result<()> {
        write_json(&directory.join("manifest.json"), manifest)
    }

    pub fn read(&self, job_id: &str) -> Option<(Value, PathBuf)> {
        let directory = self.directory(job_id)?;
        let manifest = load(&directory)?;
        (manifest["job_id"] == job_id).then_some((manifest, directory))
    }

    /// The media file of a finished job, only if it really is inside the job folder.
    pub fn media(&self, job_id: &str) -> Option<(PathBuf, Value)> {
        let (manifest, directory) = self.read(job_id)?;
        let relative = Path::new(manifest["relative_path"].as_str()?);
        let mut parts = relative.components();
        let (Some(Component::Normal(name)), None) = (parts.next(), parts.next()) else {
            return None;
        };
        let path = directory.join(name);
        let inside = path.canonicalize().ok()?.parent()? == directory.canonicalize().ok()?;
        (inside && path.is_file()).then_some((path, manifest))
    }

    /// Finished downloads, newest first.
    pub fn list(&self) -> Vec<Value> {
        let mut items: Vec<Value> = Self::subfolders(&self.root)
            .flat_map(|day| Self::subfolders(&day).collect::<Vec<_>>())
            .filter_map(|dir| load(&dir))
            .filter(|manifest| manifest["status"] == "done")
            .collect();
        items.sort_by(|a, b| b["completed_at"].as_str().cmp(&a["completed_at"].as_str()));
        items
    }
}
