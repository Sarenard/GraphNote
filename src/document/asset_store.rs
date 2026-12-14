use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct AssetId([u64; 2]);

impl AssetId {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        // Stable FNV-1a 128-bit identifier. Existing files are compared byte for
        // byte before an identifier is reused, so a collision cannot overwrite data.
        let mut hash = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58du128;
        for &byte in bytes {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013bu128);
        }
        Self([(hash >> 64) as u64, hash as u64].into())
    }

    fn file_name(self) -> String {
        format!("{:016x}{:016x}.png", self.0[0], self.0[1])
    }
}

enum Context {
    Read(PathBuf),
    Write {
        root: PathBuf,
        stored: HashMap<AssetId, Option<Arc<[u8]>>>,
    },
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

pub(crate) struct ContextGuard(Option<Context>);

impl Drop for ContextGuard {
    fn drop(&mut self) {
        let previous = self.0.take();
        CONTEXT.with(|context| *context.borrow_mut() = previous);
    }
}

pub(crate) fn reading(root: &Path) -> ContextGuard {
    activate(Context::Read(root.to_path_buf()))
}

pub(crate) fn writing(root: &Path) -> ContextGuard {
    activate(Context::Write {
        root: root.to_path_buf(),
        stored: HashMap::new(),
    })
}

fn activate(next: Context) -> ContextGuard {
    let previous = CONTEXT.with(|context| context.borrow_mut().replace(next));
    ContextGuard(previous)
}

pub(crate) fn path_for(id: AssetId) -> Option<PathBuf> {
    CONTEXT.with(|context| {
        let context = context.borrow();
        match context.as_ref()? {
            Context::Read(root) => Some(root.join("assets").join(id.file_name())),
            Context::Write { .. } => None,
        }
    })
}

pub(crate) fn store_memory(id: AssetId, bytes: &Arc<[u8]>) -> io::Result<bool> {
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let Some(Context::Write { root, stored }) = context.as_mut() else {
            return Ok(false);
        };
        if AssetId::of(bytes) != id {
            return Err(io::Error::other("Identifiant d’image incohérent"));
        }
        if let Some(previous) = stored.get(&id) {
            if previous
                .as_ref()
                .is_some_and(|previous| previous.as_ref() != bytes.as_ref())
            {
                return Err(io::Error::other("Collision d’identifiant d’image"));
            }
            return Ok(true);
        }

        let path = root.join("assets").join(id.file_name());
        store_file_bytes(&path, bytes)?;
        stored.insert(id, Some(Arc::clone(bytes)));
        Ok(true)
    })
}

pub(crate) fn store_file(id: AssetId, source: &Path) -> io::Result<bool> {
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let Some(Context::Write { root, stored }) = context.as_mut() else {
            return Ok(false);
        };
        if let Some(previous) = stored.get(&id) {
            if let Some(previous) = previous {
                let source = fs::read(source)?;
                if previous.as_ref() != source.as_slice() {
                    return Err(io::Error::other("Collision d’identifiant d’image"));
                }
            }
            return Ok(true);
        }

        let path = root.join("assets").join(id.file_name());
        if source != path {
            if path.exists() {
                let existing = fs::read(&path)?;
                let incoming = fs::read(source)?;
                if existing != incoming {
                    return Err(io::Error::other("Collision d’identifiant d’image"));
                }
            } else {
                let directory = root.join("assets");
                fs::create_dir_all(&directory)?;
                let mut temporary = NamedTempFile::new_in(&directory)?;
                let mut input = fs::File::open(source)?;
                io::copy(&mut input, &mut temporary)?;
                temporary.as_file().sync_all()?;
                temporary.persist(&path)?;
            }
        }
        stored.insert(id, None);
        Ok(true)
    })
}

fn store_file_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.exists() {
        if fs::read(path)? != bytes {
            return Err(io::Error::other("Collision d’identifiant d’image"));
        }
        return Ok(());
    }
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Dossier des assets introuvable"))?;
    fs::create_dir_all(directory)?;
    let mut temporary = NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

pub(crate) fn directory_for_document(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("tableau"))
        .to_os_string();
    name.push(".assets");
    path.parent().unwrap_or_else(|| Path::new(".")).join(name)
}
