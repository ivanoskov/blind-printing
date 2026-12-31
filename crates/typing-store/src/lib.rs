//! Transactional local persistence. Display names never become paths.
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Learning {
    pub skills: typing_core::SkillBook,
    pub lessons: typing_core::LessonProgress,
    pub adaptive_completed: usize,
    pub adaptive_progress: std::collections::BTreeMap<String, usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigSchema {
    ui_language: String,
    content_language: String,
    layout: String,
    duration_secs: u64,
    word_count: usize,
    no_backtracking: bool,
    final_space: bool,
    tape: bool,
    tape_offset: f64,
    cursor: String,
    animation: String,
    theme: String,
    invert: bool,
    monochrome: bool,
    focus: bool,
    separate_input: bool,
    hide_extras: bool,
    high_contrast: bool,
}
fn validate_config(config: &Value) -> StoreResult<()> {
    let c: ConfigSchema = serde_json::from_value(config.clone())?;
    if !["en", "ru", "fr", "de", "es"].contains(&c.ui_language.as_str())
        || !["en", "ru", "fr", "de", "es"].contains(&c.content_language.as_str())
        || !["qwerty", "jcuken", "azerty", "qwertz"].contains(&c.layout.as_str())
        || !(1..=3600).contains(&c.duration_secs)
        || !(1..=10000).contains(&c.word_count)
        || !(0.0..=100.0).contains(&c.tape_offset)
        || !["bar", "underline", "block"].contains(&c.cursor.as_str())
        || !["off", "slow", "medium", "fast"].contains(&c.animation.as_str())
        || !["dark", "light", "ocean"].contains(&c.theme.as_str())
    {
        return Err(StoreError::Import("invalid settings values".into()));
    }
    let _ = (
        c.no_backtracking,
        c.final_space,
        c.tape,
        c.invert,
        c.monochrome,
        c.focus,
        c.separate_input,
        c.hide_extras,
        c.high_contrast,
    );
    Ok(())
}
fn validate_learning(value: &Value) -> StoreResult<Learning> {
    if value.is_null() {
        return Ok(Learning::default());
    }
    let learning: Learning = serde_json::from_value(value.clone())?;
    if learning.adaptive_completed > 25
        || learning.adaptive_progress.values().any(|n| *n > 25)
        || learning
            .skills
            .keys
            .values()
            .any(|k| k.correct > k.opportunities || k.latency_samples > k.correct)
    {
        return Err(StoreError::Import("invalid learning counters".into()));
    }
    Ok(learning)
}
fn merge_learning(mut old: Learning, new: Learning) -> Learning {
    old.lessons.completed.extend(new.lessons.completed);
    old.adaptive_completed = old.adaptive_completed.max(new.adaptive_completed);
    for (key, n) in new.adaptive_progress {
        let v = old.adaptive_progress.entry(key).or_default();
        *v = (*v).max(n);
    }
    for (key, n) in new.skills.keys {
        let v = old.skills.keys.entry(key).or_default();
        v.opportunities = v.opportunities.max(n.opportunities);
        v.correct = v.correct.max(n.correct);
        v.latency_total_us = v.latency_total_us.max(n.latency_total_us);
        v.latency_samples = v.latency_samples.max(n.latency_samples);
    }
    for (key, n) in new.skills.pairs {
        let v = old.skills.pairs.entry(key).or_default();
        *v = (*v).max(n);
    }
    old
}
fn validate_result(value: &Value) -> StoreResult<typing_core::SessionResult> {
    let r: typing_core::SessionResult = serde_json::from_value(value.clone())?;
    r.spec
        .validate()
        .map_err(|e| StoreError::Import(e.to_string()))?;
    if r.target.len() > 5 * 1024 * 1024
        || r.observations.len() > 2_000_000
        || !r.metrics.wpm.is_finite()
        || !r.metrics.raw_wpm.is_finite()
        || !r.metrics.cpm.is_finite()
        || !(0.0..=100.0).contains(&r.metrics.accuracy)
        || !(0.0..=1.0).contains(&r.metrics.completion)
        || r.metrics.correct_attempts > r.metrics.attempts
        || r.metrics.correct > r.metrics.correct_attempts
    {
        return Err(StoreError::Import("invalid session metrics".into()));
    }
    Ok(r)
}
pub type StoreResult<T> = Result<T, StoreError>;
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("filesystem: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported database schema {0}")]
    Schema(i64),
    #[error("invalid import: {0}")]
    Import(String),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub config: Value,
    pub learning: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub profile_id: String,
    pub created_at: i64,
    pub category: String,
    pub result: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Export {
    pub format_version: u32,
    pub profiles: Vec<Profile>,
    pub sessions: Vec<SessionRecord>,
}
pub const MAX_EXPORT_BYTES: u64 = 512 * 1024 * 1024;
pub fn write_json_atomic(path: &Path, data: &impl Serialize) -> StoreResult<()> {
    use std::io::Write;
    struct LimitedWriter<'a> {
        file: &'a mut std::fs::File,
        left: u64,
    }
    impl Write for LimitedWriter<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.len() as u64 > self.left {
                return Err(std::io::Error::other(
                    "JSON exceeds512MiB; use database backup for larger archives",
                ));
            }
            let n = self.file.write(buf)?;
            self.left -= n as u64;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.file.flush()
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(
        LimitedWriter {
            file: temp.as_file_mut(),
            left: MAX_EXPORT_BYTES,
        },
        data,
    )?;
    temp.as_file_mut().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}
pub fn read_import_file(path: &Path) -> StoreResult<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let limit = MAX_EXPORT_BYTES;
    if file.metadata()?.len() > limit {
        return Err(StoreError::Import("file exceeds 512 MiB".into()));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(StoreError::Import("file exceeds 512 MiB".into()));
    }
    Ok(bytes)
}
fn valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= 80
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub struct Store {
    conn: Connection,
    path: PathBuf,
}
impl Store {
    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > 1 {
            return Err(StoreError::Schema(version));
        }
        if version == 0 {
            conn.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE profiles(id TEXT PRIMARY KEY, name TEXT NOT NULL, config TEXT NOT NULL, learning TEXT NOT NULL);
                CREATE TABLE sessions(id TEXT PRIMARY KEY, profile_id TEXT NOT NULL REFERENCES profiles(id), created_at INTEGER NOT NULL, category TEXT NOT NULL, result TEXT NOT NULL);
                CREATE INDEX sessions_profile_date ON sessions(profile_id, created_at DESC);
                CREATE INDEX sessions_category ON sessions(profile_id, category);
                PRAGMA user_version=1; COMMIT;")?;
        }
        Ok(Self { conn, path })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn profiles(&self) -> StoreResult<Vec<Profile>> {
        let mut q = self
            .conn
            .prepare("SELECT id,name,config,learning FROM profiles ORDER BY name,id")?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        rows.map(|r| {
            let (id, name, config, learning) = r?;
            Ok(Profile {
                id,
                name,
                config: serde_json::from_str(&config)?,
                learning: serde_json::from_str(&learning)?,
            })
        })
        .collect()
    }
    pub fn create_profile(&mut self, name: &str, config: Value) -> StoreResult<Profile> {
        validate_config(&config)?;
        let name = name.trim();
        if !valid_name(name) {
            return Err(StoreError::Import(
                "profile name must contain 1–80 characters".into(),
            ));
        }
        if self
            .profiles()?
            .iter()
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            return Err(StoreError::Import("profile name already exists".into()));
        }
        let p = Profile {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            config,
            learning: Value::Null,
        };
        self.conn.execute(
            "INSERT INTO profiles VALUES (?1,?2,?3,?4)",
            params![p.id, p.name, p.config.to_string(), p.learning.to_string()],
        )?;
        Ok(p)
    }
    pub fn update_profile(&mut self, p: &Profile) -> StoreResult<()> {
        if !valid_name(&p.name)
            || self
                .profiles()?
                .iter()
                .any(|other| other.id != p.id && other.name.to_lowercase() == p.name.to_lowercase())
        {
            return Err(StoreError::Import(
                "invalid or duplicate profile name".into(),
            ));
        }
        validate_config(&p.config)?;
        let incoming = validate_learning(&p.learning)?;
        let previous: String = self.conn.query_row(
            "SELECT learning FROM profiles WHERE id=?1",
            [&p.id],
            |row| row.get(0),
        )?;
        let learning = merge_learning(
            validate_learning(&serde_json::from_str(&previous)?)?,
            incoming,
        );
        let n = self.conn.execute(
            "UPDATE profiles SET name=?2,config=?3,learning=?4 WHERE id=?1",
            params![
                p.id,
                p.name,
                p.config.to_string(),
                serde_json::to_string(&learning)?
            ],
        )?;
        if n != 1 {
            return Err(StoreError::Import("unknown profile".into()));
        }
        Ok(())
    }
    pub fn delete_profile(&mut self, id: &str) -> StoreResult<()> {
        if self.profiles()?.len() <= 1 {
            return Err(StoreError::Import("cannot delete last profile".into()));
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM sessions WHERE profile_id=?1", [id])?;
        tx.execute("DELETE FROM profiles WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_session(&mut self, r: &SessionRecord, learning: &Value) -> StoreResult<bool> {
        validate_result(&r.result)?;
        let incoming = validate_learning(learning)?;
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "INSERT OR IGNORE INTO sessions VALUES (?1,?2,?3,?4,?5)",
            params![
                r.id,
                r.profile_id,
                r.created_at,
                r.category,
                r.result.to_string()
            ],
        )?;
        if n != 0 {
            let previous: String = tx.query_row(
                "SELECT learning FROM profiles WHERE id=?1",
                [&r.profile_id],
                |row| row.get(0),
            )?;
            let merged = merge_learning(
                validate_learning(&serde_json::from_str(&previous)?)?,
                incoming,
            );
            tx.execute(
                "UPDATE profiles SET learning=?2 WHERE id=?1",
                params![r.profile_id, serde_json::to_string(&merged)?],
            )?;
        }
        tx.commit()?;
        Ok(n != 0)
    }
    pub fn history(
        &self,
        profile: &str,
        category: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> StoreResult<Vec<SessionRecord>> {
        let mut q=self.conn.prepare("SELECT id,profile_id,created_at,category,result FROM sessions WHERE profile_id=?1 AND (?2 IS NULL OR category=?2 OR category LIKE ?2||'/%') ORDER BY created_at DESC,id LIMIT ?3 OFFSET ?4")?;
        let rows = q.query_map(
            params![profile, category, limit.min(1000) as i64, offset as i64],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )?;
        rows.map(|r| {
            let (id, profile_id, created_at, category, result) = r?;
            Ok(SessionRecord {
                id,
                profile_id,
                created_at,
                category,
                result: serde_json::from_str(&result)?,
            })
        })
        .collect()
    }
    pub fn records(&self, profile: &str) -> StoreResult<Vec<SessionRecord>> {
        let mut q=self.conn.prepare("SELECT id,profile_id,created_at,category,result FROM (SELECT *,ROW_NUMBER() OVER (PARTITION BY category ORDER BY CAST(json_extract(result,'$.metrics.wpm') AS REAL) DESC,created_at DESC) AS rank FROM sessions WHERE profile_id=?1 AND json_extract(result,'$.completed')=1 AND json_extract(result,'$.metrics.elapsed_us')>=1000000 AND json_array_length(json_extract(result,'$.integrity_flags'))=0) WHERE rank=1 ORDER BY category")?;
        let rows = q.query_map([profile], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|r| {
            let (id, profile_id, created_at, category, result) = r?;
            Ok(SessionRecord {
                id,
                profile_id,
                created_at,
                category,
                result: serde_json::from_str(&result)?,
            })
        })
        .collect()
    }
    pub fn export(&self) -> StoreResult<Export> {
        let profiles = self.profiles()?;
        let mut sessions = Vec::new();
        for p in &profiles {
            let mut offset = 0;
            loop {
                let batch = self.history(&p.id, None, offset, 1000)?;
                if batch.is_empty() {
                    break;
                }
                offset += batch.len();
                sessions.extend(batch);
            }
        }
        Ok(Export {
            format_version: 1,
            profiles,
            sessions,
        })
    }
    pub fn backup(&self, path: impl AsRef<Path>) -> StoreResult<()> {
        let mut dest = Connection::open(path)?;
        let backup = rusqlite::backup::Backup::new(&self.conn, &mut dest)?;
        backup.run_to_completion(64, std::time::Duration::from_millis(1), None)?;
        Ok(())
    }
    pub fn import(&mut self, data: &Export) -> StoreResult<(usize, usize)> {
        if data.format_version != 1 {
            return Err(StoreError::Import("unsupported export version".into()));
        }
        if data.profiles.len() > 10000 || data.sessions.len() > 1_000_000 {
            return Err(StoreError::Import("import too large".into()));
        }
        for p in &data.profiles {
            validate_config(&p.config)?;
            validate_learning(&p.learning)?;
            if !valid_name(&p.name) || Uuid::parse_str(&p.id).is_err() {
                return Err(StoreError::Import("invalid profile".into()));
            }
        }
        let existing = self.profiles()?;
        let mut names = std::collections::BTreeMap::new();
        for p in existing.iter().chain(data.profiles.iter()) {
            if let Some(id) = names.insert(p.name.to_lowercase(), p.id.clone())
                && id != p.id
            {
                return Err(StoreError::Import("duplicate profile names".into()));
            }
        }
        for s in &data.sessions {
            validate_result(&s.result)?;
            if Uuid::parse_str(&s.id).is_err() {
                return Err(StoreError::Import("invalid session ID".into()));
            }
        }
        let tx = self.conn.transaction()?;
        let mut pc = 0;
        let mut sc = 0;
        for p in &data.profiles {
            pc += tx.execute(
                "INSERT OR IGNORE INTO profiles VALUES(?1,?2,?3,?4)",
                params![p.id, p.name, p.config.to_string(), p.learning.to_string()],
            )?;
        }
        for s in &data.sessions {
            sc += tx.execute(
                "INSERT OR IGNORE INTO sessions VALUES(?1,?2,?3,?4,?5)",
                params![
                    s.id,
                    s.profile_id,
                    s.created_at,
                    s.category,
                    s.result.to_string()
                ],
            )?;
        }
        for p in &data.profiles {
            let old: String = tx.query_row(
                "SELECT learning FROM profiles WHERE id=?1",
                [&p.id],
                |row| row.get(0),
            )?;
            let mut learning = validate_learning(&serde_json::from_str(&old)?)?;
            let incoming = validate_learning(&p.learning)?;
            learning.lessons = typing_core::LessonProgress::default();
            learning.adaptive_completed =
                learning.adaptive_completed.max(incoming.adaptive_completed);
            for (key, value) in incoming.adaptive_progress {
                let old = learning.adaptive_progress.entry(key).or_default();
                *old = (*old).max(value);
            }
            learning.skills = typing_core::SkillBook::default();
            let mut q = tx.prepare(
                "SELECT result FROM sessions WHERE profile_id=?1 ORDER BY created_at,id",
            )?;
            let rows = q.query_map([&p.id], |r| r.get::<_, String>(0))?;
            let mut results = Vec::new();
            for row in rows {
                let result = validate_result(&serde_json::from_str(&row?)?)?;
                learning.skills.observe(&result);
                if result.spec.lesson.is_some() {
                    results.push(result);
                }
            }
            for _ in 0..64 {
                let before = learning.lessons.completed.len();
                for result in &results {
                    if let Some(id) = &result.spec.lesson {
                        for lesson in typing_core::courses(result.spec.language, result.spec.layout)
                        {
                            if &lesson.id == id {
                                for exercise in &lesson.exercises {
                                    learning.lessons.complete(&lesson, exercise, result);
                                }
                            }
                        }
                    }
                }
                if learning.lessons.completed.len() == before {
                    break;
                }
            }
            drop(q);
            tx.execute(
                "UPDATE profiles SET learning=?2 WHERE id=?1",
                params![p.id, serde_json::to_string(&learning)?],
            )?;
        }
        tx.commit()?;
        Ok((pc, sc))
    }
}
#[derive(Debug)]
pub enum Job {
    Update(Profile),
    Save(SessionRecord, Value),
    Create(String, Value),
    Delete(String),
    Export(PathBuf),
    WriteJson(PathBuf, Value),
    Import(PathBuf),
    History {
        profile: String,
        category: Option<String>,
        offset: usize,
    },
    Records(String),
    Shutdown,
}
#[derive(Debug)]
pub enum Reply {
    Updated,
    Saved {
        id: String,
        inserted: bool,
    },
    Profiles(Vec<Profile>),
    Exported(PathBuf),
    Imported {
        profiles: Vec<Profile>,
        counts: (usize, usize),
    },
    History {
        profile: String,
        rows: Vec<SessionRecord>,
    },
    Records {
        profile: String,
        rows: Vec<SessionRecord>,
    },
    Error(String),
    Stopped,
}
#[derive(Debug)]
pub struct Request {
    pub id: u64,
    pub job: Job,
}
#[derive(Debug)]
pub struct Response {
    pub id: u64,
    pub reply: Reply,
}
pub struct Worker {
    pub jobs: SyncSender<Request>,
    pub replies: Receiver<Response>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub fn spawn(store: Store) -> Self {
        let (tx, rx) = mpsc::sync_channel(64);
        let (rtx, rrx) = mpsc::sync_channel(64);
        let handle = thread::spawn(move || {
            let mut store = store;
            while let Ok(request) = rx.recv() {
                let request: Request = request;
                let reply = match request.job {
                    Job::Update(p) => store.update_profile(&p).map(|_| Reply::Updated),
                    Job::Save(s, l) => store
                        .save_session(&s, &l)
                        .map(|inserted| Reply::Saved { id: s.id, inserted }),
                    Job::Create(name, cfg) => store
                        .create_profile(&name, cfg)
                        .and_then(|_| store.profiles())
                        .map(Reply::Profiles),
                    Job::Delete(id) => store
                        .delete_profile(&id)
                        .and_then(|_| store.profiles())
                        .map(Reply::Profiles),
                    Job::Export(path) => (|| {
                        let data = store.export()?;
                        write_json_atomic(&path, &data)?;
                        Ok(Reply::Exported(path))
                    })(),
                    Job::WriteJson(path, data) => (|| {
                        write_json_atomic(&path, &data)?;
                        Ok(Reply::Exported(path))
                    })(),
                    Job::Import(path) => (|| {
                        let bytes = read_import_file(&path)?;
                        let data: Export = serde_json::from_slice(&bytes)?;
                        let backup = store.path.with_extension("before-import.db");
                        store.backup(backup)?;
                        let counts = store.import(&data)?;
                        Ok(Reply::Imported {
                            profiles: store.profiles()?,
                            counts,
                        })
                    })(),
                    Job::Records(profile) => store
                        .records(&profile)
                        .map(|rows| Reply::Records { profile, rows }),
                    Job::History {
                        profile,
                        category,
                        offset,
                    } => store
                        .history(&profile, category.as_deref(), offset, 8)
                        .map(|rows| Reply::History { profile, rows }),
                    Job::Shutdown => {
                        let _ = rtx.send(Response {
                            id: request.id,
                            reply: Reply::Stopped,
                        });
                        break;
                    }
                }
                .unwrap_or_else(|e| Reply::Error(e.to_string()));
                if rtx
                    .send(Response {
                        id: request.id,
                        reply,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            jobs: tx,
            replies: rrx,
            handle: Some(handle),
        }
    }
    pub fn shutdown(mut self) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut request = Some(Request {
            id: u64::MAX,
            job: Job::Shutdown,
        });
        let mut stopped = false;
        while std::time::Instant::now() < deadline {
            if let Some(r) = request.take() {
                match self.jobs.try_send(r) {
                    Ok(()) => {}
                    Err(mpsc::TrySendError::Full(r)) => request = Some(r),
                    Err(mpsc::TrySendError::Disconnected(_)) => {
                        stopped = true;
                        break;
                    }
                }
            }
            match self
                .replies
                .recv_timeout(std::time::Duration::from_millis(10))
            {
                Ok(Response {
                    reply: Reply::Stopped,
                    ..
                }) => {
                    stopped = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    stopped = true;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        if stopped && let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        stopped
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Value {
        serde_json::json!({"ui_language":"en","content_language":"en","layout":"qwerty","duration_secs":60,"word_count":25,"no_backtracking":false,"final_space":true,"tape":false,"tape_offset":50.0,"cursor":"bar","animation":"off","theme":"dark","invert":false,"monochrome":false,"focus":false,"separate_input":false,"hide_extras":false,"high_contrast":false})
    }
    fn record(profile: &str, date: i64) -> SessionRecord {
        let spec = typing_core::SessionSpec {
            mode: typing_core::TestMode::Text,
            rules: typing_core::SessionRules {
                require_final_space: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut engine = typing_core::Engine::new(spec, "cat".into()).unwrap();
        for (i, g) in ["c", "a", "t"].iter().enumerate() {
            engine.apply(
                typing_core::InputAction::Text((*g).into()),
                i as u64 * 1_000_000,
            );
        }
        SessionRecord {
            id: Uuid::new_v4().to_string(),
            profile_id: profile.into(),
            created_at: date,
            category: "text".into(),
            result: serde_json::to_value(engine.result().unwrap()).unwrap(),
        }
    }
    #[test]
    fn atomic_dedup_and_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path().join("a.db")).unwrap();
        let p = s.create_profile("../name", config()).unwrap();
        let r = record(&p.id, 4);
        let mut learning = Learning::default();
        learning
            .skills
            .observe(&serde_json::from_value(r.result.clone()).unwrap());
        let l = serde_json::to_value(&learning).unwrap();
        assert!(s.save_session(&r, &l).unwrap());
        assert!(!s.save_session(&r, &Value::Null).unwrap());
        assert!(!s.profiles().unwrap()[0].learning.is_null());
        s.backup(d.path().join("backup.db")).unwrap();
        let e = s.export().unwrap();
        let mut other = Store::open(d.path().join("b.db")).unwrap();
        assert_eq!(other.import(&e).unwrap(), (1, 1));
        assert_eq!(other.import(&e).unwrap(), (0, 0));
        assert_eq!(other.history(&p.id, None, 0, 10).unwrap().len(), 1);
        assert_eq!(other.records(&p.id).unwrap().len(), 1);
    }
    #[test]
    fn failed_import_rolls_back() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path().join("a.db")).unwrap();
        let p = Profile {
            id: Uuid::new_v4().to_string(),
            name: "a".into(),
            config: config(),
            learning: Value::Null,
        };
        let r = record(&Uuid::new_v4().to_string(), 1);
        assert!(
            s.import(&Export {
                format_version: 1,
                profiles: vec![p],
                sessions: vec![r]
            })
            .is_err()
        );
        assert!(s.profiles().unwrap().is_empty());
    }
    #[test]
    fn newer_schema_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.db");
        Connection::open(&p)
            .unwrap()
            .execute_batch("PRAGMA user_version=2")
            .unwrap();
        assert!(matches!(Store::open(p), Err(StoreError::Schema(2))));
    }
    #[test]
    fn existing_profile_import_rebuilds_skills() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path().join("a.db")).unwrap();
        let p = s.create_profile("a", config()).unwrap();
        let r = record(&p.id, 1);
        s.save_session(&r, &Value::Null).unwrap();
        let mut incoming = p.clone();
        let mut l = Learning::default();
        l.lessons.completed.insert("en-qwerty-1-1".into());
        incoming.learning = serde_json::to_value(l).unwrap();
        let r2 = record(&p.id, 2);
        s.import(&Export {
            format_version: 1,
            profiles: vec![incoming],
            sessions: vec![r2],
        })
        .unwrap();
        let learning = validate_learning(&s.profiles().unwrap()[0].learning).unwrap();
        assert_eq!(learning.skills.keys["en:qwerty:c"].opportunities, 2);
        assert!(!learning.lessons.completed.contains("en-qwerty-1-1"));
    }
    #[test]
    fn oversized_and_invalid_schema_rejected() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("huge.json");
        std::fs::File::create(&f)
            .unwrap()
            .set_len(MAX_EXPORT_BYTES + 1)
            .unwrap();
        assert!(read_import_file(&f).is_err());
        let mut s = Store::open(d.path().join("a.db")).unwrap();
        let p = Profile {
            id: Uuid::new_v4().to_string(),
            name: "a".into(),
            config: serde_json::json!({"random":"garbage"}),
            learning: Value::Null,
        };
        assert!(
            s.import(&Export {
                format_version: 1,
                profiles: vec![p],
                sessions: vec![]
            })
            .is_err()
        );
    }
    #[test]
    fn saturated_worker_shutdown_does_not_deadlock() {
        let d = tempfile::tempdir().unwrap();
        let mut store = Store::open(d.path().join("a.db")).unwrap();
        let p = store.create_profile("a", config()).unwrap();
        let worker = Worker::spawn(store);
        for id in 0..256 {
            if worker
                .jobs
                .try_send(Request {
                    id,
                    job: Job::Update(p.clone()),
                })
                .is_err()
            {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        for id in 256..512 {
            if worker
                .jobs
                .try_send(Request {
                    id,
                    job: Job::Update(p.clone()),
                })
                .is_err()
            {
                break;
            }
        }
        let start = std::time::Instant::now();
        assert!(worker.shutdown());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
    #[test]
    fn older_retry_does_not_roll_back_learning() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path().join("a.db")).unwrap();
        let p = s.create_profile("a", config()).unwrap();
        let first = record(&p.id, 1);
        let second = record(&p.id, 2);
        let mut old = Learning::default();
        old.skills
            .observe(&serde_json::from_value(first.result.clone()).unwrap());
        old.lessons.completed.insert("lesson-one".into());
        old.adaptive_progress.insert("en:qwerty:a".into(), 3);
        let mut latest = old.clone();
        latest
            .skills
            .observe(&serde_json::from_value(second.result.clone()).unwrap());
        latest.lessons.completed.insert("lesson-two".into());
        latest.adaptive_progress.insert("en:qwerty:a".into(), 6);
        s.save_session(&second, &serde_json::to_value(latest).unwrap())
            .unwrap();
        s.save_session(&first, &serde_json::to_value(old).unwrap())
            .unwrap();
        let actual = validate_learning(&s.profiles().unwrap()[0].learning).unwrap();
        assert_eq!(actual.skills.keys["en:qwerty:c"].opportunities, 2);
        assert!(actual.lessons.completed.contains("lesson-two"));
        assert_eq!(actual.adaptive_progress["en:qwerty:a"], 6);
    }
    #[test]
    fn failed_atomic_export_preserves_previous_file() {
        struct Broken;
        impl Serialize for Broken {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeSeq;
                let mut seq = s.serialize_seq(None)?;
                seq.serialize_element("partially written")?;
                Err(serde::ser::Error::custom(
                    "deliberate serialization failure",
                ))
            }
        }
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("export.json");
        std::fs::write(&path, b"previous archive").unwrap();
        assert!(write_json_atomic(&path, &Broken).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"previous archive");
    }
}
