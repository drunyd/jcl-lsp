//! z/OS abstraction layer for JCL LSP.
//!
//! This crate provides a trait-based abstraction for z/OS-specific
//! functionality, allowing the rest of the LSP to remain platform-agnostic.
//!
//! ## Design Rationale
//!
//! By using traits with no implementation, we decouple the core LSP logic
//! from z/OS-specific concerns. This enables:
//! - Linux development and testing without z/OS access
//! - Easy mocking for unit tests
//! - Future porting to z/OS USS with concrete implementations
//!
//! ## Portability Goals
//!
//! This crate intentionally has NO dependencies that would prevent
//! compilation on z/OS USS. Future implementations must avoid:
//! - libc bindings (use std only)
//! - Unix-specific APIs
//! - Platform-specific feature flags

/// Result type for z/OS operations.
pub type ZosResult<T> = Result<T, ZosError>;

/// Errors that can occur during z/OS operations.
#[derive(Debug, Clone)]
pub enum ZosError {
    /// Dataset not found
    DatasetNotFound(String),
    /// Permission denied
    PermissionDenied,
    /// Invalid dataset name format
    InvalidDatasetName(String),
    /// Encoding error
    EncodingError,
    /// Generic I/O error
    IoError,
}

/// Trait for z/OS environment operations.
///
// Note: All methods have default implementations to allow
// partial implementations in downstream code.
pub trait ZosEnvironment {
    /// Resolves a dataset name to its physical location.
    ///
    /// Handles HLQ (High-Level Qualifier) resolution and
    /// dataset name validation.
    fn resolve_dataset(&self, dataset_name: &str) -> ZosResult<String> {
        let _ = dataset_name;
        Err(ZosError::DatasetNotFound("Not implemented".into()))
    }

    /// Reads a member from a partitioned dataset (PDS).
    fn read_pds_member(&self, dataset: &str, member: &str) -> ZosResult<String> {
        let _ = dataset;
        let _ = member;
        Err(ZosError::DatasetNotFound("Not implemented".into()))
    }

    /// Lists members in a partitioned dataset.
    fn list_pds_members(&self, dataset: &str) -> ZosResult<Vec<String>> {
        let _ = dataset;
        Err(ZosError::DatasetNotFound("Not implemented".into()))
    }

    /// Checks if a dataset exists.
    fn dataset_exists(&self, dataset_name: &str) -> bool {
        let _ = dataset_name;
        false
    }

    /// Gets the current z/OS system name.
    fn get_system_name(&self) -> ZosResult<String> {
        Err(ZosError::IoError)
    }

    /// Gets the job entry table (JES) status for a job.
    fn get_job_status(&self, job_name: &str) -> ZosResult<JobStatus> {
        let _ = job_name;
        Err(ZosError::IoError)
    }

    /// Checks if running on z/OS.
    ///
    /// This is used for conditional feature enablement.
    fn is_zos(&self) -> bool {
        false
    }
}

/// Job status information.
#[derive(Debug, Clone)]
pub struct JobStatus {
    pub job_name: String,
    pub job_id: String,
    pub status: JobState,
    pub return_code: Option<u16>,
}

/// Job execution state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Input,
    Active,
    Output,
    Unknown,
}

/// Default implementation for non-z/OS environments.
///
/// This allows the LSP to run on Linux while remaining
/// compatible with z/OS when deployed.
pub struct DefaultZosEnvironment;

impl ZosEnvironment for DefaultZosEnvironment {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_not_zos() {
        let env = DefaultZosEnvironment;
        assert!(!env.is_zos());
    }

    #[test]
    fn test_job_status_fields() {
        let status = JobStatus {
            job_name: "TESTJOB".into(),
            job_id: "JOB12345".into(),
            status: JobState::Unknown,
            return_code: None,
        };
        assert_eq!(status.job_name, "TESTJOB");
    }
}