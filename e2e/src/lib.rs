//! Independent 5-tier E2E oracle & test harness for `AppliedEnergistics2` on Horizon `9f42064`.

pub mod package_oracle;
pub mod zip_oracle;

pub use mk_ae2_domain;
pub use package_oracle::{
    FourModColoadReport, HmodAuditReport, HnmodAuditReport, validate_four_mod_coload,
    validate_hmod, validate_hnmod,
};
pub use zip_oracle::{ZIP_UTF8_FLAG, ZipEntry, ZipOracle};

use std::path::{Path, PathBuf};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("e2e sits under AppliedEnergistics2 repo root")
        .to_path_buf()
}

pub fn ae2_out_dir() -> PathBuf {
    repo_root().join("target/horizon-mod")
}

pub fn ae2_cleanroom_dir() -> PathBuf {
    repo_root().join("target/horizon-cleanroom")
}

pub fn botania_out_dir() -> PathBuf {
    repo_root()
        .parent()
        .unwrap()
        .join("botania/Botania-RustEdition/target/horizon-mod")
}

pub fn astral_out_dir() -> PathBuf {
    repo_root()
        .parent()
        .unwrap()
        .join("rust-astral/target/horizon-mod")
}
