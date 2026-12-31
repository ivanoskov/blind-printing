use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    English,
    Russian,
    French,
    German,
    Spanish,
}
impl Language {
    pub const ALL: [Self; 5] = [
        Self::English,
        Self::Russian,
        Self::French,
        Self::German,
        Self::Spanish,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
            Self::French => "fr",
            Self::German => "de",
            Self::Spanish => "es",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
            Self::French => "Français",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum KeyboardLayout {
    #[default]
    Qwerty,
    Jcuken,
    Azerty,
    Qwertz,
}
impl KeyboardLayout {
    pub const ALL: [Self; 4] = [Self::Qwerty, Self::Jcuken, Self::Azerty, Self::Qwertz];
    pub fn code(self) -> &'static str {
        match self {
            Self::Qwerty => "qwerty",
            Self::Jcuken => "jcuken",
            Self::Azerty => "azerty",
            Self::Qwertz => "qwertz",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Qwerty => "QWERTY",
            Self::Jcuken => "ЙЦУКЕН",
            Self::Azerty => "AZERTY",
            Self::Qwertz => "QWERTZ",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Preset {
    #[default]
    Words,
    Numbers,
    Punctuation,
    Mixed,
}
impl Preset {
    pub const ALL: [Self; 4] = [Self::Words, Self::Numbers, Self::Punctuation, Self::Mixed];
    pub fn name(self) -> &'static str {
        match self {
            Self::Words => "Words",
            Self::Numbers => "Numbers",
            Self::Punctuation => "Punctuation",
            Self::Mixed => "Mixed",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestMode {
    Time { seconds: u32 },
    Words { count: u32 },
    Text,
}
impl Default for TestMode {
    fn default() -> Self {
        Self::Time { seconds: 30 }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRules {
    pub allow_corrections: bool,
    pub require_final_space: bool,
    pub strict: bool,
}
impl Default for SessionRules {
    fn default() -> Self {
        Self {
            allow_corrections: true,
            require_final_space: true,
            strict: false,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SessionSpec {
    pub mode: TestMode,
    pub language: Language,
    pub layout: KeyboardLayout,
    pub preset: Preset,
    pub rules: SessionRules,
    pub seed: u64,
    pub lesson: Option<String>,
}
impl SessionSpec {
    pub fn validate(&self) -> Result<(), CoreError> {
        match self.mode {
            TestMode::Time { seconds } if !(1..=3600).contains(&seconds) => {
                Err(CoreError::Invalid("time must be 1..3600 seconds".into()))
            }
            TestMode::Words { count } if !(1..=10000).contains(&count) => {
                Err(CoreError::Invalid("word count must be 1..10000".into()))
            }
            _ => Ok(()),
        }
    }
}
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{0}")]
    Invalid(String),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Ready,
    Running,
    Paused,
    Finished,
    Aborted,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputAction {
    Text(String),
    Backspace,
    DeleteWord,
    PasteRejected,
    Flag(String),
    Pause,
    Resume,
    Tick,
    Abort,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Update {
    pub changed: bool,
    pub finished: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    pub elapsed_us: u64,
    pub wall_elapsed_us: u64,
    pub attempts: u64,
    pub correct_attempts: u64,
    pub correct: u64,
    pub substitutions: u64,
    pub extras: u64,
    pub omissions: u64,
    pub raw_wpm: f64,
    pub wpm: f64,
    pub cpm: f64,
    pub accuracy: f64,
    pub completion: f64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondBucket {
    pub second: u32,
    pub attempts: u64,
    pub correct: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyObservation {
    pub position: usize,
    pub expected: String,
    pub actual: Option<String>,
    pub correct: bool,
    pub interval_us: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionResult {
    pub spec: SessionSpec,
    pub target: String,
    pub metrics: Metrics,
    pub buckets: Vec<SecondBucket>,
    pub observations: Vec<KeyObservation>,
    pub integrity_flags: Vec<String>,
    pub completed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimedAction {
    pub at_us: u64,
    pub action: InputAction,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Replay {
    pub version: u32,
    pub spec: SessionSpec,
    pub target: String,
    pub events: Vec<TimedAction>,
}
impl Replay {
    pub fn run(&self) -> Result<SessionResult, CoreError> {
        if self.version != 1 {
            return Err(CoreError::Invalid("unsupported replay version".into()));
        }
        let mut engine = crate::Engine::new(self.spec.clone(), self.target.clone())?;
        let mut prev = 0;
        for event in &self.events {
            if event.at_us < prev {
                return Err(CoreError::Invalid("non-monotonic replay".into()));
            }
            prev = event.at_us;
            engine.apply(event.action.clone(), event.at_us);
        }
        engine.tick(prev);
        engine
            .result()
            .cloned()
            .ok_or_else(|| CoreError::Invalid("replay is not complete; record a final Tick".into()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreMark {
    Pending,
    Correct,
    Error,
    Omitted,
}
