use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub ui_language: String,
    pub content_language: String,
    pub layout: String,
    pub duration_secs: u64,
    pub word_count: usize,
    pub no_backtracking: bool,
    pub final_space: bool,
    pub tape: bool,
    pub tape_offset: f64,
    pub cursor: String,
    pub animation: String,
    pub theme: String,
    pub invert: bool,
    pub monochrome: bool,
    pub focus: bool,
    pub separate_input: bool,
    pub hide_extras: bool,
    pub high_contrast: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_language: "en".into(),
            content_language: "en".into(),
            layout: "qwerty".into(),
            duration_secs: 60,
            word_count: 25,
            no_backtracking: false,
            final_space: true,
            tape: false,
            tape_offset: 50.0,
            cursor: "bar".into(),
            animation: "off".into(),
            theme: "dark".into(),
            invert: false,
            monochrome: false,
            focus: false,
            separate_input: false,
            hide_extras: false,
            high_contrast: false,
        }
    }
}
impl Settings {
    pub fn validate(&mut self) {
        if !["en", "ru", "fr", "de", "es"].contains(&self.ui_language.as_str()) {
            self.ui_language = "en".into();
        }
        if !["en", "ru", "fr", "de", "es"].contains(&self.content_language.as_str()) {
            self.content_language = "en".into();
        }
        if !["qwerty", "jcuken", "azerty", "qwertz"].contains(&self.layout.as_str()) {
            self.layout = "qwerty".into();
        }
        self.duration_secs = self.duration_secs.clamp(1, 3600);
        self.word_count = self.word_count.clamp(1, 10000);
        self.tape_offset = if self.tape_offset.is_finite() {
            self.tape_offset.clamp(0.0, 100.0)
        } else {
            50.0
        };
        if !["bar", "underline", "block"].contains(&self.cursor.as_str()) {
            self.cursor = "bar".into();
        }
        if !["off", "slow", "medium", "fast"].contains(&self.animation.as_str()) {
            self.animation = "off".into();
        }
        if !["dark", "light", "ocean"].contains(&self.theme.as_str()) {
            self.theme = "dark".into();
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct AppModel {
    pub profile: String,
    pub profiles: Vec<String>,
    pub settings: Settings,
    pub session: Option<SessionView>,
    pub result: Option<ResultView>,
    pub history: Vec<ResultView>,
    pub records: Vec<ResultView>,
    pub lessons: Vec<LessonView>,
    pub adaptive: AdaptiveView,
    pub save_status: String,
    pub animation_tick: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    Pending,
    Correct,
    Wrong,
    Skipped,
}
#[derive(Clone, Debug, Default)]
pub struct SessionView {
    pub target: String,
    pub typed: String,
    pub current_index: usize,
    pub marks: Vec<Mark>,
    pub marks_start: usize,
    pub elapsed_secs: f64,
    pub wall_elapsed_secs: f64,
    pub remaining_secs: Option<f64>,
    pub correct_wpm: f64,
    pub raw_wpm: f64,
    pub accuracy: f64,
    pub errors: usize,
    pub key_hint: String,
    pub finger_hint: String,
    pub paused: bool,
    pub current_word: String,
    pub extras: String,
    pub target_id: u64,
}
#[derive(Clone, Debug, Default)]
pub struct ResultView {
    pub id: String,
    pub category: String,
    pub language: String,
    pub layout: String,
    pub timestamp: String,
    pub correct_wpm: f64,
    pub raw_wpm: f64,
    pub cpm: f64,
    pub accuracy: f64,
    pub substitutions: usize,
    pub extras: usize,
    pub omissions: usize,
    pub duration_secs: f64,
    pub wall_duration_secs: f64,
    pub samples: Vec<f64>,
    pub valid: bool,
}
#[derive(Clone, Debug, Default)]
pub struct LessonView {
    pub id: String,
    pub title: String,
    pub keys: String,
    pub completed: usize,
    pub total: usize,
    pub unlocked: bool,
    pub exercises: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub struct AdaptiveView {
    pub target: String,
    pub explanation: String,
    pub completed: usize,
    pub total: usize,
    pub mastered: String,
    pub available: String,
    pub locked: String,
    pub confidence: f64,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TestMode {
    #[default]
    Time,
    Words,
    Text,
    Numbers,
    Punctuation,
    Mixed,
    Lesson,
    Adaptive,
}
#[derive(Clone, Debug, Default)]
pub struct TestRequest {
    pub mode: TestMode,
    pub duration_secs: u64,
    pub word_count: usize,
    pub text: Option<String>,
    pub lesson_id: Option<String>,
    pub exercise: usize,
}
#[derive(Clone, Debug)]
pub enum UiAction {
    Start(TestRequest),
    Text(String),
    Backspace,
    DeleteWord,
    Pause,
    Resume,
    Abort,
    RejectedPaste,
    SettingsChanged(Settings),
    SelectProfile(String),
    CreateProfile(String),
    DeleteProfile(String),
    LoadHistory { offset: usize, filter: String },
    Export,
    Import(String),
    Quit,
}
