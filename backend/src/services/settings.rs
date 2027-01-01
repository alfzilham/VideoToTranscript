//! The few choices the user makes in the app, kept in `settings.json`.
use std::{path::PathBuf, sync::Mutex};

use serde_json::{json, Value};

use super::device::{choose, Gpu};

pub struct Settings {
    file: PathBuf,
    pub gpus: Vec<Gpu>,
    device: Mutex<String>,
}

impl Settings {
    /// `VTT_DEVICE` wins over the saved choice.
    pub fn load(file: PathBuf, gpus: Vec<Gpu>) -> Self {
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .and_then(|value| value["device"].as_str().map(String::from));
        let device = std::env::var("VTT_DEVICE")
            .ok()
            .or(saved)
            .unwrap_or_else(|| "auto".into());
        Self {
            file,
            gpus,
            device: Mutex::new(device),
        }
    }

    pub fn device(&self) -> String {
        self.device
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_device(&self, device: &str) -> std::io::Result<()> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &self.file,
            serde_json::to_vec_pretty(&json!({ "device": device }))?,
        )?;
        *self.device.lock().unwrap_or_else(|p| p.into_inner()) = device.to_string();
        Ok(())
    }

    /// The GPU to use for the next job; `None` means the CPU.
    pub fn gpu(&self) -> Option<usize> {
        choose(&self.device(), &self.gpus)
    }
}
