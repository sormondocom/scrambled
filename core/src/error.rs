use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScrambledError {
    #[error("device not found: {0}")]
    DeviceNotFound(String),

    #[error("operation not supported by this device: {0}")]
    Unsupported(String),

    #[error("refusing to target the active boot device without --force from a live environment")]
    BootDeviceProtected,

    #[error("backend not implemented on this platform yet")]
    NotImplemented,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("verification failed: {0}")]
    VerificationFailed(String),
}

pub type Result<T> = std::result::Result<T, ScrambledError>;
