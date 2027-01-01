//! SQLite persistence for the transcription queue.
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, SystemTime},
};

use rusqlite::{params, Connection, OptionalExtension, Row};

use super::job::{Job, JobStatus, Payload, Word};
use crate::services::formatter::Segment;

const ACTIVE: &str = "('preparing','downloading','extracting','transcribing','cancelling')";
const TERMINAL: &str = "('done','error','cancelled','interrupted')";

pub enum Outcome {
    Done {
        transcript: String,
        words: Option<Vec<Word>>,
        segments: Vec<Segment>,
        filename: String,
    },
    Error(String),
    Cancelled,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Deletion {
    Deleted,
    Unfinished,
    Unknown,
}

pub type Result<T> = rusqlite::Result<T>;

pub struct JobStore {
    connection: Mutex<Connection>,
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

impl JobStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            // A failure here surfaces as an open error just below.
            let _ = std::fs::create_dir_all(parent);
        }
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS jobs (
                id TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                stage TEXT NOT NULL,
                progress INTEGER NOT NULL DEFAULT 0,
                error_message TEXT,
                transcript TEXT,
                words_json TEXT,
                filename_suggestion TEXT,
                payload_json TEXT NOT NULL,
                created_at REAL NOT NULL,
                updated_at REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS jobs_status ON jobs(status);",
        )?;
        // Added after the first 0.1 builds.
        if connection
            .prepare("SELECT segments_json FROM jobs LIMIT 0")
            .is_err()
        {
            connection.execute_batch("ALTER TABLE jobs ADD COLUMN segments_json TEXT")?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn create(&self, payload: &Payload) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let json = serde_json::to_string(payload).unwrap_or_default();
        let time = now();
        self.db().execute(
            "INSERT INTO jobs(id,status,stage,payload_json,created_at,updated_at) VALUES(?1,'queued','queued',?2,?3,?3)",
            params![id, json, time],
        )?;
        Ok(id)
    }

    pub fn get(&self, id: &str) -> Result<Option<Job>> {
        let db = self.db();
        let job = db
            .query_row("SELECT rowid,* FROM jobs WHERE id=?1", [id], read_job)
            .optional()?;
        job.map(|(rowid, job)| with_position(&db, rowid, job))
            .transpose()
    }

    /// Every job: the running one first, then the queue, then finished jobs.
    pub fn list(&self) -> Result<Vec<Job>> {
        self.select(&format!(
            "ORDER BY CASE WHEN status IN {ACTIVE} THEN 0 WHEN status='queued' THEN 1 ELSE 2 END, created_at, rowid"
        ))
    }

    pub fn active(&self) -> Result<Option<Job>> {
        Ok(self
            .select(&format!(
                "WHERE status IN {ACTIVE} ORDER BY updated_at LIMIT 1"
            ))?
            .pop())
    }

    pub fn queued(&self) -> Result<Vec<Job>> {
        self.select("WHERE status='queued' ORDER BY created_at, rowid")
    }

    fn select(&self, clause: &str) -> Result<Vec<Job>> {
        let db = self.db();
        let mut statement = db.prepare(&format!("SELECT rowid,* FROM jobs {clause}"))?;
        let rows = statement
            .query_map([], read_job)?
            .collect::<Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(rowid, job)| with_position(&db, rowid, job))
            .collect()
    }

    /// Move the oldest queued job into its first working stage.
    pub fn claim_next(&self) -> Result<Option<(String, Payload)>> {
        let db = self.db();
        let next: Option<(String, String)> = db
            .query_row(
                "SELECT id,payload_json FROM jobs WHERE status='queued' ORDER BY created_at, rowid LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((id, json)) = next else {
            return Ok(None);
        };
        let payload: Payload = serde_json::from_str(&json).unwrap_or_default();
        let stage = if payload.url.is_some() {
            "downloading"
        } else {
            "extracting"
        };
        db.execute(
            "UPDATE jobs SET status=?2,stage=?2,updated_at=?3 WHERE id=?1",
            params![id, stage, now()],
        )?;
        Ok(Some((id, payload)))
    }

    /// Ignored once the job is finished or being cancelled.
    pub fn set_stage(&self, id: &str, status: JobStatus, progress: u8) -> Result<()> {
        self.db().execute(
            &format!(
                "UPDATE jobs SET status=?2,stage=?2,progress=?3,updated_at=?4 \
                 WHERE id=?1 AND status NOT IN {TERMINAL} AND status!='cancelling'"
            ),
            params![id, status.as_str(), progress.min(100), now()],
        )?;
        Ok(())
    }

    pub fn mark_cancelling(&self, id: &str) -> Result<bool> {
        let changed = self.db().execute(
            &format!("UPDATE jobs SET status='cancelling',stage='cancelling',updated_at=?2 WHERE id=?1 AND status IN {ACTIVE}"),
            params![id, now()],
        )?;
        Ok(changed > 0)
    }

    pub fn cancel_queued(&self, id: &str) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE jobs SET status='cancelled',stage='cancelled',error_message='Job dibatalkan sebelum mulai.',updated_at=?2 \
             WHERE id=?1 AND status='queued'",
            params![id, now()],
        )?;
        Ok(changed > 0)
    }

    /// The first terminal state wins.
    pub fn finish(&self, id: &str, outcome: Outcome) -> Result<()> {
        let mut timed = None;
        let (status, error, transcript, words, filename) = match outcome {
            Outcome::Done {
                transcript,
                words,
                segments,
                filename,
            } => {
                timed = Some(serde_json::to_string(&segments).unwrap_or_default());
                let words = words.map(|w| serde_json::to_string(&w).unwrap_or_default());
                (
                    JobStatus::Done,
                    None,
                    Some(transcript),
                    words,
                    Some(filename),
                )
            }
            Outcome::Error(message) => (JobStatus::Error, Some(message), None, None, None),
            Outcome::Cancelled => (
                JobStatus::Cancelled,
                Some("Job dibatalkan oleh client.".to_string()),
                None,
                None,
                None,
            ),
        };
        self.db().execute(
            &format!(
                "UPDATE jobs SET status=?2,stage=?2,progress=CASE WHEN ?2='done' THEN 100 ELSE progress END,\
                 error_message=?3,transcript=?4,words_json=?5,filename_suggestion=?6,updated_at=?7,segments_json=?8 \
                 WHERE id=?1 AND status NOT IN {TERMINAL}"
            ),
            params![id, status.as_str(), error, transcript, words, filename, now(), timed],
        )?;
        Ok(())
    }

    pub fn payload(&self, id: &str) -> Result<Option<Payload>> {
        let json: Option<String> = self
            .db()
            .query_row("SELECT payload_json FROM jobs WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    /// Finished jobs, newest first.
    pub fn history(&self) -> Result<Vec<Job>> {
        self.select("WHERE status='done' ORDER BY created_at DESC, rowid DESC")
    }

    /// Forget a finished job; unfinished ones must be cancelled first.
    pub fn delete(&self, id: &str) -> Result<Deletion> {
        let removed = self.db().execute(
            &format!("DELETE FROM jobs WHERE id=?1 AND status IN {TERMINAL}"),
            [id],
        )?;
        Ok(match removed {
            0 if self.get(id)?.is_some() => Deletion::Unfinished,
            0 => Deletion::Unknown,
            _ => Deletion::Deleted,
        })
    }

    pub fn purge_older_than(&self, age: Duration) -> Result<usize> {
        self.db().execute(
            &format!("DELETE FROM jobs WHERE status IN {TERMINAL} AND updated_at<?1"),
            params![now() - age.as_secs_f64()],
        )
    }

    /// At startup: work that was running cannot resume; queued work continues if its input still exists.
    pub fn recover(&self) -> Result<()> {
        // The work folders of interrupted jobs are of no further use.
        for job in self.select(&format!("WHERE status IN {ACTIVE}"))? {
            if let Some(payload) = self.payload(&job.id)? {
                remove_workdir(&payload);
            }
        }
        self.db().execute(
            &format!(
                "UPDATE jobs SET status='interrupted',stage='interrupted',\
                 error_message='Backend restarted before this job completed.',updated_at=?1 WHERE status IN {ACTIVE}"
            ),
            params![now()],
        )?;
        for job in self.queued()? {
            let usable = self.payload(&job.id)?.is_some_and(|p| {
                p.workdir.is_dir() && p.source.as_ref().is_none_or(|s| s.is_file())
            });
            if !usable {
                self.finish(
                    &job.id,
                    Outcome::Error("Queued job input is missing after backend restart.".into()),
                )?;
            }
        }
        Ok(())
    }
}

/// Only ever a folder this program created for a job.
pub fn remove_workdir(payload: &Payload) {
    let name = payload.workdir.file_name().and_then(|n| n.to_str());
    if name.is_some_and(|n| n.starts_with("vtt-")) && payload.workdir.is_dir() {
        if let Err(error) = std::fs::remove_dir_all(&payload.workdir) {
            eprintln!("could not remove {}: {error}", payload.workdir.display());
        }
    }
}

fn read_job(row: &Row<'_>) -> Result<(i64, Job)> {
    let status: String = row.get("status")?;
    let words: Option<String> = row.get("words_json")?;
    Ok((
        row.get("rowid")?,
        Job {
            id: row.get("id")?,
            status: JobStatus::parse(&status),
            stage: row.get("stage")?,
            progress: row.get("progress")?,
            error_message: row.get("error_message")?,
            transcript: row.get("transcript")?,
            words: words.and_then(|w| serde_json::from_str(&w).ok()),
            filename_suggestion: row.get("filename_suggestion")?,
            segments: row
                .get::<_, Option<String>>("segments_json")?
                .and_then(|s| serde_json::from_str(&s).ok()),
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            queue_position: None,
        },
    ))
}

fn with_position(db: &Connection, rowid: i64, mut job: Job) -> Result<Job> {
    job.queue_position = match job.status {
        JobStatus::Queued => Some(db.query_row(
            "SELECT COUNT(*) FROM jobs WHERE status='queued' AND (created_at,rowid) <= (?1,?2)",
            params![job.created_at, rowid],
            |row| row.get(0),
        )?),
        status if status.is_terminal() => None,
        _ => Some(0),
    };
    Ok(job)
}
