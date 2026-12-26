use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// The 12 authoritative task lifecycle states required by Grabber V3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    WaitingToCheck,
    Checking,
    Ready,
    Queued,
    Downloading,
    Processing,
    Completed,
    Paused,
    Retrying,
    Failed,
    Cancelled,
    Removed,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("Invalid task state transition from {from} to {to}")]
pub struct StateTransitionError {
    pub from: TaskState,
    pub to: TaskState,
}

impl TaskState {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::WaitingToCheck => "waiting_to_check",
            Self::Checking => "checking",
            Self::Ready => "ready",
            Self::Queued => "queued",
            Self::Downloading => "downloading",
            Self::Processing => "processing",
            Self::Completed => "completed",
            Self::Paused => "paused",
            Self::Retrying => "retrying",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Removed => "removed",
        }
    }

    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "waiting_to_check" => Some(Self::WaitingToCheck),
            "checking" => Some(Self::Checking),
            "ready" => Some(Self::Ready),
            "queued" => Some(Self::Queued),
            "downloading" => Some(Self::Downloading),
            "processing" => Some(Self::Processing),
            "completed" => Some(Self::Completed),
            "paused" => Some(Self::Paused),
            "retrying" => Some(Self::Retrying),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "removed" => Some(Self::Removed),
            _ => None,
        }
    }

    /// Plain-language Simple Mode label.
    pub fn plain_label(self) -> &'static str {
        match self {
            Self::WaitingToCheck => "Waiting to check",
            Self::Checking => "Checking link",
            Self::Ready => "Ready",
            Self::Queued => "Waiting",
            Self::Downloading => "Downloading",
            Self::Processing => "Preparing file",
            Self::Completed => "Completed",
            Self::Paused => "Paused",
            Self::Retrying => "Retrying",
            Self::Failed => "Something went wrong",
            Self::Cancelled => "Cancelled",
            Self::Removed => "Removed",
        }
    }

    /// True when the task currently owns an active background worker/process.
    pub fn is_active_execution(self) -> bool {
        matches!(self, Self::Checking | Self::Downloading | Self::Processing)
    }

    /// Checks whether transitioning `self -> next` is valid in the authoritative state machine.
    pub fn can_transition_to(self, next: Self) -> bool {
        use TaskState::*;
        matches!(
            (self, next),
            // Analysis lifecycle
            (WaitingToCheck, Checking | Cancelled | Removed)
                | (Checking, Ready | Failed | Cancelled | Removed)
                // Staged ready lifecycle
                | (Ready, Queued | Cancelled | Removed)
                // Queue & download lifecycle
                | (Queued, Downloading | Paused | Cancelled | Removed)
                | (
                    Downloading,
                    Processing | Retrying | Paused | Failed | Cancelled | Removed
                )
                | (Retrying, Downloading | Paused | Failed | Cancelled | Removed)
                // Processing (Pause intentionally disallowed per spec)
                | (Processing, Completed | Failed | Cancelled)
                // Paused / Failed / Cancelled recovery
                | (Paused, Queued | Cancelled | Removed)
                | (Failed, WaitingToCheck | Queued | Removed)
                | (Cancelled, WaitingToCheck | Queued | Removed)
                // Removed restoration (Undo & 30-day Recently Removed)
                | (Removed, WaitingToCheck | Ready | Queued | Paused)
        )
    }

    /// Validates and performs the transition `self -> next`.
    pub fn transition_to(self, next: Self) -> Result<Self, StateTransitionError> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(StateTransitionError {
                from: self,
                to: next,
            })
        }
    }
}

impl fmt::Display for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_db_str())
    }
}
