use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail, ensure};
use zeroize::Zeroizing;

const DIRECTORY_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;
const OTHERS_MASK: u32 = 0o077;
const LOCK_NAME: &str = "lock";
const SECRET_LIMIT: u64 = 4096;

pub struct Home {
    directory: PathBuf,
    _lock: File,
}

fn identity(file: &File) -> Result<String> {
    let metadata = file.metadata()?;
    let created = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos());
    Ok(format!("{}-{}-{created}", metadata.dev(), metadata.ino()))
}

impl Home {
    pub fn open(directory: &Path) -> Result<Self> {
        DirBuilder::new()
            .recursive(true)
            .mode(DIRECTORY_MODE)
            .create(directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
        let mode = fs::metadata(directory)?.permissions().mode();
        ensure!(
            mode & OTHERS_MASK == 0,
            "{} is open to other users, run chmod 700 on it",
            directory.display()
        );
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(FILE_MODE)
            .open(directory.join(LOCK_NAME))?;
        lock.try_lock().context("another tacita process is using this wallet")?;
        Ok(Self {
            directory: directory.to_owned(),
            _lock: lock,
        })
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(self.directory.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("cannot read {name}")),
        }
    }

    pub fn identity(&self, name: &str) -> Result<String> {
        identity(&File::open(self.directory.join(name))?)
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.write_identified(name, |_| Ok(bytes.to_vec()))
    }

    pub fn write_identified(&self, name: &str, content: impl FnOnce(&str) -> Result<Vec<u8>>) -> Result<()> {
        let temporary = self.directory.join(format!("{name}.new"));
        match fs::remove_file(&temporary) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("cannot replace {}", temporary.display()));
            }
            _ => {}
        }
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(FILE_MODE)
            .open(&temporary)?;
        file.set_permissions(Permissions::from_mode(FILE_MODE))?;
        let bytes = content(&identity(&file)?)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, self.directory.join(name))?;
        File::open(&self.directory)?.sync_all()?;
        Ok(())
    }
}

pub fn read_secret(path: &Path) -> Result<Zeroizing<String>> {
    let metadata = fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    if metadata.permissions().mode() & OTHERS_MASK != 0 {
        bail!("{} is readable by other users, run chmod 600 on it", path.display());
    }
    if metadata.len() > SECRET_LIMIT {
        bail!("{} is too large to be a secret", path.display());
    }
    let text = Zeroizing::new(fs::read_to_string(path)?);
    Ok(Zeroizing::new(text.trim().to_owned()))
}
