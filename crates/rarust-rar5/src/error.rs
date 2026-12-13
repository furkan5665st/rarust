use thiserror::Error;

#[derive(Debug, Error)]
pub enum Rar5Error {
    #[error("Archive is locked and cannot be modified")]
    LockedArchive,

    #[error("Invalid or missing password")]
    InvalidPassword,

    #[error("Corrupt archive: {0}")]
    Corrupt(String),

    #[error("Unsupported RAR5 feature: {0}")]
    Unsupported(String),

    #[error("Missing volume: {0}")]
    VolumeMissing(String),

    #[error("Recovery failed: {0}")]
    RecoveryFailed(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Rar5Error>;
