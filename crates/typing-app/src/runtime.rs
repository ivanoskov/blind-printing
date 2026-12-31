use crate::{
    cli::Cli,
    diagnostics::{AppResult, RecordedReplay, unix_seconds},
};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, IsTerminal, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use typing_core::{
    self as core, Engine, InputAction, KeyboardLayout, Language, Phase, Preset, Replay,
    SessionResult, SessionRules, SessionSpec, TestMode, TimedAction,
};
use typing_store::{Job, Profile, Reply, Request, SessionRecord, Store, Worker};
use typing_ui::{
    AdaptiveView, AppModel, LessonView, Mark, ResultView, SessionView, Settings, Ui, UiAction,
};

use typing_store::Learning;
#[derive(Clone)]
enum Practice {
    Test,
    Lesson { lesson: String, exercise: usize },
    Adaptive { target: String },
}

pub fn settings_with_cli(mut s: Settings, cli: &Cli) -> Settings {
    if let Some(v) = &cli.ui_language {
        s.ui_language = v.clone();
    }
    if let Some(v) = &cli.language {
        s.content_language = v.clone();
    }
    if let Some(v) = &cli.layout {
        s.layout = v.clone();
    }
    if let Some(v) = cli.duration {
        s.duration_secs = v;
    }
    if let Some(v) = cli.words {
        s.word_count = v;
    }
    if cli.no_backtracking {
        s.no_backtracking = true;
    }
    if cli.no_final_space {
        s.final_space = false;
    }
    s.validate();
    s
}
pub fn spec_from_settings(s: &Settings) -> SessionSpec {
    SessionSpec {
        mode: TestMode::Time {
            seconds: s.duration_secs as u32,
        },
        language: language(&s.content_language),
        layout: layout(&s.layout),
        preset: Preset::Words,
        rules: SessionRules {
            allow_corrections: !s.no_backtracking,
            require_final_space: s.final_space,
            strict: false,
        },
        seed: unix_seconds() as u64,
        lesson: None,
    }
}
fn language(s: &str) -> Language {
    match s {
        "ru" => Language::Russian,
        "fr" => Language::French,
        "de" => Language::German,
        "es" => Language::Spanish,
        _ => Language::English,
    }
}
fn layout(s: &str) -> KeyboardLayout {
    match s {
        "jcuken" => KeyboardLayout::Jcuken,
        "azerty" => KeyboardLayout::Azerty,
        "qwertz" => KeyboardLayout::Qwertz,
        _ => KeyboardLayout::Qwerty,
    }
}
fn category(result: &SessionResult) -> String {
    let mode = match &result.spec.mode {
        TestMode::Time { seconds } => format!("time-{seconds}"),
        TestMode::Words { count } => format!("words-{count}"),
        TestMode::Text => {
            let mut hash = 14695981039346656037u64;
            for b in result.target.as_bytes() {
                hash ^= *b as u64;
                hash = hash.wrapping_mul(1099511628211);
            }
            format!("text-{hash:016x}")
        }
    };
    format!(
        "{}/{}/{}/{}/{}/{}{}",
        result.spec.language.code(),
        result.spec.layout.code(),
        mode,
        result.spec.preset.name(),
        if result.spec.rules.allow_corrections {
            "edit"
        } else {
            "strict"
        },
        if result.spec.rules.require_final_space {
            "space"
        } else {
            "end"
        },
        result
            .spec
            .lesson
            .as_ref()
            .map(|s| format!("/{s}"))
            .unwrap_or_default()
    )
}
fn result_view(r: &SessionRecord) -> Option<ResultView> {
    let result: SessionResult = serde_json::from_value(r.result.clone()).ok()?;
    Some(view_result(&result, &r.id, &r.category, r.created_at))
}
fn view_result(r: &SessionResult, id: &str, cat: &str, date: i64) -> ResultView {
    ResultView {
        id: id.into(),
        category: cat.into(),
        language: r.spec.language.code().into(),
        layout: r.spec.layout.code().into(),
        timestamp: utc_date(date),
        correct_wpm: r.metrics.wpm,
        raw_wpm: r.metrics.raw_wpm,
        cpm: r.metrics.cpm,
        accuracy: r.metrics.accuracy,
        substitutions: r.metrics.substitutions as usize,
        extras: r.metrics.extras as usize,
        omissions: r.metrics.omissions as usize,
        duration_secs: r.metrics.elapsed_us as f64 / 1e6,
        wall_duration_secs: r.metrics.wall_elapsed_us as f64 / 1e6,
        samples: graph_samples(r),
        valid: r.completed && r.integrity_flags.is_empty() && r.metrics.elapsed_us >= 1_000_000,
    }
}

fn graph_samples(r: &SessionResult) -> Vec<f64> {
    let count =
        ((r.metrics.elapsed_us.saturating_add(999999)) / 1_000_000).clamp(1, 36000) as usize;
    let mut samples = vec![0.0; count];
    for b in &r.buckets {
        if let Some(v) = samples.get_mut(b.second as usize) {
            let remaining = r
                .metrics
                .elapsed_us
                .saturating_sub(b.second as u64 * 1_000_000);
            let span = remaining.clamp(1, 1_000_000) as f64 / 1e6;
            *v = b.correct as f64 * 12.0 / span;
        }
    }
    samples
}
fn utc_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let daysec = seconds.rem_euclid(86400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}Z",
        daysec / 3600,
        (daysec / 60) % 60
    )
}

struct App {
    ui: Ui,
    model: AppModel,
    profiles: Vec<Profile>,
    profile: usize,
    learning: Learning,
    engine: Option<Engine>,
    practice: Practice,
    replay: Option<Replay>,
    worker: Worker,
    queued: VecDeque<Request>,
    pending: BTreeMap<u64, String>,
    next_job: u64,
    unsaved: BTreeMap<String, (SessionRecord, serde_json::Value)>,
    save_ops: BTreeMap<u64, String>,
    retry_at: Instant,
    #[cfg(unix)]
    suspend_requested: bool,
    record_error: Option<String>,
    seed: u64,
    quit: bool,
    record: Option<std::path::PathBuf>,
    dir: std::path::PathBuf,
}
impl App {
    fn new(cli: &Cli, dir: &Path) -> AppResult<Self> {
        let mut store = Store::open(dir.join("typing.db"))?;
        let mut profiles = store.profiles()?;
        if profiles.is_empty() {
            profiles
                .push(store.create_profile("Default", serde_json::to_value(Settings::default())?)?);
        }
        let profile = if let Some(name) = &cli.profile {
            match profiles.iter().position(|p| &p.name == name) {
                Some(i) => i,
                None => {
                    profiles.push(
                        store.create_profile(name, serde_json::to_value(Settings::default())?)?,
                    );
                    profiles.len() - 1
                }
            }
        } else {
            0
        };
        let settings = settings_with_cli(
            serde_json::from_value(profiles[profile].config.clone()).unwrap_or_default(),
            cli,
        );
        let learning =
            serde_json::from_value(profiles[profile].learning.clone()).unwrap_or_default();
        let history = store.history(&profiles[profile].id, None, 0, 8)?;
        let records = store.records(&profiles[profile].id)?;
        let model = AppModel {
            profile: profiles[profile].name.clone(),
            profiles: profiles.iter().map(|p| p.name.clone()).collect(),
            settings,
            history: history.iter().filter_map(result_view).collect(),
            records: records.iter().filter_map(result_view).collect(),
            save_status: "Saved".into(),
            ..Default::default()
        };
        let mut a = Self {
            ui: Ui::default(),
            model,
            profiles,
            profile,
            learning,
            engine: None,
            practice: Practice::Test,
            replay: None,
            worker: Worker::spawn(store),
            queued: VecDeque::new(),
            pending: BTreeMap::new(),
            next_job: 1,
            unsaved: BTreeMap::new(),
            save_ops: BTreeMap::new(),
            retry_at: Instant::now(),
            #[cfg(unix)]
            suspend_requested: false,
            record_error: None,
            seed: unix_seconds() as u64,
            quit: false,
            record: cli.record.clone(),
            dir: dir.into(),
        };
        a.refresh_learning();
        Ok(a)
    }
    fn queue(&mut self, job: Job, label: &str) {
        if matches!(&job, Job::History { .. } | Job::Records(_) | Job::Update(_)) {
            let index = self.queued.iter().position(|r| match (&job, &r.job) {
                (Job::History { profile: a, .. }, Job::History { profile: b, .. }) => a == b,
                (Job::Records(a), Job::Records(b)) => a == b,
                (Job::Update(a), Job::Update(b)) => a.id == b.id,
                _ => false,
            });
            if let Some(i) = index
                && let Some(old) = self.queued.remove(i)
            {
                self.pending.remove(&old.id);
            }
        }
        if self.queued.len() >= 64 {
            self.model.save_status = "Storage queue full; operation not accepted".into();
            return;
        }
        let id = self.next_job;
        self.next_job += 1;
        self.pending.insert(id, label.into());
        self.queued.push_back(Request { id, job });
        self.model.save_status = format!("Pending: {label}");
        self.flush_jobs();
    }
    fn queue_save(&mut self, id: &str) {
        if self.save_ops.values().any(|existing| existing == id) {
            return;
        }
        if self.queued.len() >= 64
            && let Some(i) = self.queued.iter().position(|r| {
                matches!(
                    r.job,
                    Job::History { .. } | Job::Records(_) | Job::Update(_)
                )
            })
            && let Some(r) = self.queued.remove(i)
        {
            self.pending.remove(&r.id);
        }
        if self.queued.len() >= 64 {
            self.model.save_status = "Pending: completed result retained for retry".into();
            return;
        }
        if let Some((record, learning)) = self.unsaved.get(id).cloned() {
            let operation = self.next_job;
            self.queue(Job::Save(record, learning), "session");
            if self.pending.contains_key(&operation) {
                self.save_ops.insert(operation, id.into());
            }
        }
    }
    fn retry_unsaved(&mut self) {
        if Instant::now() < self.retry_at {
            return;
        }
        self.retry_at = Instant::now() + Duration::from_secs(2);
        let ids: Vec<_> = self.unsaved.keys().cloned().collect();
        for id in ids {
            self.queue_save(&id);
        }
    }
    fn spool_unsaved(&self) -> AppResult<Option<std::path::PathBuf>> {
        if self.unsaved.is_empty() {
            return Ok(None);
        }
        let path = self
            .dir
            .join(format!("typing-unsaved-{}.json", uuid::Uuid::new_v4()));
        let export = typing_store::Export {
            format_version: 1,
            profiles: self.profiles.clone(),
            sessions: self.unsaved.values().map(|(r, _)| r.clone()).collect(),
        };
        typing_store::write_json_atomic(&path, &export)?;
        Ok(Some(path))
    }
    fn flush_jobs(&mut self) {
        while let Some(r) = self.queued.pop_front() {
            match self.worker.jobs.try_send(r) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(r)) => {
                    self.queued.push_front(r);
                    break;
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(r)) => {
                    self.pending.remove(&r.id);
                    self.save_ops.remove(&r.id);
                    self.model.save_status =
                        "Failed: storage worker stopped; completed results retained".into();
                    break;
                }
            }
        }
    }
    fn replies(&mut self) -> bool {
        let mut changed = false;
        while let Ok(response) = self.worker.replies.try_recv() {
            changed = true;
            let label = self
                .pending
                .remove(&response.id)
                .unwrap_or_else(|| "storage".into());
            match response.reply {
                Reply::Updated => {
                    self.model.save_status = format!("Saved: {label}");
                }
                Reply::Saved { id, .. } => {
                    self.unsaved.remove(&id);
                    self.save_ops.remove(&response.id);
                    self.model.save_status = format!("Saved: {label}");
                }
                Reply::History { profile, rows } => {
                    if profile == self.profiles[self.profile].id {
                        self.model.history = rows.iter().filter_map(result_view).collect();
                    }
                }
                Reply::Records { profile, rows } => {
                    if profile == self.profiles[self.profile].id {
                        self.model.records = rows.iter().filter_map(result_view).collect();
                    }
                }
                Reply::Profiles(profiles) => self.replace_profiles(profiles),
                Reply::Imported { profiles, counts } => {
                    self.replace_profiles(profiles);
                    self.model.save_status =
                        format!("Imported {} profiles, {} sessions", counts.0, counts.1);
                    self.load_history(0, "all");
                }
                Reply::Exported(path) => {
                    self.model.save_status = format!("Written: {}", path.display())
                }
                Reply::Error(e) => {
                    self.save_ops.remove(&response.id);
                    self.retry_at = Instant::now() + Duration::from_secs(2);
                    tracing::error!(operation = label, error = e, "storage operation failed");
                    self.model.save_status = format!("Failed {label}: {e}");
                }
                Reply::Stopped => {}
            }
        }
        self.flush_jobs();
        self.retry_unsaved();
        if self.pending.is_empty()
            && self.unsaved.is_empty()
            && self.model.save_status.starts_with("Pending:")
        {
            self.model.save_status = "Saved".into();
        }
        changed
    }
    fn replace_profiles(&mut self, profiles: Vec<Profile>) {
        let name = self.model.profile.clone();
        self.profiles = profiles;
        self.profile = self
            .profiles
            .iter()
            .position(|p| p.name == name)
            .unwrap_or(0);
        self.model.profiles = self.profiles.iter().map(|p| p.name.clone()).collect();
        self.select_current();
    }
    fn select_current(&mut self) {
        if let Some(p) = self.profiles.get(self.profile) {
            self.model.profile = p.name.clone();
            self.model.settings = serde_json::from_value(p.config.clone()).unwrap_or_default();
            self.model.settings.validate();
            self.learning = serde_json::from_value(p.learning.clone()).unwrap_or_default();
            self.engine = None;
            self.model.session = None;
            self.model.result = None;
            self.model.history.clear();
            self.model.records.clear();
            self.refresh_learning();
        }
    }
    fn refresh_learning(&mut self) {
        let courses = core::courses(
            language(&self.model.settings.content_language),
            layout(&self.model.settings.layout),
        );
        self.model.lessons = courses
            .iter()
            .map(|l| LessonView {
                id: l.id.clone(),
                title: l.title.clone(),
                keys: l.keys.join(" "),
                completed: l
                    .exercises
                    .iter()
                    .filter(|e| self.learning.lessons.completed.contains(&e.id))
                    .count(),
                total: l.exercises.len(),
                unlocked: self.learning.lessons.is_unlocked(l),
                exercises: l.exercises.iter().map(|e| e.title.clone()).collect(),
            })
            .collect();
        let plan = self.learning.skills.adaptive_plan(
            language(&self.model.settings.content_language),
            layout(&self.model.settings.layout),
            self.seed,
        );
        let available = plan.pool.clone();
        let progress_key = format!(
            "{}:{}:{}",
            self.model.settings.content_language, self.model.settings.layout, plan.target
        );
        self.learning.adaptive_completed = *self
            .learning
            .adaptive_progress
            .get(&progress_key)
            .unwrap_or(&0);
        self.model.adaptive = AdaptiveView {
            target: plan.target,
            explanation: plan.explanation,
            completed: self.learning.adaptive_completed.min(25),
            total: 25,
            mastered: plan.mastered.join(" "),
            available: available.join(" "),
            locked: plan.locked.join(" "),
            confidence: plan.confidence,
        };
    }
    fn load_history(&mut self, offset: usize, filter: &str) {
        let p = self.profiles[self.profile].id.clone();
        let category = if filter == "all" || filter.is_empty() {
            None
        } else {
            Some(filter.into())
        };
        self.queue(
            Job::History {
                profile: p.clone(),
                category,
                offset,
            },
            "history",
        );
        self.queue(Job::Records(p), "records");
    }
    fn action(&mut self, action: UiAction, now: u64) -> AppResult<()> {
        match action {
            UiAction::Start(request) => {
                if let Err(e) = self.start(request) {
                    self.ui.start_failed();
                    return Err(e);
                }
            }
            UiAction::Text(text) => self.input(InputAction::Text(text), now)?,
            UiAction::Backspace => self.input(InputAction::Backspace, now)?,
            UiAction::DeleteWord => self.input(InputAction::DeleteWord, now)?,
            UiAction::Pause => self.input(InputAction::Pause, now)?,
            UiAction::Resume => self.input(InputAction::Resume, now)?,
            UiAction::RejectedPaste => self.input(InputAction::PasteRejected, now)?,
            UiAction::Abort => {
                self.input(InputAction::Abort, now)?;
                self.engine = None;
                self.model.session = None;
                self.ui.show_home();
            }
            UiAction::SettingsChanged(mut s) => {
                s.validate();
                self.model.settings = s;
                self.profiles[self.profile].config = serde_json::to_value(&self.model.settings)?;
                self.queue(Job::Update(self.profiles[self.profile].clone()), "settings");
                self.refresh_learning();
            }
            UiAction::SelectProfile(name) => {
                if let Some(i) = self.profiles.iter().position(|p| p.name == name) {
                    self.profile = i;
                    self.select_current();
                    self.load_history(0, "all");
                }
            }
            UiAction::CreateProfile(name) => {
                self.queue(
                    Job::Create(name, serde_json::to_value(Settings::default())?),
                    "create profile",
                );
            }
            UiAction::DeleteProfile(name) => {
                if let Some(p) = self.profiles.iter().find(|p| p.name == name) {
                    self.queue(Job::Delete(p.id.clone()), "delete profile");
                }
            }
            UiAction::LoadHistory { offset, filter } => self.load_history(offset, &filter),
            UiAction::Export => {
                if let Some(path) = self.spool_unsaved()? {
                    self.model.save_status = format!("Unsaved results: {}", path.display());
                }
                self.queue(Job::Export(self.dir.join("typing-export.json")), "export")
            }
            UiAction::Import(path) => self.queue(Job::Import(path.into()), "import"),
            UiAction::Quit => self.quit = true,
        }
        Ok(())
    }
    fn start(&mut self, r: typing_ui::TestRequest) -> AppResult<()> {
        if self
            .unsaved
            .values()
            .any(|(record, _)| record.profile_id == self.profiles[self.profile].id)
            || self.unsaved.len() >= 16
            || self.queued.len() >= 48
            || self
                .pending
                .values()
                .filter(|label| label.as_str() == "session")
                .count()
                >= 16
        {
            return Err("storage is catching up; wait until saves are confirmed before starting another test".into());
        }
        let mut spec = spec_from_settings(&self.model.settings);
        let previous_seed = self.seed;
        self.seed = self.seed.wrapping_add(1);
        spec.seed = self.seed;
        let mut custom = r.text.as_deref();
        let owned: String;
        self.practice = Practice::Test;
        match r.mode {
            typing_ui::TestMode::Time => {
                spec.mode = TestMode::Time {
                    seconds: r.duration_secs.clamp(1, 3600) as u32,
                }
            }
            typing_ui::TestMode::Words => {
                spec.mode = TestMode::Words {
                    count: r.word_count.clamp(1, 10000) as u32,
                }
            }
            typing_ui::TestMode::Text => spec.mode = TestMode::Text,
            typing_ui::TestMode::Numbers
            | typing_ui::TestMode::Punctuation
            | typing_ui::TestMode::Mixed => {
                spec.mode = TestMode::Words {
                    count: r.word_count.clamp(1, 10000) as u32,
                };
                spec.preset = match r.mode {
                    typing_ui::TestMode::Numbers => Preset::Numbers,
                    typing_ui::TestMode::Punctuation => Preset::Punctuation,
                    _ => Preset::Mixed,
                };
            }
            typing_ui::TestMode::Lesson => {
                let courses = core::courses(spec.language, spec.layout);
                let lesson = courses
                    .iter()
                    .find(|l| Some(&l.id) == r.lesson_id.as_ref())
                    .ok_or("unknown lesson")?;
                if !self.learning.lessons.is_unlocked(lesson) {
                    return Err("lesson is locked; complete prerequisites".into());
                }
                let exercise = lesson.exercises.get(r.exercise).ok_or("unknown exercise")?;
                owned = exercise.text.clone();
                custom = Some(&owned);
                spec.mode = TestMode::Text;
                spec.rules.strict = true;
                spec.rules.allow_corrections = false;
                spec.lesson = Some(lesson.id.clone());
                self.practice = Practice::Lesson {
                    lesson: lesson.id.clone(),
                    exercise: r.exercise,
                };
            }
            typing_ui::TestMode::Adaptive => {
                let plan =
                    self.learning
                        .skills
                        .adaptive_plan(spec.language, spec.layout, previous_seed);
                owned = plan.text;
                custom = Some(&owned);
                spec.mode = TestMode::Text;
                self.practice = Practice::Adaptive {
                    target: plan.target,
                };
            }
        }
        let target = core::prepare_text(&spec, custom)?;
        let e = Engine::new(spec.clone(), target.clone())?;
        self.ui.set_prepared_text(&target);
        self.replay = if self.record.is_some() {
            Some(Replay {
                version: 1,
                spec,
                target,
                events: Vec::new(),
            })
        } else {
            None
        };
        self.engine = Some(e);
        self.model.session = None;
        self.model.result = None;
        self.ui.show_training();
        self.update_session(0);
        Ok(())
    }
    fn input(&mut self, action: InputAction, now: u64) -> AppResult<()> {
        let Some(engine) = self.engine.as_mut() else {
            return Ok(());
        };
        if self
            .replay
            .as_ref()
            .is_some_and(|r| r.events.len() >= 1_000_000)
        {
            self.replay = None;
            engine.mark_integrity("replay_truncated");
            self.record_error =
                Some("Replay event limit reached; incomplete recording discarded".into());
        }
        if let Some(replay) = &mut self.replay
            && replay.events.len() < 1_000_000
        {
            replay.events.push(TimedAction {
                at_us: now,
                action: action.clone(),
            });
        }
        engine.apply(action, now);
        self.update_session(now);
        self.finish()?;
        Ok(())
    }
    fn update_session(&mut self, now: u64) {
        let Some(e) = &self.engine else {
            return;
        };
        let m = e.metrics(now);
        let expected = e.expected().unwrap_or_default();
        let hint = core::keyboard_keys(e.spec().layout)
            .into_iter()
            .find(|k| k.label.to_lowercase() == expected.to_lowercase());
        let size = terminal::size().unwrap_or((120, 40));
        let budget = (size.0 as usize * size.1 as usize)
            .max(256)
            .saturating_mul(3);
        let marks_start = e.cursor().saturating_sub(budget);
        let marks = e
            .display_marks_range(marks_start, budget.saturating_mul(2))
            .into_iter()
            .map(|m| match m {
                core::CoreMark::Pending => Mark::Pending,
                core::CoreMark::Correct => Mark::Correct,
                core::CoreMark::Error => Mark::Wrong,
                core::CoreMark::Omitted => Mark::Skipped,
            })
            .collect();
        let view = self.model.session.get_or_insert_with(|| SessionView {
            target: e.target().into(),
            target_id: e.spec().seed,
            ..Default::default()
        });
        view.current_index = e.cursor();
        view.marks = marks;
        view.marks_start = marks_start;
        view.elapsed_secs = m.elapsed_us as f64 / 1e6;
        view.wall_elapsed_secs = m.wall_elapsed_us as f64 / 1e6;
        view.remaining_secs = match e.spec().mode {
            TestMode::Time { seconds } => {
                Some((seconds as f64 - m.elapsed_us as f64 / 1e6).max(0.0))
            }
            _ => None,
        };
        view.correct_wpm = m.wpm;
        view.raw_wpm = m.raw_wpm;
        view.accuracy = m.accuracy;
        view.errors = (m.substitutions + m.extras + m.omissions) as usize;
        view.key_hint = expected;
        view.finger_hint = hint
            .map(|h| match h.modifier {
                Some(modifier) => format!("{} + {}", h.finger, modifier),
                None => h.finger,
            })
            .unwrap_or_default();
        view.paused = e.phase() == Phase::Paused;
        view.current_word = e.current_word();
        view.typed = view.current_word.clone();
        view.extras = e.current_extras();
    }
    fn finish(&mut self) -> AppResult<()> {
        let Some(result) = self.engine.as_ref().and_then(|e| e.result()).cloned() else {
            return Ok(());
        };
        let id = uuid::Uuid::new_v4().to_string();
        let cat = category(&result);
        let date = unix_seconds();
        self.model.result = Some(view_result(&result, &id, &cat, date));
        self.learning.skills.observe(&result);
        match &self.practice {
            Practice::Lesson { lesson, exercise } => {
                if let Some(l) = core::courses(result.spec.language, result.spec.layout)
                    .into_iter()
                    .find(|l| &l.id == lesson)
                    && let Some(e) = l.exercises.get(*exercise)
                {
                    self.learning.lessons.complete(&l, e, &result);
                }
            }
            Practice::Adaptive { target } => {
                if result.completed && result.integrity_flags.is_empty() {
                    let credited = core::graphemes(&result.target)
                        .into_iter()
                        .zip(self.engine.as_ref().unwrap().display_marks())
                        .filter(|(g, m)| g == target && *m == core::CoreMark::Correct)
                        .count();
                    let key = format!(
                        "{}:{}:{}",
                        result.spec.language.code(),
                        result.spec.layout.code(),
                        target
                    );
                    let count = self.learning.adaptive_progress.entry(key).or_default();
                    *count = (*count + credited).min(25);
                    self.learning.adaptive_completed = *count;
                }
            }
            Practice::Test => {}
        }
        let learning = serde_json::to_value(&self.learning)?;
        self.profiles[self.profile].learning = learning.clone();
        let record = SessionRecord {
            id,
            profile_id: self.profiles[self.profile].id.clone(),
            created_at: date,
            category: cat,
            result: serde_json::to_value(result)?,
        };
        let record_id = record.id.clone();
        self.unsaved.insert(record_id.clone(), (record, learning));
        self.queue_save(&record_id);
        if let (Some(path), Some(replay)) = (&self.record, self.replay.take()) {
            let recorded = RecordedReplay {
                format_version: 1,
                app_version: env!("CARGO_PKG_VERSION").into(),
                platform: std::env::consts::OS.into(),
                terminal: std::env::var("TERM").unwrap_or_default(),
                viewport: terminal::size().unwrap_or((80, 24)),
                replay,
            };
            self.queue(
                Job::WriteJson(path.clone(), serde_json::to_value(recorded)?),
                "replay",
            );
        }
        self.engine = None;
        self.model.session = None;
        self.refresh_learning();
        self.ui.show_results();
        self.load_history(0, "all");
        Ok(())
    }
    fn tick(&mut self, now: u64) -> AppResult<bool> {
        let active = self.engine.is_some();
        if let Some(e) = &mut self.engine {
            let u = e.tick(now);
            if u.finished
                && let Some(r) = &mut self.replay
            {
                r.events.push(TimedAction {
                    at_us: now,
                    action: InputAction::Tick,
                });
            }
        }
        self.update_session(now);
        self.finish()?;
        Ok(active)
    }
}

pub struct TerminalGuard {
    active: bool,
}
impl TerminalGuard {
    pub fn enter() -> AppResult<Self> {
        if terminal_disconnected() || !io::stdout().is_terminal() {
            return Err(
                "interactive mode requires a terminal; use scenario/replay for headless work"
                    .into(),
            );
        }
        let mut guard = Self { active: true };
        terminal::enable_raw_mode()?;
        if let Err(e) = execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            crossterm::cursor::Hide,
            crossterm::cursor::SetCursorStyle::SteadyBar,
            event::EnableBracketedPaste,
            event::EnableFocusChange
        ) {
            guard.restore();
            return Err(e.into());
        }
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            old(info);
        }));
        Ok(guard)
    }
    #[cfg(unix)]
    fn resume(&mut self) -> AppResult<()> {
        self.active = true;
        terminal::enable_raw_mode()?;
        execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            crossterm::cursor::Hide,
            crossterm::cursor::SetCursorStyle::SteadyBar,
            event::EnableBracketedPaste,
            event::EnableFocusChange
        )?;
        self.active = true;
        Ok(())
    }
    pub fn restore(&mut self) {
        if self.active {
            restore_terminal();
            self.active = false;
        }
    }
}
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}
fn restore_terminal() {
    let _ = execute!(
        io::stdout(),
        event::DisableBracketedPaste,
        event::DisableFocusChange,
        crossterm::cursor::Show,
        crossterm::cursor::SetCursorStyle::DefaultUserShape,
        terminal::LeaveAlternateScreen
    );
    let _ = terminal::disable_raw_mode();
}

fn terminal_disconnected() -> bool {
    #[cfg(unix)]
    {
        use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
        use std::os::fd::AsFd;
        let stdin = io::stdin();
        if !stdin.is_terminal() {
            return true;
        }
        let mut fds = [PollFd::new(stdin.as_fd(), PollFlags::empty())];
        if poll(&mut fds, PollTimeout::ZERO).is_ok() {
            return fds[0].revents().is_some_and(|flags| {
                flags.intersects(PollFlags::POLLHUP | PollFlags::POLLERR | PollFlags::POLLNVAL)
            });
        }
        false
    }
    #[cfg(not(unix))]
    {
        !io::stdin().is_terminal()
    }
}

struct InputPump {
    events: std::sync::mpsc::Receiver<(u64, io::Result<Event>)>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl InputPump {
    fn start(epoch: Instant) -> Self {
        let (tx, events) = std::sync::mpsc::sync_channel(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let handle = std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match event::poll(Duration::from_millis(100)) {
                    Ok(false) => {}
                    Ok(true) => {
                        let event = event::read();
                        if event
                            .as_ref()
                            .is_err_and(|e| e.kind() == io::ErrorKind::Interrupted)
                        {
                            continue;
                        }
                        let at = epoch.elapsed().as_micros() as u64;
                        let failed = event.is_err();
                        if tx.send((at, event)).is_err() || failed {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = tx.send((epoch.elapsed().as_micros() as u64, Err(e)));
                        break;
                    }
                }
            }
        });
        Self {
            events,
            stop,
            handle: Some(handle),
        }
    }
}
impl Drop for InputPump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.handle.as_ref().is_some_and(|h| h.is_finished())
            && let Some(h) = self.handle.take()
        {
            let _ = h.join();
        }
    }
}
fn apply_terminal_event(app: &mut App, ev: Event, at: u64) -> AppResult<()> {
    #[cfg(unix)]
    if matches!(&ev,Event::Key(k)if k.modifiers.contains(KeyModifiers::CONTROL)&&k.code==KeyCode::Char('z'))
    {
        app.suspend_requested = true;
        return Ok(());
    }
    let actions = match ev {
        Event::Key(k) if k.kind != KeyEventKind::Release => app.ui.handle(k, &app.model),
        Event::Paste(text) => app.ui.paste(&text),
        Event::Resize(_, _) => {
            app.update_session(at);
            Vec::new()
        }
        Event::FocusLost => {
            tracing::debug!("terminal focus lost");
            Vec::new()
        }
        _ => Vec::new(),
    };
    for action in actions {
        if let Err(e) = app.action(action, at) {
            app.model.save_status = format!("Error: {e}");
            tracing::warn!(error=%e,"action rejected");
        }
    }
    Ok(())
}
fn termination_flag() -> AppResult<Arc<AtomicBool>> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let signal = shutdown.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))?;
    Ok(shutdown)
}
pub fn run(cli: &Cli, dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    let log_dir = dir.join("logs");
    std::fs::create_dir_all(&log_dir)?;
    let mut entries: Vec<_> = std::fs::read_dir(&log_dir)?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("typing.json"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    let mut total: u64 = entries
        .iter()
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    let excess = entries.len().saturating_sub(7);
    for (i, e) in entries.into_iter().enumerate() {
        if i < excess || total > 32 * 1024 * 1024 {
            let n = e.metadata().map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(e.path()).is_ok() {
                total = total.saturating_sub(n);
            }
        }
    }
    let writer = tracing_appender::rolling::daily(log_dir, "typing.json");
    let (writer, _logging_guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(1024)
        .lossy(true)
        .finish(writer);
    let dropped = writer.error_counter();
    let filter = tracing_subscriber::EnvFilter::try_new(&cli.log_filter)?;
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_env_filter(filter)
        .with_writer(writer)
        .try_init()
        .map_err(|e| e.to_string())?;
    let shutdown = termination_flag()?;
    #[cfg(unix)]
    let suspend = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let suspend_handler =
        signal_hook::flag::register(signal_hook::consts::SIGTSTP, suspend.clone())?;
    let mut app = App::new(cli, dir)?;
    let mut guard = TerminalGuard::enter()?;
    let backend = ratatui::backend::CrosstermBackend::new(io::stdout());
    let mut term = ratatui::Terminal::new(backend)?;
    let epoch = Instant::now();
    let pump = InputPump::start(epoch);
    let mut dirty = true;
    let mut frames = 0;
    let mut last_second = 0;
    let mut last_animation = 0;
    let outcome = (|| -> AppResult<()> {
        while !app.quit && !shutdown.load(Ordering::Relaxed) {
            if terminal_disconnected() {
                return Err("terminal disconnected".into());
            }
            for _ in 0..256 {
                match pump.events.try_recv() {
                    Ok((at, ev)) => {
                        apply_terminal_event(&mut app, ev?, at)?;
                        dirty = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        return Err("terminal input stopped".into());
                    }
                }
            }
            #[cfg(unix)]
            if suspend.swap(false, Ordering::Relaxed) | std::mem::take(&mut app.suspend_requested) {
                let at = epoch.elapsed().as_micros() as u64;
                if app
                    .engine
                    .as_ref()
                    .is_some_and(|e| !matches!(e.spec().mode, TestMode::Time { .. }))
                {
                    app.input(InputAction::Pause, at)?;
                }
                guard.restore();
                signal_hook::low_level::raise(signal_hook::consts::SIGSTOP)?;
                guard.resume()?;
                let mut discarded = false;
                while pump.events.try_recv().is_ok() {
                    discarded = true;
                }
                if discarded {
                    app.input(
                        InputAction::Flag("suspend_input_discarded".into()),
                        epoch.elapsed().as_micros() as u64,
                    )?;
                    tracing::warn!("input received during suspend was discarded");
                }
                // Fullscreen resize clears the viewport without a cursor-position query.
                // The input pump is the sole terminal reader.
                let area = term.size()?;
                term.resize(area.into())?;
                if app
                    .engine
                    .as_ref()
                    .is_some_and(|e| e.phase() == Phase::Paused)
                {
                    app.input(InputAction::Resume, epoch.elapsed().as_micros() as u64)?;
                }
                dirty = true;
            }
            let now = epoch.elapsed().as_micros() as u64;
            dirty |= app.replies();
            if app.engine.is_some() {
                let second = now / 1_000_000;
                let finishing = app
                    .engine
                    .as_ref()
                    .is_some_and(|e| e.next_deadline_us().is_some_and(|deadline| deadline <= now));
                if second != last_second || finishing {
                    if finishing {
                        dirty |= app.tick(now)?;
                    } else {
                        app.update_session(now);
                        dirty = true;
                    }
                    last_second = second;
                }
            }
            let animation_interval = match app.model.settings.animation.as_str() {
                "slow" => 1_200_000,
                "medium" => 700_000,
                "fast" => 350_000,
                _ => u64::MAX,
            };
            if app.engine.is_some() && now.saturating_sub(last_animation) >= animation_interval {
                app.model.animation_tick = now / 1000;
                last_animation = now;
                dirty = true;
            }
            if dirty {
                term.draw(|f| app.ui.render(f, &app.model))?;
                dirty = false;
                frames += 1;
                if cli.panic_after_frames.is_some_and(|n| frames >= n) {
                    panic!("requested terminal cleanup smoke panic");
                }
            }
            let now = epoch.elapsed().as_micros() as u64;
            let mut wait = Duration::from_millis(250);
            if let Some(deadline) = app.engine.as_ref().and_then(Engine::next_deadline_us) {
                wait = wait.min(Duration::from_micros(deadline.saturating_sub(now)));
            }
            if animation_interval != u64::MAX && app.engine.is_some() {
                wait = wait.min(Duration::from_micros(
                    animation_interval.saturating_sub(now.saturating_sub(last_animation)),
                ));
            }
            match pump.events.recv_timeout(wait) {
                Ok((at, ev)) => {
                    let ev = ev?;
                    if epoch.elapsed().as_micros().saturating_sub(at as u128) > 100_000 {
                        app.input(InputAction::Flag("input_backlog".into()), at)?;
                    }
                    apply_terminal_event(&mut app, ev, at)?;
                    dirty = true;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("terminal input stopped".into());
                }
            }
        }
        Ok(())
    })();
    guard.restore();
    // Ratatui's Drop prints an infallible stderr message when cursor restoration
    // fails. A closed PTY makes that print panic; our guard already restored.
    // On that terminal failure only, retain its small buffers until process exit.
    if term.show_cursor().is_err() {
        std::mem::forget(term);
    } else {
        drop(term);
    }
    drop(pump);
    #[cfg(unix)]
    signal_hook::low_level::unregister(suspend_handler);
    let deadline = Instant::now() + Duration::from_secs(5);
    while (!app.queued.is_empty() || !app.pending.is_empty()) && Instant::now() < deadline {
        app.replies();
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(path) = app.spool_unsaved()? {
        let _ = writeln!(
            io::stderr(),
            "typing: unconfirmed results exported to {}; import this file to recover them",
            path.display()
        );
    }
    if !app.pending.is_empty() {
        let _ = writeln!(
            io::stderr(),
            "typing: {} storage operations remain unconfirmed",
            app.pending.len()
        );
    }
    if let Some(error) = &app.record_error {
        let _ = writeln!(io::stderr(), "typing: {error}");
    }
    let stopped = app.worker.shutdown();
    if !stopped {
        let _ = writeln!(io::stderr(), "typing: storage shutdown timed out");
    }
    tracing::info!(
        frames,
        dropped_logs = dropped.dropped_lines(),
        "terminal session ended"
    );
    outcome
}
pub fn input_diagnostic() -> AppResult<()> {
    let shutdown = termination_flag()?;
    #[cfg(unix)]
    let suspend = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let suspend_handler =
        signal_hook::flag::register(signal_hook::consts::SIGTSTP, suspend.clone())?;
    let mut guard = TerminalGuard::enter()?;
    let pump = InputPump::start(Instant::now());
    let mut events = Vec::new();
    execute!(
        io::stdout(),
        crossterm::cursor::MoveTo(0, 0),
        crossterm::style::Print(
            "Input diagnostic: press keys; Escape exits. Captured events contain your input."
        )
    )?;
    while !shutdown.load(Ordering::Relaxed) && events.len() < 1000 {
        if terminal_disconnected() {
            break;
        }
        #[cfg(unix)]
        if suspend.swap(false, Ordering::Relaxed) {
            guard.restore();
            signal_hook::low_level::raise(signal_hook::consts::SIGSTOP)?;
            guard.resume()?;
            while pump.events.try_recv().is_ok() {}
            execute!(
                io::stdout(),
                crossterm::cursor::MoveTo(0, 0),
                crossterm::style::Print("Input diagnostic resumed: Escape exits.")
            )?;
        }
        match pump.events.recv_timeout(Duration::from_millis(250)) {
            Ok((at, event)) => {
                let e = event?;
                #[cfg(unix)]
                if matches!(&e, Event::Key(k) if k.code == KeyCode::Char('z') && k.modifiers.contains(KeyModifiers::CONTROL))
                {
                    suspend.store(true, Ordering::Relaxed);
                    continue;
                }
                let done = matches!(e,Event::Key(k)if k.code==KeyCode::Esc||(k.code==KeyCode::Char('c')&&k.modifiers.contains(KeyModifiers::CONTROL)));
                events.push(format!("{at}us {e:?}"));
                if done {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    guard.restore();
    #[cfg(unix)]
    signal_hook::low_level::unregister(suspend_handler);
    drop(pump);
    for e in events {
        writeln!(io::stdout(), "{e}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    fn cli() -> Cli {
        Cli::parse_from(["typing"])
    }
    fn start_text(app: &mut App, text: &str) {
        let until = Instant::now() + Duration::from_secs(2);
        while !app.unsaved.is_empty() && Instant::now() < until {
            app.replies();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.unsaved.is_empty());
        app.start(typing_ui::TestRequest {
            mode: typing_ui::TestMode::Text,
            text: Some(text.into()),
            ..Default::default()
        })
        .unwrap();
    }
    fn type_text(app: &mut App, text: &str, start: u64) {
        for (i, g) in core::graphemes(text).into_iter().enumerate() {
            app.input(InputAction::Text(g), start + i as u64 * 100_000)
                .unwrap();
        }
    }
    #[test]
    fn saved_config_not_replaced_by_cli_defaults() {
        let s = Settings {
            content_language: "ru".into(),
            tape_offset: 37.5,
            final_space: false,
            ..Default::default()
        };
        let actual = settings_with_cli(s.clone(), &cli());
        assert_eq!(actual, s);
        let override_cli = Cli::parse_from(["typing", "--language", "fr", "--no-backtracking"]);
        let actual = settings_with_cli(s, &override_cli);
        assert_eq!(actual.content_language, "fr");
        assert!(actual.no_backtracking);
        assert!(!actual.final_space);
    }
    #[test]
    fn omitted_and_extra_words_are_mapped_from_core() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(&cli(), d.path()).unwrap();
        start_text(&mut a, "cat dog");
        type_text(&mut a, "c ", 0);
        let v = a.model.session.as_ref().unwrap();
        assert_eq!(v.current_index, 4);
        assert_eq!(
            &v.marks[..4],
            &[Mark::Correct, Mark::Skipped, Mark::Skipped, Mark::Correct]
        );
        type_text(&mut a, "dogx", 300000);
        assert_eq!(a.model.session.as_ref().unwrap().extras, "x");
        a.input(InputAction::Text(" ".into()), 900000).unwrap();
        let r = a.model.result.as_ref().unwrap();
        assert_eq!(r.omissions, 2);
        assert_eq!(r.extras, 1);
        a.worker.shutdown();
    }
    #[test]
    fn adaptive_credits_unique_final_positions_and_rejects_paste() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(&cli(), d.path()).unwrap();
        start_text(&mut a, "aaa");
        a.practice = Practice::Adaptive { target: "a".into() };
        a.input(InputAction::Text("a".into()), 0).unwrap();
        a.input(InputAction::Backspace, 100000).unwrap();
        type_text(&mut a, "aaa ", 200000);
        assert_eq!(a.learning.adaptive_progress["en:qwerty:a"], 3);
        start_text(&mut a, "aaa");
        a.practice = Practice::Adaptive { target: "a".into() };
        a.input(InputAction::PasteRejected, 1000000).unwrap();
        type_text(&mut a, "aaa ", 1100000);
        assert_eq!(a.learning.adaptive_progress["en:qwerty:a"], 3);
        assert!(!a.model.result.as_ref().unwrap().valid);
        a.worker.shutdown();
    }
    #[test]
    fn pause_and_short_results_are_not_records() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(&cli(), d.path()).unwrap();
        start_text(&mut a, "a");
        type_text(&mut a, "a ", 0);
        assert!(!a.model.result.as_ref().unwrap().valid);
        start_text(&mut a, "ab");
        a.input(InputAction::Text("a".into()), 1000000).unwrap();
        a.input(InputAction::Pause, 1500000).unwrap();
        a.input(InputAction::Resume, 2500000).unwrap();
        type_text(&mut a, "b ", 3000000);
        assert!(!a.model.result.as_ref().unwrap().valid);
        a.worker.shutdown();
    }
    #[test]
    fn stale_history_does_not_cross_profiles() {
        let d = tempfile::tempdir().unwrap();
        let mut store = Store::open(d.path().join("typing.db")).unwrap();
        let p = store
            .create_profile("a", serde_json::to_value(Settings::default()).unwrap())
            .unwrap();
        store
            .create_profile("b", serde_json::to_value(Settings::default()).unwrap())
            .unwrap();
        let spec = SessionSpec {
            mode: TestMode::Text,
            ..Default::default()
        };
        let mut e = Engine::new(spec, "a".into()).unwrap();
        e.apply(InputAction::Text("a ".into()), 0);
        let r = SessionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            profile_id: p.id.clone(),
            created_at: 1,
            category: "en/qwerty/test".into(),
            result: serde_json::to_value(e.result().unwrap()).unwrap(),
        };
        store
            .save_session(&r, &serde_json::to_value(Learning::default()).unwrap())
            .unwrap();
        drop(store);
        let mut a = App::new(&cli(), d.path()).unwrap();
        a.load_history(0, "all");
        a.action(UiAction::SelectProfile("b".into()), 0).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while !a.pending.is_empty() && Instant::now() < until {
            a.replies();
            assert!(a.model.history.iter().all(|v| v.id != r.id));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(a.pending.is_empty());
        assert_eq!(a.model.save_status, "Saved");
        a.worker.shutdown();
    }
    #[test]
    fn graph_preserves_empty_seconds() {
        let spec = SessionSpec {
            mode: TestMode::Time { seconds: 5 },
            ..Default::default()
        };
        let mut e = Engine::new(spec, "a b c d".into()).unwrap();
        e.apply(InputAction::Text("a".into()), 0);
        e.apply(InputAction::Text(" ".into()), 4000000);
        e.tick(5000000);
        let samples = graph_samples(e.result().unwrap());
        assert_eq!(samples.len(), 5);
        assert_eq!(samples[1..4], [0.0, 0.0, 0.0]);
        assert!(samples[0] > 0.0);
    }
    #[test]
    fn date_format_is_utc() {
        assert_eq!(utc_date(0), "1970-01-01 00:00Z");
        assert_eq!(utc_date(86400), "1970-01-02 00:00Z");
    }
    #[test]
    fn completed_result_survives_full_local_queue() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(&cli(), d.path()).unwrap();
        start_text(&mut a, "a");
        for n in 0..64 {
            a.queued.push_back(Request {
                id: 1000 + n,
                job: Job::History {
                    profile: a.profiles[0].id.clone(),
                    category: None,
                    offset: n as usize,
                },
            });
        }
        type_text(&mut a, "a ", 0);
        assert_eq!(a.unsaved.len(), 1);
        assert!(a.save_ops.len() == 1 || a.queued.iter().any(|r| matches!(r.job, Job::Save(..))));
        let until = Instant::now() + Duration::from_secs(3);
        while !a.unsaved.is_empty() && Instant::now() < until {
            a.replies();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(a.unsaved.is_empty());
        a.worker.shutdown();
    }
    #[test]
    fn opt_in_replay_and_spool_retention() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(&cli(), d.path()).unwrap();
        start_text(&mut a, "a");
        assert!(a.replay.is_none());
        type_text(&mut a, "a ", 0);
        assert_eq!(a.unsaved.len(), 1);
        let p = a.spool_unsaved().unwrap().unwrap();
        let second = a.spool_unsaved().unwrap().unwrap();
        assert_ne!(p, second);
        assert!(p.exists() && second.exists());
        let archive: typing_store::Export =
            serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
        assert_eq!(archive.sessions.len(), 1);
        a.worker.shutdown();
    }
}
