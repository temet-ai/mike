use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sqlx::migrate::Migrator;

use crate::store::persistence::error::PersistError;

const UNDER_CHECKOUT: &str = "crates/mike-base/src/store/persistence/migrations";

fn folder_above(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|folder| folder.join(UNDER_CHECKOUT))
        .find(|folder| folder.is_dir())
}

pub fn folder() -> Result<PathBuf, PersistError> {
    let starts = [
        std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from),
        std::env::current_exe().ok(),
        std::env::current_dir().ok(),
    ];
    starts
        .iter()
        .flatten()
        .find_map(|start| folder_above(start))
        .ok_or_else(|| {
            PersistError::SchemaNotCurrent(format!(
                "a test build reads its migrations from {UNDER_CHECKOUT} of its checkout, and \
                 found none above {starts:?}"
            ))
        })
}

pub async fn read() -> Result<Migrator, PersistError> {
    Ok(Migrator::new(folder()?).await?)
}

pub fn copy(of: &Migrator) -> Migrator {
    Migrator {
        migrations: of.migrations.clone(),
        ignore_missing: of.ignore_missing,
        locking: of.locking,
        no_tx: of.no_tx,
        table_name: of.table_name.clone(),
        create_schemas: of.create_schemas.clone(),
    }
}

type FileStamp = (OsString, u64, SystemTime);

fn stamps(folder: &Path) -> std::io::Result<Vec<FileStamp>> {
    let mut stamps = std::fs::read_dir(folder)?
        .map(|entry| {
            let entry = entry?;
            let about = entry.metadata()?;
            Ok((entry.file_name(), about.len(), about.modified()?))
        })
        .collect::<std::io::Result<Vec<FileStamp>>>()?;
    stamps.sort_unstable();
    Ok(stamps)
}

pub fn fingerprint(folder: &Path) -> std::io::Result<String> {
    let mut hasher = DefaultHasher::new();
    stamps(folder)?.hash(&mut hasher);
    Ok(format!("{:016x}", hasher.finish()))
}

#[cfg(test)]
#[path = "migrations_source_tests.rs"]
mod tests;
