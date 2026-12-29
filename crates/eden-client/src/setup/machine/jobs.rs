//! The running job's end: the port, the download, the check and its repair.

use super::{CheckedFiles, JobKind, Machine, Origin, RepairEnd, Request, ScreenId, Setting};

impl Machine {
    /// `source_gone`: false when a port kept the source the delete box named.
    pub(super) fn job_done(&mut self, id: ScreenId, source_gone: bool, out: &mut Vec<Request>) {
        let Some(job) = self.job else {
            return;
        };
        match (id, job.kind) {
            (ScreenId::PortGameDat, JobKind::Port) => {
                // The container now holds the port (its
                // provisioning record written); a ticked "Delete the source"
                // removed the archive it came from, so the profile names it
                // no more; a source the port kept is still named.
                self.profile.container_present = true;
                if self.delete_source && source_gone {
                    self.profile.game_dat = None;
                    out.push(Request::WriteSetting(Setting::GameDat(None)));
                }
                self.profile.origin = match self.profile.origin {
                    Origin::ServiceStream0 | Origin::Mixed => Origin::Mixed,
                    Origin::IngestHead | Origin::Unknown => Origin::IngestHead,
                };
                self.after_data();
            }
            (ScreenId::DownloadData, JobKind::Download) => {
                self.downloaded();
                self.after_data();
            }
            _ => {}
        }
    }

    /// The container holds every file the service has.
    pub(super) fn downloaded(&mut self) {
        self.profile.container_present = true;
        self.profile.download_incomplete = false;
        self.download_paused = false;
        self.profile.origin = match self.profile.origin {
            Origin::IngestHead | Origin::Mixed => Origin::Mixed,
            Origin::ServiceStream0 | Origin::Unknown => Origin::ServiceStream0,
        };
    }

    /// How many files the check found damaged.
    pub(super) fn damaged(&self) -> u64 {
        self.check.files.map_or(0, |files| files.damaged)
    }

    /// The check answered: the repair next, or after Stop the result.
    pub(super) fn check_done(&mut self, files: CheckedFiles, out: &mut Vec<Request>) {
        if self.job.is_none_or(|job| job.kind != JobKind::Check) {
            return;
        }
        self.check.files = Some(files);
        if files.stopped || self.check.stopping {
            self.job = None;
            // Stop pressed as the last file was read: the missing ones were not looked for.
            if !files.stopped {
                self.check.repair = Some(RepairEnd::Stopped { done: 0, total: 0 });
            }
            return;
        }
        out.push(Request::RepairGameData {
            container: self.profile.container.clone(),
        });
        self.start_job(JobKind::Repair);
    }

    /// The repair stopped before its end. Once files were found missing, the container has
    /// recorded that its download is unfinished, and the home screen offers to resume it.
    pub(super) fn repair_ended_early(&mut self, end: impl FnOnce(u64, u64) -> RepairEnd) {
        if let Some(job) = self.job.take() {
            // The damaged files are part of the total, and never make it unfinished.
            if job.total > self.damaged() {
                self.profile.download_incomplete = true;
            }
            self.check.repair = Some(end(job.done, job.total));
        }
    }
}
