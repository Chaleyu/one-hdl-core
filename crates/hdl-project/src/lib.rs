//! Shared, ordered project inputs. No editor or compiler execution dependencies.
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInput {
    pub schema: u32,
    pub revision: u64,
    pub target: String,
    pub top: Option<String>,
    pub sources: Vec<Unit>,
    #[serde(default)]
    pub defines: Vec<String>,
    #[serde(default)]
    pub include_dirs: Vec<String>,
    #[serde(default)]
    pub issues: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Unit {
    pub path: String,
    pub language: String,
    pub origin: String,
    #[serde(default)]
    pub library: String,
    #[serde(
        default,
        rename = "libraryFile",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub library_file: bool,
}

impl Unit {
    pub fn is_header(&self) -> bool {
        self.path.ends_with(".svh") || self.path.ends_with(".vh")
    }

    pub fn library_name(&self) -> &str {
        if self.library.is_empty() {
            "work"
        } else {
            &self.library
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum Family {
    Verilog,
    Vhdl,
    Bsv,
}

impl Family {
    pub fn source(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "v" | "sv" | "vh" | "svh" | "vl" => Some(Self::Verilog),
            "vhd" | "vhdl" => Some(Self::Vhdl),
            "bsv" => Some(Self::Bsv),
            _ => None,
        }
    }
}

pub const MAX_FILE: usize = 2 << 20;
pub const MAX_TOTAL: usize = 16 << 20;
pub const MAX_FILES: usize = 4096;
pub mod vivado;

impl ProjectInput {
    /// Keep the mixed design order but never pass foreign units or SV flags to a compiler.
    pub fn for_family(&self, family: Family) -> Self {
        let mut input = self.clone();
        input
            .sources
            .retain(|s| Family::source(Path::new(&s.path)) == Some(family));
        if family != Family::Verilog {
            input.top = None;
            input.include_dirs.clear();
            input.defines.clear();
        }
        if family == Family::Bsv {
            for source in &mut input.sources {
                source.library.clear();
            }
        }
        input
    }
}
pub mod hierarchy;
