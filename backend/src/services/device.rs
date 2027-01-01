//! Which processor runs the speech model.
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Gpu {
    pub index: usize,
    pub name: String,
    pub vram_mb: u64,
}

pub fn list() -> Vec<Gpu> {
    #[cfg(feature = "vulkan")]
    {
        whisper_rs::vulkan::list_devices()
            .into_iter()
            .map(|d| Gpu {
                index: d.id.max(0) as usize,
                name: d.name,
                vram_mb: d.vram.total as u64 / (1024 * 1024),
            })
            .collect()
    }
    #[cfg(not(feature = "vulkan"))]
    Vec::new()
}

/// Integrated graphics share system memory, so their size says little; go by name first.
fn is_discrete(name: &str) -> bool {
    [
        "NVIDIA",
        "GeForce",
        "Quadro",
        "Radeon RX",
        "Radeon Pro",
        "Arc(TM) A",
        "Arc A",
    ]
    .iter()
    .any(|mark| name.contains(mark))
}

/// The GPU for a setting of `auto`, `cpu` or a GPU index; `None` means the CPU.
pub fn choose(setting: &str, gpus: &[Gpu]) -> Option<usize> {
    if setting == "cpu" {
        return None;
    }
    let wanted = setting
        .parse::<usize>()
        .ok()
        .filter(|i| gpus.iter().any(|g| g.index == *i));
    wanted.or_else(|| {
        gpus.iter()
            .max_by_key(|g| (is_discrete(&g.name), g.vram_mb))
            .map(|g| g.index)
    })
}

pub fn valid_setting(setting: &str) -> bool {
    matches!(setting, "auto" | "cpu") || setting.parse::<usize>().is_ok()
}
