//! Engine error type. Password problems are always distinguishable:
//! [`EngineError::PasswordRequired`] means no password was supplied for an
//! encrypted entry/archive, [`EngineError::WrongPassword`] means a password
//! was supplied but did not decrypt the data.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("unsupported: {0}")]
    Unsupported(String),

    #[error("a password is required for this archive")]
    PasswordRequired,

    #[error("wrong password")]
    WrongPassword,

    #[error("corrupt archive: {0}")]
    Corrupt(String),

    #[error("cancelled by user")]
    Cancelled,

    #[error("entry not found in archive: {0}")]
    EntryNotFound(String),

    /// RAR creation was requested but RARLAB's Rar tool is not
    /// available. ZipRAR never bundles Rar; the user installs it
    /// from rarlab.com (WinRAR includes Rar.exe).
    #[error("RAR creation needs RARLAB's Rar tool: {0}. Install WinRAR/Rar from rarlab.com, or set the Rar path in Settings. ZipRAR never bundles Rar.")]
    RarToolNotFound(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, EngineError>;

impl EngineError {
    pub(crate) fn corrupt(msg: impl Into<String>) -> Self {
        EngineError::Corrupt(msg.into())
    }
    pub(crate) fn unsupported(msg: impl Into<String>) -> Self {
        EngineError::Unsupported(msg.into())
    }
    pub(crate) fn invalid(msg: impl Into<String>) -> Self {
        EngineError::InvalidInput(msg.into())
    }
    pub(crate) fn other(msg: impl Into<String>) -> Self {
        EngineError::Other(msg.into())
    }
}

/// Map a `zip` crate error into an engine error.
///
/// `encrypted`/`has_password` disambiguate CRC-style failures: a wrong
/// ZipCrypto password surfaces as a CRC mismatch, so a CRC/invalid-data
/// failure on an encrypted entry when a password was supplied is reported
/// as [`EngineError::WrongPassword`].
pub(crate) fn map_zip_err(e: zip::result::ZipError, encrypted: bool, has_password: bool) -> EngineError {
    use zip::result::ZipError;
    match e {
        ZipError::InvalidPassword => EngineError::WrongPassword,
        ZipError::UnsupportedArchive(msg) => {
            if msg == ZipError::PASSWORD_REQUIRED {
                EngineError::PasswordRequired
            } else {
                EngineError::unsupported(format!("zip: {msg}"))
            }
        }
        ZipError::InvalidArchive(msg) => {
            if encrypted && has_password {
                EngineError::WrongPassword
            } else {
                EngineError::corrupt(format!("zip: {msg}"))
            }
        }
        ZipError::FileNotFound => EngineError::EntryNotFound(String::new()),
        ZipError::Io(io_err) => map_zip_io_err(io_err, encrypted, has_password),
        other => EngineError::corrupt(format!("zip: {other}")),
    }
}

pub(crate) fn map_zip_io_err(e: io::Error, encrypted: bool, has_password: bool) -> EngineError {
    let msg = e.to_string().to_lowercase();
    if msg.contains("password") {
        if has_password {
            return EngineError::WrongPassword;
        }
        return EngineError::PasswordRequired;
    }
    if encrypted && has_password && (msg.contains("crc") || msg.contains("invalid") || msg.contains("corrupt")) {
        return EngineError::WrongPassword;
    }
    if msg.contains("crc") {
        return EngineError::corrupt(format!("CRC mismatch: {e}"));
    }
    EngineError::Io(e)
}

/// Map a `sevenz-rust` error into an engine error.
pub(crate) fn map_7z_err(e: sevenz_rust::Error, has_password: bool) -> EngineError {
    use sevenz_rust::Error as E;
    match e {
        E::PasswordRequired => EngineError::PasswordRequired,
        E::MaybeBadPassword(_) => EngineError::WrongPassword,
        E::ChecksumVerificationFailed | E::NextHeaderCrcMismatch => {
            if has_password {
                EngineError::WrongPassword
            } else {
                EngineError::corrupt("7z checksum verification failed")
            }
        }
        E::BadSignature(_) => EngineError::corrupt("not a 7z archive (bad signature)"),
        E::UnsupportedVersion { major, minor } => {
            EngineError::unsupported(format!("7z version {major}.{minor}"))
        }
        E::UnsupportedCompressionMethod(m) => {
            EngineError::unsupported(format!("7z compression method {m}"))
        }
        E::Unsupported(msg) => EngineError::unsupported(format!("7z: {msg}")),
        E::ExternalUnsupported => EngineError::unsupported("7z external data unsupported"),
        E::MaxMemLimited { .. } => EngineError::other("7z decode memory limit exceeded"),
        E::FileOpen(io_err, _) => EngineError::Io(io_err),
        E::Io(io_err, _) => {
            if has_password {
                EngineError::WrongPassword
            } else {
                EngineError::Io(io_err)
            }
        }
        other => EngineError::corrupt(format!("7z: {other:?}")),
    }
}

/// Map an `unrar` error into an engine error.
pub(crate) fn map_rar_err(e: unrar::error::UnrarError, has_password: bool) -> EngineError {
    use unrar::error::Code;
    match e.code {
        Code::MissingPassword => EngineError::PasswordRequired,
        Code::BadPassword => EngineError::WrongPassword,
        Code::BadData => {
            // RAR4 has no password-check value: a wrong password shows up as
            // a CRC (BadData) failure while processing an entry.
            if has_password && e.when == unrar::error::When::Process {
                EngineError::WrongPassword
            } else {
                EngineError::corrupt(format!("rar: {e}"))
            }
        }
        Code::BadArchive | Code::UnknownFormat => EngineError::corrupt(format!("rar: {e}")),
        Code::EOpen => EngineError::corrupt(format!("rar: {e} (missing volume?)")),
        _ => EngineError::other(format!("rar: {e}")),
    }
}
