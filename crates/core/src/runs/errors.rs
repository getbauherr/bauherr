//! The ways a run action is refused; each carries the sentence the agent reads.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    #[error("{0}")]
    RunNotFound(String),
    #[error("{0}")]
    RunNotClaimed(String),
    #[error("{0}")]
    WrongLeaseToken(String),
    #[error("{0}")]
    LeaseLost(String),
    #[error("{0}")]
    RunConflict(String),
    #[error("{0}")]
    ModuleMissing(String),
    #[error("{0}")]
    SessionNotFound(String),
    #[error("{0}")]
    WrongKeyKind(String),
    #[error("{0}")]
    ProofRefused(String),
    #[error("{0}")]
    FileNotFound(String),
    #[error("{0}")]
    UnknownTool(String),
    #[error("{0}")]
    RecordClosed(String),
    #[error("{0}")]
    OptionRefused(String),
    #[error("{0}")]
    ClientSessionMissing(String),
}

impl RunError {
    /// The class name the TypeScript errors carried, which tests and logs name.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::RunNotFound(_) => "RunNotFound",
            Self::RunNotClaimed(_) => "RunNotClaimed",
            Self::WrongLeaseToken(_) => "WrongLeaseToken",
            Self::LeaseLost(_) => "LeaseLost",
            Self::RunConflict(_) => "RunConflict",
            Self::ModuleMissing(_) => "ModuleMissing",
            Self::SessionNotFound(_) => "SessionNotFound",
            Self::WrongKeyKind(_) => "WrongKeyKind",
            Self::ProofRefused(_) => "ProofRefused",
            Self::FileNotFound(_) => "FileNotFound",
            Self::UnknownTool(_) => "UnknownTool",
            Self::RecordClosed(_) => "RecordClosed",
            Self::OptionRefused(_) => "OptionRefused",
            Self::ClientSessionMissing(_) => "ClientSessionMissing",
        }
    }
}
