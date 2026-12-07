//! Where Ferry keeps its files.

use std::path::PathBuf;

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct Paths {
    /// Database, tools and artwork cache live under here.
    pub data_dir: PathBuf,
    pub db: PathBuf,
    pub tools_dir: PathBuf,
    pub art_dir: PathBuf,
    /// Library location used until the user picks another one.
    pub default_library: PathBuf,
}

impl Paths {
    /// Standard per-user locations. Setting `FERRY_DATA_DIR` moves everything
    /// (including the default library) under that folder, which keeps tests
    /// and experiments away from the real profile.
    pub fn discover() -> Result<Self> {
        if let Some(dir) = std::env::var_os("FERRY_DATA_DIR") {
            let dir = PathBuf::from(dir);
            let library = dir.join("library");
            let mut paths = Self::at(dir, library)?;
            // A throw-away profile can borrow tools that are already
            // installed instead of downloading its own.
            if let Some(tools) = std::env::var_os("FERRY_TOOLS_DIR") {
                paths.tools_dir = PathBuf::from(tools);
            }
            return Ok(paths);
        }
        let base = dirs::data_local_dir().context("could not find the local app-data folder")?;
        let library = dirs::audio_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Music")))
            .context("could not find the Music folder")?
            .join("Ferry");
        Self::at(base.join("Ferry"), library)
    }

    pub fn at(data_dir: PathBuf, default_library: PathBuf) -> Result<Self> {
        let paths = Paths {
            db: data_dir.join("ferry.db"),
            tools_dir: data_dir.join("tools"),
            art_dir: data_dir.join("art"),
            data_dir,
            default_library,
        };
        for dir in [&paths.data_dir, &paths.tools_dir, &paths.art_dir] {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
        }
        Ok(paths)
    }
}
