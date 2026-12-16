//! Shared extraction machinery used by every format backend: selection
//! filtering, smart-extract flattening, conflict resolution, streaming
//! writes with progress, and job-state bookkeeping.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{EngineError, Result};
use crate::types::{
    ArchiveInfo, ConflictCb, EntryInfo, ExtractOptions, ExtractReport, JobState, ProgressCb,
};
use crate::util::{
    normalize_entry_name, safe_join, sanitize_entry_path, set_mtime, smart_flatten_root,
    strip_root, ConflictResolver, ProgressTracker, ResolvedConflict,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryOutcome {
    Extracted(u64),
    Skipped,
    Failed,
}

pub struct ExtractCtx {
    pub dest: PathBuf,
    pub flatten_root: Option<String>,
    pub selection: Option<HashSet<String>>,
    pub resume_done: HashSet<String>,
    pub resolver: ConflictResolver,
    pub tracker: ProgressTracker,
    pub report: ExtractReport,
    pub job_state: Option<JobState>,
    pub job_state_path: Option<PathBuf>,
    pub password: Option<String>,
}

impl ExtractCtx {
    /// Build a context from a listing: applies selection + resume filters
    /// for progress totals and computes the smart-extract flatten root.
    pub fn new(info: &ArchiveInfo, opts: &ExtractOptions, archive_path: &Path) -> Self {
        let selection: Option<HashSet<String>> = opts
            .selection
            .as_ref()
            .map(|s| s.iter().map(|p| normalize_entry_name(p)).collect());
        let resume_done: HashSet<String> = opts
            .resume_from
            .as_ref()
            .map(|j| j.done_entries.iter().cloned().collect())
            .unwrap_or_default();

        let selected_paths: Vec<String> = info
            .entries
            .iter()
            .filter(|e| selection_matches(&selection, &e.path))
            .map(|e| e.path.clone())
            .collect();
        let flatten_root = if opts.smart_extract {
            smart_flatten_root(&selected_paths, &opts.dest, archive_path)
        } else {
            None
        };

        let total_bytes: u64 = info
            .entries
            .iter()
            .filter(|e| selection_matches(&selection, &e.path) && !resume_done.contains(&e.path))
            .map(|e| e.size)
            .sum();
        let files_total = info
            .entries
            .iter()
            .filter(|e| !e.is_dir && selection_matches(&selection, &e.path))
            .count();

        let job_state = if opts.job_state_path.is_some() {
            Some(match &opts.resume_from {
                Some(j) => j.clone(),
                None => JobState::new(archive_path.to_path_buf(), opts.dest.clone()),
            })
        } else {
            None
        };

        ExtractCtx {
            dest: opts.dest.clone(),
            flatten_root,
            selection,
            resume_done,
            resolver: ConflictResolver::new(opts.conflict),
            tracker: ProgressTracker::new(
                total_bytes,
                files_total,
                opts.paused.clone(),
                opts.cancelled.clone(),
            ),
            report: ExtractReport::default(),
            job_state,
            job_state_path: opts.job_state_path.clone(),
            password: opts.password.clone(),
        }
    }

    pub fn is_selected(&self, entry_path: &str) -> bool {
        selection_matches(&self.selection, entry_path)
    }

    pub fn is_resume_done(&self, entry_path: &str) -> bool {
        self.resume_done.contains(entry_path)
    }

    /// Destination path for an entry, or `None` when the entry path cannot
    /// be sanitized into something safe (caller records a failure/skip).
    pub fn target_for(&self, entry: &EntryInfo) -> Option<PathBuf> {
        let rel = sanitize_entry_path(&entry.path)?;
        let rel = match &self.flatten_root {
            Some(root) => strip_root(&rel, root),
            None => rel,
        };
        if rel.as_os_str().is_empty() {
            // The flattened root directory itself: maps onto dest.
            return Some(self.dest.clone());
        }
        safe_join(&self.dest, &rel)
    }

    fn mark_done(&mut self, entry_path: &str) {
        if let (Some(state), Some(path)) = (&mut self.job_state, &self.job_state_path) {
            if !state.done_entries.iter().any(|e| e == entry_path) {
                state.done_entries.push(entry_path.to_string());
            }
            let _ = state.save(path);
        }
    }

    /// Extract one entry by streaming `reader` to its destination.
    ///
    /// Handles directories, conflicts, progress and mtime. Read failures
    /// become `Failed` outcomes (recorded in the report, partial output
    /// removed), except cancellation and wrong-password failures on
    /// encrypted entries, which abort the whole operation.
    pub fn extract_stream(
        &mut self,
        entry: &EntryInfo,
        reader: &mut dyn Read,
        progress: &mut ProgressCb,
        conflict: &mut ConflictCb,
    ) -> Result<EntryOutcome> {
        self.tracker.set_current(&entry.path);
        self.tracker.checkpoint(progress)?;

        let Some(target) = self.target_for(entry) else {
            self.report
                .failed
                .push((entry.path.clone(), "unsafe entry path rejected".to_string()));
            return Ok(EntryOutcome::Failed);
        };

        if entry.is_dir {
            std::fs::create_dir_all(&target)?;
            self.mark_done(&entry.path);
            return Ok(EntryOutcome::Extracted(0));
        }

        let write_path = match self.resolver.resolve(&target, conflict) {
            ResolvedConflict::Write(p) => p,
            ResolvedConflict::Skip => {
                self.report.skipped += 1;
                self.tracker.file_done();
                return Ok(EntryOutcome::Skipped);
            }
        };
        if let Some(parent) = write_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut file = std::fs::File::create(&write_path)?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut written = 0u64;
        let copy_result: std::result::Result<(), io::Error> = loop {
            match self.tracker.checkpoint(progress) {
                Ok(()) => {}
                Err(e) => {
                    drop(file);
                    let _ = std::fs::remove_file(&write_path);
                    return Err(e);
                }
            }
            match reader.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if let Err(e) = file.write_all(&buf[..n]) {
                        break Err(e);
                    }
                    written += n as u64;
                    self.tracker.add_bytes(n as u64);
                }
                Err(e) => break Err(e),
            }
        };

        match copy_result {
            Ok(()) => {
                file.flush()?;
                drop(file);
                set_mtime(&write_path, entry.modified);
                self.report.files_extracted += 1;
                self.report.bytes_written += written;
                self.tracker.file_done();
                self.mark_done(&entry.path);
                Ok(EntryOutcome::Extracted(written))
            }
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&write_path);
                if entry.encrypted && self.password.is_some() && looks_like_password_failure(&e) {
                    return Err(EngineError::WrongPassword);
                }
                self.report.failed.push((entry.path.clone(), e.to_string()));
                self.tracker.file_done();
                Ok(EntryOutcome::Failed)
            }
        }
    }

    /// Extract one entry whose bytes are already in memory (RAR backend).
    pub fn extract_bytes(
        &mut self,
        entry: &EntryInfo,
        bytes: &[u8],
        progress: &mut ProgressCb,
        conflict: &mut ConflictCb,
    ) -> Result<EntryOutcome> {
        let mut cursor = io::Cursor::new(bytes);
        self.extract_stream(entry, &mut cursor, progress, conflict)
    }

    /// Record a skipped entry (selection/resume filtering).
    pub fn note_skipped(&mut self) {
        self.report.skipped += 1;
    }

    pub fn note_failed(&mut self, entry_path: &str, msg: String) {
        self.report.failed.push((entry_path.to_string(), msg));
    }
}

pub fn selection_matches(selection: &Option<HashSet<String>>, entry_path: &str) -> bool {
    match selection {
        None => true,
        Some(set) => {
            if set.contains(entry_path) {
                return true;
            }
            // Selecting a folder selects everything under it.
            set.iter().any(|sel| {
                entry_path.len() > sel.len()
                    && entry_path.starts_with(sel.as_str())
                    && entry_path.as_bytes()[sel.len()] == b'/'
            })
        }
    }
}

fn looks_like_password_failure(e: &io::Error) -> bool {
    let msg = e.to_string().to_lowercase();
    msg.contains("crc") || msg.contains("password") || msg.contains("invalid") || msg.contains("corrupt")
}
