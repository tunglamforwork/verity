//! Writing evidence files once, and checking them against their hash.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;
use verity_domain::{DomainError, Integrity, validate_sha256, validate_storage_path};

/// Bytes read at a time when hashing a stored file.
const CHUNK: usize = 64 * 1024;

pub type EvidenceResult<T> = Result<T, EvidenceError>;

#[derive(Debug, Error)]
pub enum EvidenceError {
    #[error(transparent)]
    Invalid(#[from] DomainError),

    /// Evidence is written once; an existing file is never replaced.
    #[error("evidence file already exists: {0}")]
    AlreadyExists(String),

    #[error("could not write evidence {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: io::Error,
    },
}

/// A file just written to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub storage_path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// The evidence folder. Paths handed to it are relative and checked by
/// [`validate_storage_path`], so nothing is read or written outside it.
#[derive(Debug, Clone)]
pub struct EvidenceStore {
    root: PathBuf,
}

impl EvidenceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The absolute path of a stored file.
    pub fn resolve(&self, storage_path: &str) -> EvidenceResult<PathBuf> {
        validate_storage_path(storage_path)?;
        Ok(storage_path
            .split('/')
            .fold(self.root.clone(), |path, segment| path.join(segment)))
    }

    /// Write `bytes` to a new file and return its hash. Refuses to replace a
    /// file that exists; a partly written file is removed.
    pub fn write(&self, storage_path: &str, bytes: &[u8]) -> EvidenceResult<StoredFile> {
        let path = self.resolve(storage_path)?;
        let io_err = |source| EvidenceError::Io {
            path: storage_path.to_owned(),
            source,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(EvidenceError::AlreadyExists(storage_path.to_owned()));
            }
            Err(e) => return Err(io_err(e)),
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        if let Err(e) = written {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(io_err(e));
        }
        Ok(StoredFile {
            storage_path: storage_path.to_owned(),
            sha256: sha256_hex(bytes),
            size_bytes: bytes.len() as u64,
        })
    }

    /// Re-hash a stored file (streamed, so size does not matter) and compare
    /// it with the hash recorded at capture.
    pub fn verify(&self, storage_path: &str, expected_sha256: &str) -> EvidenceResult<Integrity> {
        validate_sha256(expected_sha256)?;
        let path = self.resolve(storage_path)?;
        Ok(match hash_file(&path) {
            Ok(actual) if actual == expected_sha256 => Integrity::Intact,
            Ok(actual) => Integrity::Changed {
                actual_sha256: actual,
            },
            Err(e) => Integrity::Missing {
                reason: missing_reason(&e),
            },
        })
    }

    /// Read a stored file, and say whether it is still the one captured.
    /// The bytes are returned either way, so a caller can show a changed
    /// artifact with its warning; `None` when the file cannot be read.
    pub fn read(
        &self,
        storage_path: &str,
        expected_sha256: &str,
    ) -> EvidenceResult<(Option<Vec<u8>>, Integrity)> {
        validate_sha256(expected_sha256)?;
        let path = self.resolve(storage_path)?;
        Ok(match fs::read(&path) {
            Ok(bytes) => {
                let actual = sha256_hex(&bytes);
                let integrity = if actual == expected_sha256 {
                    Integrity::Intact
                } else {
                    Integrity::Changed {
                        actual_sha256: actual,
                    }
                };
                (Some(bytes), integrity)
            }
            Err(e) => (
                None,
                Integrity::Missing {
                    reason: missing_reason(&e),
                },
            ),
        })
    }
}

/// Lowercase hexadecimal SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn missing_reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "the file no longer exists".into(),
        _ => format!("the file cannot be read: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, EvidenceStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = EvidenceStore::new(dir.path().join("evidence ü"));
        (dir, store)
    }

    #[test]
    fn written_files_hash_to_what_was_recorded() {
        let (_d, s) = store();
        let f = s.write("t/r/01-a.log", b"hello").unwrap();
        assert_eq!(
            f.sha256,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(f.size_bytes, 5);
        assert_eq!(
            fs::read(s.root().join("t").join("r").join("01-a.log")).unwrap(),
            b"hello"
        );
        assert_eq!(
            s.verify(&f.storage_path, &f.sha256).unwrap(),
            Integrity::Intact
        );
        let (bytes, integrity) = s.read(&f.storage_path, &f.sha256).unwrap();
        assert_eq!(bytes.as_deref(), Some(&b"hello"[..]));
        assert!(integrity.is_intact());
    }

    #[test]
    fn a_changed_file_is_reported_as_changed() {
        let (_d, s) = store();
        let f = s.write("t/r/a.log", b"original").unwrap();
        fs::write(s.resolve(&f.storage_path).unwrap(), b"edited").unwrap();
        let expected = Integrity::Changed {
            actual_sha256: sha256_hex(b"edited"),
        };
        assert_eq!(s.verify(&f.storage_path, &f.sha256).unwrap(), expected);
        let (bytes, integrity) = s.read(&f.storage_path, &f.sha256).unwrap();
        assert_eq!(bytes.as_deref(), Some(&b"edited"[..]));
        assert_eq!(integrity, expected);
    }

    #[test]
    fn a_deleted_file_is_reported_as_missing() {
        let (_d, s) = store();
        let f = s.write("t/r/a.log", b"x").unwrap();
        fs::remove_file(s.resolve(&f.storage_path).unwrap()).unwrap();
        assert!(matches!(
            s.verify(&f.storage_path, &f.sha256).unwrap(),
            Integrity::Missing { reason } if reason.contains("no longer exists")
        ));
        assert_eq!(s.read(&f.storage_path, &f.sha256).unwrap().0, None);
    }

    #[test]
    fn large_files_are_hashed_in_chunks() {
        let (_d, s) = store();
        let big: Vec<u8> = (0..(CHUNK * 3 + 17)).map(|i| (i % 251) as u8).collect();
        let f = s.write("t/r/big.log", &big).unwrap();
        assert_eq!(f.sha256, sha256_hex(&big));
        assert!(s.verify(&f.storage_path, &f.sha256).unwrap().is_intact());
    }

    #[test]
    fn evidence_is_never_overwritten() {
        let (_d, s) = store();
        s.write("t/a.log", b"first").unwrap();
        assert!(matches!(
            s.write("t/a.log", b"second").unwrap_err(),
            EvidenceError::AlreadyExists(_)
        ));
        assert_eq!(fs::read(s.resolve("t/a.log").unwrap()).unwrap(), b"first");
    }

    #[test]
    fn paths_outside_the_store_are_refused() {
        let (_d, s) = store();
        for bad in ["../escape.log", "/abs.log", "C:/x.log", "a\\..\\b"] {
            assert!(matches!(
                s.write(bad, b"x").unwrap_err(),
                EvidenceError::Invalid(DomainError::InvalidEvidencePath(_))
            ));
        }
        assert!(!s.root().parent().unwrap().join("escape.log").exists());
        assert!(s.verify("a", "nothex").is_err());
    }
}
