//! Small generated test media.
#![allow(dead_code)]
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub fn ffmpeg(args: &[&str], dir: &Path) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .current_dir(dir)
        .status()
        .expect("ffmpeg on PATH");
    assert!(status.success());
}

/// A two second 160x90 H.264 + AAC clip.
pub fn video(dir: &Path, name: &str) -> PathBuf {
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x90:rate=10:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            name,
        ],
        dir,
    );
    dir.join(name)
}
