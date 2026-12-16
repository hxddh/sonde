//! Where sonde keeps its files.
//!
//! - configuration: `$SONDE_CONFIG_DIR`, else `$XDG_CONFIG_HOME/sonde`,
//!   else `~/.config/sonde` on Linux and `~/Library/Application Support/sonde`
//!   on macOS (`config.toml`);
//! - data (request log database, scan cache, probe runs, audit log, plans, runs):
//!   `$SONDE_DATA_DIR`, else the platform's data directory (`~/.local/share/sonde`,
//!   `~/Library/Application Support/sonde`);
//! - exports and downloads: `exports/` and `downloads/` under the data
//!   directory unless the settings name others.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        Paths::of_env(true)
    }

    /// The platform's directories, as sonde takes them with neither
    /// `SONDE_CONFIG_DIR` nor `SONDE_DATA_DIR` set: what a command line need
    /// not name (`verify` names any other).
    pub fn platform() -> Paths {
        Paths::of_env(false)
    }

    fn of_env(own: bool) -> Paths {
        let var = |k: &str| own.then(|| std::env::var_os(k)).flatten();
        let config_dir = var("SONDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(|p| PathBuf::from(p).join("sonde")))
            .or_else(|| dirs::config_dir().map(|p| p.join("sonde")))
            .unwrap_or_else(|| PathBuf::from(".sonde"));
        let data_dir = var("SONDE_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::data_dir().map(|p| p.join("sonde")))
            .unwrap_or_else(|| config_dir.join("data"));
        Paths {
            config_dir,
            data_dir,
        }
    }

    /// Both under one directory (tests, portable installs).
    pub fn rooted(root: &Path) -> Paths {
        Paths {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
    pub fn audit_log(&self) -> PathBuf {
        self.data_dir.join("audit.jsonl")
    }
    /// The plans of dry runs made in a terminal, each until its `--yes`.
    pub fn plans(&self) -> PathBuf {
        self.data_dir.join("plans")
    }
    pub fn scan_cache(&self) -> PathBuf {
        self.data_dir.join("scans")
    }
    /// Recorded runs (`sonde run`, `sonde import`, `sonde replay`).
    pub fn runs(&self) -> PathBuf {
        self.data_dir.join("runs")
    }
    /// The hook that names the code sending each request in a Python
    /// program (written there when a run asks for it).
    pub fn python_hook(&self) -> PathBuf {
        self.data_dir.join("python-hook")
    }
    /// Runs shared as web pages from the app.
    pub fn shared(&self) -> PathBuf {
        self.data_dir.join("shared")
    }
    /// The page the app writes of the run at `run` (as its path is given):
    /// its stem and an FNV-1a of the path, so two runs of one name never
    /// share a page, and the same file has the same page from one version
    /// of sonde to the next. Removed with its run (39.0).
    pub fn shared_page(&self, run: &str) -> PathBuf {
        let stem = std::path::Path::new(run)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "run".into());
        let hash = run.bytes().fold(0x811c_9dc5u32, |h, b| {
            (h ^ b as u32).wrapping_mul(0x0100_0193)
        });
        self.shared().join(format!("{stem}-{hash:08x}.html"))
    }
    pub fn default_exports(&self) -> PathBuf {
        self.data_dir.join("exports")
    }
    pub fn default_downloads(&self) -> PathBuf {
        dirs::download_dir()
            .map(|d| d.join("sonde"))
            .unwrap_or_else(|| self.data_dir.join("downloads"))
    }
}
