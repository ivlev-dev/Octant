//! Run configuration and command-line parsing.

use std::path::PathBuf;

/// Repository-relative paths used by the commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Repository root.
    pub root: PathBuf,
    /// Raw VSOP87 directory (default `data/vsop87`).
    pub raw_dir: PathBuf,
    /// Generated container directory (default `data/vsop87/octant`).
    pub out_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let root = PathBuf::from(".");
        Self {
            raw_dir: root.join("data").join("vsop87"),
            out_dir: root.join("data").join("vsop87").join("octant"),
            root,
        }
    }
}

impl Config {
    /// Applies one global option; returns `false` if the option is unknown.
    pub fn set_option(&mut self, option: &str, value: &str) -> Result<bool, String> {
        match option {
            "--root" => {
                self.root = PathBuf::from(value);
                self.raw_dir = self.root.join("data").join("vsop87");
                self.out_dir = self.root.join("data").join("vsop87").join("octant");
            }
            "--raw" => self.raw_dir = PathBuf::from(value),
            "--out" => self.out_dir = PathBuf::from(value),
            _ => return Ok(false),
        }
        Ok(true)
    }
}
