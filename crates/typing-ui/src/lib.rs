#![forbid(unsafe_code)]
mod i18n;
mod model;
pub mod toolkit;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use i18n::tr;
pub use model::*;
use ratatui::{Frame, buffer::Buffer, layout::Rect};
use std::cell::{Cell, RefCell};
use toolkit::{Alignment, Kind, Length, Node, Palette, Role};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Home,
    Tests,
    Training,
    Results,
    Settings,
    Profiles,
    History,
    Records,
    Lessons,
    Exercises,
    Adaptive,
    Custom,
    Help,
}
#[derive(Clone, Debug)]
enum EditPurpose {
    Profile,
    Import,
    Number(usize),
}
#[derive(Clone, Debug)]
enum Modal {
    Edit {
        purpose: EditPurpose,
        text: String,
        error: String,
    },
    Delete(String),
    Message {
        title: String,
        text: String,
    },
    Detail(ResultView),
}
#[derive(Default)]
pub struct Ui {
    screen: Screen,
    selected: usize,
    scroll: u16,
    modal: Option<Modal>,
    modal_scroll: u16,
    page_step: Cell<u16>,
    custom: String,
    history_offset: usize,
    history_filter: String,
    lesson_id: Option<String>,
    last_request: Option<TestRequest>,
    previous_screen: Screen,
    adaptive_seen: bool,
    viewport_cache: RefCell<toolkit::ViewportCache>,
    focus: toolkit::FocusRing,
}
impl Ui {
    pub fn set_prepared_text(&mut self, text: &str) {
        if let Some(request) = &mut self.last_request
            && request.mode == TestMode::Text
        {
            request.text = Some(text.into());
        }
    }
    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn start_failed(&mut self) {
        self.navigate(self.previous_screen);
    }
    pub fn show_training(&mut self) {
        self.navigate(Screen::Training);
    }
    pub fn show_results(&mut self) {
        self.navigate(Screen::Results);
    }
    pub fn show_home(&mut self) {
        self.navigate(Screen::Home);
    }
    pub fn set_screen(&mut self, screen: Screen) {
        self.navigate(screen);
    }
    fn navigate(&mut self, screen: Screen) {
        self.screen = screen;
        self.selected = 0;
        self.scroll = 0;
        self.modal = None;
        self.modal_scroll = 0;
    }
    pub fn paste(&mut self, text: &str) -> Vec<UiAction> {
        if self.screen == Screen::Training {
            return vec![UiAction::RejectedPaste];
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .take(1_048_576)
            .collect();
        if let Some(Modal::Edit { text: input, .. }) = &mut self.modal {
            if input.len() + text.len() <= 4096 {
                input.push_str(&text.replace(['\n', '\t'], " "));
            }
        } else if self.screen == Screen::Custom && self.custom.len() + text.len() <= 5 * 1024 * 1024
        {
            self.custom.push_str(&text);
        }
        Vec::new()
    }
    pub fn handle(&mut self, key: KeyEvent, model: &AppModel) -> Vec<UiAction> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return vec![UiAction::Quit];
        }
        if self.modal.is_some() {
            return self.handle_modal(key, model);
        }
        if self.screen == Screen::Training {
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                return match key.code {
                    KeyCode::Char('p') => {
                        vec![if model.session.as_ref().is_some_and(|s| s.paused) {
                            UiAction::Resume
                        } else {
                            UiAction::Pause
                        }]
                    }
                    KeyCode::Char('w') => vec![UiAction::DeleteWord],
                    KeyCode::Char('h') => vec![UiAction::Backspace],
                    _ => Vec::new(),
                };
            }
            if key.modifiers.contains(KeyModifiers::ALT) {
                return Vec::new();
            }
            return match key.code {
                KeyCode::Esc => {
                    self.navigate(Screen::Home);
                    vec![UiAction::Abort]
                }
                KeyCode::Backspace | KeyCode::Delete => vec![UiAction::Backspace],
                KeyCode::Enter => vec![UiAction::Text("\n".into())],
                KeyCode::Char(c) => vec![UiAction::Text(c.to_string())],
                _ => Vec::new(),
            };
        }
        if self.screen == Screen::Custom {
            return match key.code {
                KeyCode::Esc => {
                    self.navigate(Screen::Home);
                    Vec::new()
                }
                KeyCode::F(2) => {
                    self.start(TestMode::Text, model, Some(self.custom.clone()), None, 0)
                }
                KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.start(TestMode::Text, model, Some(self.custom.clone()), None, 0)
                }
                KeyCode::Enter if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.start(TestMode::Text, model, Some(self.custom.clone()), None, 0)
                }
                KeyCode::Enter => {
                    self.custom.push('\n');
                    Vec::new()
                }
                KeyCode::Backspace => {
                    pop_grapheme(&mut self.custom);
                    Vec::new()
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    if self.custom.len() < 5 * 1024 * 1024 {
                        self.custom.push(c);
                    }
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        if key.code == KeyCode::Esc {
            self.navigate(if self.screen == Screen::Exercises {
                Screen::Lessons
            } else {
                Screen::Home
            });
            return Vec::new();
        }
        let count = self.selection_count(model);
        self.focus.set_nodes(
            (0..count)
                .map(|i| format!("{:?}-{i}", self.screen))
                .collect(),
        );
        self.focus.set_index(self.selected);
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.focus.advance(key.code == KeyCode::BackTab);
            self.selected = self.focus.index();
            return Vec::new();
        }
        match key.code {
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(self.page_step.get().max(1));
                Vec::new()
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(self.page_step.get().max(1));
                Vec::new()
            }
            KeyCode::Down if self.screen == Screen::Help => {
                self.scroll = self.scroll.saturating_add(1);
                Vec::new()
            }
            KeyCode::Up if self.screen == Screen::Help => {
                self.scroll = self.scroll.saturating_sub(1);
                Vec::new()
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.scroll = self.selected.saturating_sub(2) as u16;
                Vec::new()
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(count.saturating_sub(1));
                self.scroll = self.selected.saturating_sub(2) as u16;
                Vec::new()
            }
            KeyCode::Home => {
                self.selected = 0;
                self.scroll = 0;
                Vec::new()
            }
            KeyCode::End => {
                self.selected = count.saturating_sub(1);
                self.scroll = self.selected.saturating_sub(2) as u16;
                Vec::new()
            }
            KeyCode::Left if self.screen == Screen::Tests => self.change_test_size(model, -1),
            KeyCode::Right if self.screen == Screen::Tests => self.change_test_size(model, 1),
            KeyCode::Char('d') if self.screen == Screen::Tests => {
                self.modal = Some(Modal::Edit {
                    purpose: EditPurpose::Number(3),
                    text: model.settings.duration_secs.to_string(),
                    error: String::new(),
                });
                Vec::new()
            }
            KeyCode::Char('w') if self.screen == Screen::Tests => {
                self.modal = Some(Modal::Edit {
                    purpose: EditPurpose::Number(4),
                    text: model.settings.word_count.to_string(),
                    error: String::new(),
                });
                Vec::new()
            }
            KeyCode::Left if self.screen == Screen::Settings => self.change_setting(model, -1),
            KeyCode::Right if self.screen == Screen::Settings => self.change_setting(model, 1),
            KeyCode::Left if self.screen == Screen::History => {
                self.history_offset = self.history_offset.saturating_sub(8);
                self.selected = 0;
                vec![self.load_history()]
            }
            KeyCode::Right if self.screen == Screen::History => {
                if model.history.len() >= 8 {
                    self.history_offset += 8;
                }
                self.selected = 0;
                vec![self.load_history()]
            }
            KeyCode::Char('f') if self.screen == Screen::History => {
                let langs = ["", "en", "ru", "fr", "de", "es"];
                let i = langs
                    .iter()
                    .position(|x| *x == self.history_filter)
                    .unwrap_or(0);
                self.history_filter = langs[(i + 1) % langs.len()].into();
                self.history_offset = 0;
                vec![self.load_history()]
            }
            KeyCode::Char('e') if matches!(self.screen, Screen::History | Screen::Records) => {
                vec![UiAction::Export]
            }
            KeyCode::Char('i') if matches!(self.screen, Screen::History | Screen::Records) => {
                self.modal = Some(Modal::Edit {
                    purpose: EditPurpose::Import,
                    text: String::new(),
                    error: String::new(),
                });
                Vec::new()
            }
            KeyCode::Char('n') if self.screen == Screen::Profiles => {
                self.profile_editor();
                Vec::new()
            }
            KeyCode::Char('d') if self.screen == Screen::Profiles => {
                if let Some(name) = model.profiles.get(self.selected) {
                    self.modal = Some(Modal::Delete(name.clone()));
                }
                Vec::new()
            }
            KeyCode::Char('o') if self.screen == Screen::Adaptive => {
                self.onboarding(model);
                Vec::new()
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.activate(model),
            _ => Vec::new(),
        }
    }
    fn load_history(&self) -> UiAction {
        UiAction::LoadHistory {
            offset: self.history_offset,
            filter: self.history_filter.clone(),
        }
    }
    fn profile_editor(&mut self) {
        self.modal = Some(Modal::Edit {
            purpose: EditPurpose::Profile,
            text: String::new(),
            error: String::new(),
        });
    }
    fn onboarding(&mut self, model: &AppModel) {
        self.modal=Some(Modal::Message{title:tr(&model.settings.ui_language,"How adaptive practice works").into(),text:tr(&model.settings.ui_language,"Practice targets weak keys and confusion pairs. Each exercise contains at least 25 target opportunities. Confidence grows with observations; mastery thresholds are practical heuristics, not guarantees.").into()});
    }
    fn selection_count(&self, m: &AppModel) -> usize {
        match self.screen {
            Screen::Home => 10,
            Screen::Tests => 6,
            Screen::Settings => 18,
            Screen::Profiles => m.profiles.len() + 1,
            Screen::History => m.history.len(),
            Screen::Records => m.records.len(),
            Screen::Lessons => m.lessons.len(),
            Screen::Exercises => m
                .lessons
                .iter()
                .find(|l| Some(&l.id) == self.lesson_id.as_ref())
                .map_or(0, |l| l.exercises.len()),
            Screen::Results => {
                if self
                    .last_request
                    .as_ref()
                    .is_some_and(|r| r.mode == TestMode::Lesson)
                {
                    3
                } else {
                    2
                }
            }
            _ => 1,
        }
    }
    fn activate(&mut self, m: &AppModel) -> Vec<UiAction> {
        match self.screen {
            Screen::Home => {
                let screen = [
                    Screen::Tests,
                    Screen::Lessons,
                    Screen::Adaptive,
                    Screen::Custom,
                    Screen::History,
                    Screen::Records,
                    Screen::Settings,
                    Screen::Profiles,
                    Screen::Help,
                    Screen::Home,
                ][self.selected.min(9)];
                if self.selected == 9 {
                    return vec![UiAction::Quit];
                }
                self.navigate(screen);
                if screen == Screen::Adaptive && !self.adaptive_seen {
                    self.adaptive_seen = true;
                    self.onboarding(m);
                }
                if screen == Screen::History {
                    vec![self.load_history()]
                } else {
                    Vec::new()
                }
            }
            Screen::Tests => self.start(
                [
                    TestMode::Time,
                    TestMode::Words,
                    TestMode::Text,
                    TestMode::Numbers,
                    TestMode::Punctuation,
                    TestMode::Mixed,
                ][self.selected.min(5)],
                m,
                None,
                None,
                0,
            ),
            Screen::Settings => {
                if [3, 4, 8].contains(&self.selected) {
                    let values = setting_values(&m.settings);
                    self.modal = Some(Modal::Edit {
                        purpose: EditPurpose::Number(self.selected),
                        text: values[self.selected].clone(),
                        error: String::new(),
                    });
                    Vec::new()
                } else {
                    self.change_setting(m, 1)
                }
            }
            Screen::Profiles => {
                if let Some(name) = m.profiles.get(self.selected) {
                    vec![UiAction::SelectProfile(name.clone())]
                } else {
                    self.profile_editor();
                    Vec::new()
                }
            }
            Screen::History | Screen::Records => {
                let results = if self.screen == Screen::History {
                    &m.history
                } else {
                    &m.records
                };
                if let Some(r) = results.get(self.selected) {
                    self.modal = Some(Modal::Detail(r.clone()));
                }
                Vec::new()
            }
            Screen::Lessons => {
                if let Some(l) = m.lessons.get(self.selected) {
                    if l.unlocked {
                        self.lesson_id = Some(l.id.clone());
                        self.navigate(Screen::Exercises);
                    } else {
                        self.modal = Some(Modal::Message {
                            title: tr(&m.settings.ui_language, "Locked").into(),
                            text: l.keys.clone(),
                        });
                    }
                }
                Vec::new()
            }
            Screen::Exercises => self.start(
                TestMode::Lesson,
                m,
                None,
                self.lesson_id.clone(),
                self.selected,
            ),
            Screen::Adaptive => self.start(TestMode::Adaptive, m, None, None, 0),
            Screen::Results => {
                let lesson = self
                    .last_request
                    .as_ref()
                    .is_some_and(|r| r.mode == TestMode::Lesson);
                if self.selected == 0 {
                    if let Some(r) = self.last_request.clone() {
                        self.navigate(Screen::Training);
                        return vec![UiAction::Start(r)];
                    }
                } else if lesson && self.selected == 1 {
                    if let Some(mut r) = self.last_request.clone() {
                        let total = m
                            .lessons
                            .iter()
                            .find(|l| Some(&l.id) == r.lesson_id.as_ref())
                            .map_or(0, |l| l.exercises.len());
                        if r.exercise + 1 < total {
                            r.exercise += 1;
                            self.last_request = Some(r.clone());
                            self.navigate(Screen::Training);
                            return vec![UiAction::Start(r)];
                        }
                        self.navigate(Screen::Lessons);
                    }
                } else {
                    self.navigate(Screen::Home);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
    fn start(
        &mut self,
        mode: TestMode,
        m: &AppModel,
        text: Option<String>,
        lesson_id: Option<String>,
        exercise: usize,
    ) -> Vec<UiAction> {
        let r = TestRequest {
            mode,
            duration_secs: m.settings.duration_secs,
            word_count: m.settings.word_count,
            text,
            lesson_id,
            exercise,
        };
        self.last_request = Some(r.clone());
        self.previous_screen = self.screen;
        self.navigate(Screen::Training);
        vec![UiAction::Start(r)]
    }
    fn handle_modal(&mut self, key: KeyEvent, m: &AppModel) -> Vec<UiAction> {
        if key.code == KeyCode::PageDown {
            self.modal_scroll = self.modal_scroll.saturating_add(4);
            return Vec::new();
        }
        if key.code == KeyCode::PageUp {
            self.modal_scroll = self.modal_scroll.saturating_sub(4);
            return Vec::new();
        }
        if key.code == KeyCode::Esc {
            self.modal = None;
            return Vec::new();
        }
        let Some(modal) = &mut self.modal else {
            return Vec::new();
        };
        match modal {
            Modal::Edit {
                purpose,
                text,
                error,
            } => match key.code {
                KeyCode::Backspace => {
                    pop_grapheme(text);
                    error.clear();
                    Vec::new()
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    if text.len() < 4096 {
                        text.push(c);
                    }
                    error.clear();
                    Vec::new()
                }
                KeyCode::Enter => {
                    let value = text.trim().to_string();
                    let action = match purpose {
                        EditPurpose::Profile => {
                            if value.is_empty() {
                                return Vec::new();
                            }
                            if m.profiles.iter().any(|p| p.eq_ignore_ascii_case(&value)) {
                                *error = tr(&m.settings.ui_language, "Name already exists").into();
                                return Vec::new();
                            }
                            UiAction::CreateProfile(value)
                        }
                        EditPurpose::Import => {
                            if value.is_empty() {
                                return Vec::new();
                            }
                            UiAction::Import(value)
                        }
                        EditPurpose::Number(index) => {
                            let mut settings = m.settings.clone();
                            let Ok(number) = value.parse::<f64>() else {
                                *error = "1–3600 / 1–10000 / 0–100".into();
                                return Vec::new();
                            };
                            if !number.is_finite() {
                                return Vec::new();
                            }
                            match index {
                                3 => settings.duration_secs = number.clamp(1.0, 3600.0) as u64,
                                4 => settings.word_count = number.clamp(1.0, 10000.0) as usize,
                                8 => settings.tape_offset = number.clamp(0.0, 100.0),
                                _ => {}
                            }
                            settings.validate();
                            UiAction::SettingsChanged(settings)
                        }
                    };
                    self.modal = None;
                    vec![action]
                }
                _ => Vec::new(),
            },
            Modal::Delete(name) => {
                if key.code == KeyCode::Enter {
                    let name = name.clone();
                    self.modal = None;
                    vec![UiAction::DeleteProfile(name)]
                } else {
                    Vec::new()
                }
            }
            Modal::Message { .. } | Modal::Detail(_) => {
                if key.code == KeyCode::Enter {
                    self.modal = None;
                }
                Vec::new()
            }
        }
    }
    fn change_test_size(&mut self, m: &AppModel, direction: i32) -> Vec<UiAction> {
        let mut s = m.settings.clone();
        if self.selected == 0 {
            let presets = [15, 30, 60, 120];
            let i = presets
                .iter()
                .position(|n| *n == s.duration_secs)
                .unwrap_or(2) as i32;
            s.duration_secs = presets[(i + direction).rem_euclid(4) as usize];
        } else {
            let presets = [10, 25, 50];
            let i = presets.iter().position(|n| *n == s.word_count).unwrap_or(1) as i32;
            s.word_count = presets[(i + direction).rem_euclid(3) as usize];
        }
        vec![UiAction::SettingsChanged(s)]
    }
    fn change_setting(&mut self, m: &AppModel, direction: i32) -> Vec<UiAction> {
        let mut s = m.settings.clone();
        match self.selected {
            0 => cycle(
                &mut s.ui_language,
                &["en", "ru", "fr", "de", "es"],
                direction,
            ),
            1 => cycle(
                &mut s.content_language,
                &["en", "ru", "fr", "de", "es"],
                direction,
            ),
            2 => cycle(
                &mut s.layout,
                &["qwerty", "jcuken", "azerty", "qwertz"],
                direction,
            ),
            3 => {
                s.duration_secs = s
                    .duration_secs
                    .saturating_add_signed(i64::from(direction) * 15)
                    .clamp(1, 3600)
            }
            4 => {
                s.word_count = s
                    .word_count
                    .saturating_add_signed(direction as isize * 5)
                    .clamp(1, 10000)
            }
            5 => s.no_backtracking = !s.no_backtracking,
            6 => s.final_space = !s.final_space,
            7 => s.tape = !s.tape,
            8 => s.tape_offset = (s.tape_offset + f64::from(direction) * 0.5).clamp(0.0, 100.0),
            9 => cycle(&mut s.cursor, &["bar", "underline", "block"], direction),
            10 => cycle(
                &mut s.animation,
                &["off", "slow", "medium", "fast"],
                direction,
            ),
            11 => cycle(&mut s.theme, &["dark", "light", "ocean"], direction),
            12 => s.invert = !s.invert,
            13 => s.monochrome = !s.monochrome,
            14 => s.focus = !s.focus,
            15 => s.separate_input = !s.separate_input,
            16 => s.hide_extras = !s.hide_extras,
            17 => s.high_contrast = !s.high_contrast,
            _ => {}
        }
        s.validate();
        vec![UiAction::SettingsChanged(s)]
    }
    pub fn render(&mut self, frame: &mut Frame, m: &AppModel) {
        let area = frame.area();
        let root = self.view(m, area.width, area.height);
        let palette = Palette::from_settings(&m.settings);
        frame.buffer_mut().set_style(area, palette.background);
        let placements = toolkit::render(&root, area, frame.buffer_mut(), &palette);
        if self.screen == Screen::Training
            && m.settings.cursor == "bar"
            && let Some(v) = &m.session
        {
            let interval = match m.settings.animation.as_str() {
                "slow" => 1200,
                "medium" => 700,
                "fast" => 350,
                _ => 0,
            };
            if (interval == 0 || (m.animation_tick / interval).is_multiple_of(2))
                && let Some(area) = placements
                    .iter()
                    .find(|p| p.id == "typing-viewport")
                    .map(|p| p.rect)
                && let Some(prepared) = self.viewport_cache.borrow().cached()
                && let Some((x, y)) =
                    prepared.cursor_cell(v.current_index, area, m.settings.tape_offset)
            {
                frame.set_cursor_position((x, y));
            }
        }
    }
    pub fn dump_layout(&mut self, width: u16, height: u16, m: &AppModel) -> String {
        let area = Rect::new(0, 0, width, height);
        let root = self.view(m, width, height);
        let mut buf = Buffer::empty(area);
        toolkit::render(&root, area, &mut buf, &Palette::from_settings(&m.settings))
            .iter()
            .map(|p| {
                format!(
                    "{}: x={} y={} w={} h={} clip={:?}",
                    p.id, p.rect.x, p.rect.y, p.rect.width, p.rect.height, p.clip
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn snapshot(&mut self, width: u16, height: u16, m: &AppModel) -> String {
        let area = Rect::new(0, 0, width, height);
        let root = self.view(m, width, height);
        let mut buf = Buffer::empty(area);
        let palette = Palette::from_settings(&m.settings);
        buf.set_style(area, palette.background);
        toolkit::render(&root, area, &mut buf, &palette);
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn view(&self, m: &AppModel, width: u16, height: u16) -> Node {
        let spacious = width >= 50 && height >= 16;
        let shell_width = match self.screen {
            Screen::Training => 96,
            Screen::Results => 76,
            Screen::Home | Screen::Tests | Screen::Profiles => 60,
            _ => 84,
        };
        let width = if spacious {
            width.min(shell_width).saturating_sub(6)
        } else {
            width
        };
        let height = if spacious {
            height.min(40).saturating_sub(4)
        } else {
            height
        };
        self.page_step.set(height.saturating_sub(5).max(1));
        let lang = &m.settings.ui_language;
        let t = |s: &str| tr(lang, s).to_string();
        let title = match self.screen {
            Screen::Home => "Typing trainer",
            Screen::Tests => "Start test",
            Screen::Training => {
                if m.session.as_ref().is_some_and(|v| v.paused) {
                    "Paused"
                } else if m
                    .session
                    .as_ref()
                    .is_some_and(|v| v.elapsed_secs > 0.0 || v.current_index > 0)
                {
                    "Typing"
                } else {
                    "Type to start"
                }
            }
            Screen::Results => "Result",
            Screen::Settings => "Settings",
            Screen::Profiles => "Profiles",
            Screen::History => "History",
            Screen::Records => "Personal records",
            Screen::Lessons => "Lessons",
            Screen::Exercises => "Exercises",
            Screen::Adaptive => "Adaptive practice",
            Screen::Custom => "Custom text",
            Screen::Help => "Help",
        };
        let body = match self.screen {
            Screen::Home => {
                let labels = [
                    "Start test",
                    "Lessons",
                    "Adaptive practice",
                    "Custom text",
                    "History",
                    "Personal records",
                    "Settings",
                    "Profiles",
                    "Help",
                    "Quit",
                ];
                self.menu("home", labels.iter().map(|s| t(s)).collect())
                    .scroll_follow(self.scroll, format!("home-{}", self.selected))
            }
            Screen::Tests => {
                let labels = [
                    "Timed test",
                    "Word count",
                    "Text test",
                    "Numbers",
                    "Punctuation",
                    "Mixed",
                ];
                let options = Node::text(
                    "test-options",
                    format!("{}s · {}", m.settings.duration_secs, m.settings.word_count),
                )
                .role(Role::Muted);
                let modes = self
                    .menu("test-modes", labels.iter().map(|s| t(s)).collect())
                    .scroll_follow(self.scroll, format!("test-modes-{}", self.selected));
                Node::column("tests", vec![options, modes]).gap(if height > 12 { 1 } else { 0 })
            }
            Screen::Settings => {
                let values = setting_values(&m.settings);
                let children = SETTING_NAMES
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let value = if let Some(enabled) = setting_bool(&m.settings, i) {
                            t(if enabled { "On" } else { "Off" })
                        } else if i == 7 {
                            t(if m.settings.tape { "Tape" } else { "Rows" })
                        } else {
                            t(&values[i])
                        };
                        Node::text(
                            format!("setting-{i}"),
                            format!(
                                "{} {}: {}",
                                if i == self.selected { "›" } else { " " },
                                t(name),
                                value
                            ),
                        )
                        .role(if i == self.selected {
                            Role::Selected
                        } else {
                            Role::Text
                        })
                    })
                    .collect();
                Node::column("settings-list", children)
                    .scroll_follow(self.scroll, format!("setting-{}", self.selected))
            }
            Screen::Profiles => {
                let mut names: Vec<_> = m
                    .profiles
                    .iter()
                    .map(|name| format!("{} {}", if *name == m.profile { "●" } else { "○" }, name))
                    .collect();
                names.push(t("Create profile"));
                self.menu("profiles", names)
                    .scroll_follow(self.scroll, format!("profiles-{}", self.selected))
            }
            Screen::History | Screen::Records => {
                let results = if self.screen == Screen::History {
                    &m.history
                } else {
                    &m.records
                };
                let filter = if self.history_filter.is_empty() {
                    t("All")
                } else {
                    self.history_filter.clone()
                };
                let mut children = vec![
                    Node::text(
                        "history-filter",
                        format!(
                            "{} {} · {}: {}",
                            t("Page"),
                            self.history_offset / 8 + 1,
                            t("Filter"),
                            filter
                        ),
                    )
                    .role(Role::Muted),
                ];
                if results.is_empty() {
                    children.push(Node::text(
                        "history-empty",
                        t("No results yet. Start a test."),
                    ));
                } else {
                    let labels = results
                        .iter()
                        .map(|r| {
                            format!(
                                "{} · {} / {} · {:.1} WPM · {:.1}%",
                                r.timestamp, r.language, r.category, r.correct_wpm, r.accuracy
                            )
                        })
                        .collect();
                    children.push(
                        self.menu("history-items", labels)
                            .scroll_follow(self.scroll, format!("history-items-{}", self.selected)),
                    );
                }
                Node::column("history", children).gap(1)
            }
            Screen::Lessons => {
                let completed: usize = m.lessons.iter().map(|l| l.completed).sum();
                let total: usize = m.lessons.iter().map(|l| l.total).sum();
                let cards = m
                    .lessons
                    .iter()
                    .enumerate()
                    .map(|(i, lesson)| {
                        let marker = if i == self.selected { "›" } else { " " };
                        if width < 50 || height < 12 {
                            return Node::text(
                                format!("lesson-{}", lesson.id),
                                format!(
                                    "{} {} {} · {} · {}/{}{}",
                                    marker,
                                    t("Lesson"),
                                    i + 1,
                                    lesson.keys,
                                    lesson.completed,
                                    lesson.total,
                                    if lesson.unlocked {
                                        String::new()
                                    } else {
                                        format!(" · {}", t("Locked"))
                                    }
                                ),
                            )
                            .role(if i == self.selected {
                                Role::Selected
                            } else {
                                Role::Muted
                            });
                        }
                        let title =
                            format!("{} {} {} · {}", marker, t("Lesson"), i + 1, lesson.keys);
                        let status = if lesson.unlocked {
                            String::new()
                        } else {
                            t("Locked")
                        };
                        let progress = format!(
                            "{} {}/{} {}",
                            segments(lesson.completed, lesson.total),
                            lesson.completed,
                            lesson.total,
                            status
                        );
                        let content = Node::column(
                            format!("lesson-body-{i}"),
                            vec![
                                Node::text(format!("keys-{i}"), &lesson.keys),
                                Node::text(format!("progress-{i}"), progress),
                            ],
                        );
                        Node::panel(format!("lesson-{}", lesson.id), title, content).role(
                            if i == self.selected {
                                Role::Accent
                            } else if lesson.unlocked {
                                Role::Text
                            } else {
                                Role::Muted
                            },
                        )
                    })
                    .collect();
                let grid = Node::new(
                    "lesson-grid",
                    Kind::Grid {
                        children: cards,
                        min_column: 24,
                    },
                )
                .gap(1);
                let content = if m.lessons.is_empty() {
                    Node::text(
                        "lessons-empty",
                        t("No lessons available for this selection."),
                    )
                } else {
                    let selected = m
                        .lessons
                        .get(self.selected)
                        .map_or_else(String::new, |l| format!("lesson-{}", l.id));
                    grid.scroll_follow(self.scroll.saturating_mul(2), selected)
                };
                Node::column(
                    "lessons",
                    vec![
                        Node::text(
                            "global-progress",
                            format!("{} {completed}/{total}", t("Progress")),
                        )
                        .role(Role::Accent),
                        content,
                    ],
                )
                .gap(1)
            }
            Screen::Exercises => {
                let lesson = m
                    .lessons
                    .iter()
                    .enumerate()
                    .find(|(_, lesson)| Some(&lesson.id) == self.lesson_id.as_ref());
                let title = lesson.map_or_else(String::new, |(i, lesson)| {
                    format!("{} {} · {}", t("Lesson"), i + 1, lesson.keys)
                });
                let labels = lesson.map_or_else(Vec::new, |(_, lesson)| {
                    lesson
                        .exercises
                        .iter()
                        .enumerate()
                        .map(|(i, name)| localized_exercise(name, i, lang))
                        .collect()
                });
                let menu = self
                    .menu("exercise-list", labels)
                    .scroll_follow(self.scroll, format!("exercise-list-{}", self.selected));
                Node::column(
                    "exercises",
                    vec![Node::text("exercise-title", title).role(Role::Accent), menu],
                )
                .gap(1)
            }
            Screen::Adaptive => {
                let a = &m.adaptive;
                let children = vec![
                    Node::text(
                        "adaptive-target",
                        format!(
                            "{}: {} · {} {}/{}",
                            t("Target key"),
                            a.target,
                            t("Progress"),
                            a.completed,
                            a.total
                        ),
                    )
                    .role(Role::Accent),
                    Node::text(
                        "adaptive-explanation",
                        localized_adaptive(&a.explanation, lang),
                    ),
                    Node::text(
                        "adaptive-confidence",
                        format!("{}: {:.0}%", t("Confidence"), a.confidence * 100.0),
                    ),
                    Node::text(
                        "adaptive-mastered",
                        format!("{}: {}", t("Mastered"), a.mastered),
                    )
                    .role(Role::Correct),
                    Node::text(
                        "adaptive-available",
                        format!("{}: {}", t("Available"), a.available),
                    ),
                    Node::text("adaptive-locked", format!("{}: {}", t("Locked"), a.locked))
                        .role(Role::Muted),
                    keyboard_node(m, &a.target, width >= 90 && height >= 32, None),
                ];
                Node::column("adaptive", children)
                    .gap(1)
                    .scroll(self.scroll)
            }
            Screen::Custom => {
                let tail = editor_tail(
                    &self.custom,
                    usize::from(width) * usize::from(height.max(4)),
                );
                Node::panel(
                    "custom-editor",
                    t("Custom text"),
                    Node::text("custom-content", format!("{tail}▏")).scroll(u16::MAX),
                )
                .height(Length::Fill(1))
            }
            Screen::Help => {
                let labels = [
                    (
                        "help-metrics",
                        "Accuracy remembers incorrect attempts after corrections. Backspace only changes the current word. Paste is rejected in scored tests. Hidden extra characters still count as errors.",
                    ),
                    (
                        "help-terminal",
                        "Change font size in your terminal. Layout adapts to cells. Cursor animation off reduces motion. UI language, text language and keyboard hints are independent.",
                    ),
                    (
                        "help-records",
                        "Offline personal records. Online rankings require a separate service and cannot guarantee human typing.",
                    ),
                ];
                Node::column(
                    "help",
                    labels
                        .iter()
                        .map(|(id, text)| Node::text(*id, t(text)))
                        .collect(),
                )
                .gap(1)
                .scroll(self.scroll)
            }
            Screen::Training => self.training(m, width, height),
            Screen::Results => {
                let nodes = m
                    .result
                    .as_ref()
                    .map_or_else(Vec::new, |r| result_nodes(r, lang));
                let mut options = vec![t("Retry")];
                if self
                    .last_request
                    .as_ref()
                    .is_some_and(|r| r.mode == TestMode::Lesson)
                {
                    options.push(t("Next exercise"));
                }
                options.push(t("Home"));
                let details = Node::column("result-details", nodes).scroll(self.scroll);
                Node::column(
                    "results",
                    vec![details, self.menu("result-actions", options)],
                )
                .gap(1)
            }
        };
        let footer = match self.screen {
            Screen::Training => "Ctrl-P pause/resume · Esc abort",
            Screen::Settings => "Left/right change; Enter edits numbers",
            Screen::Profiles => "Enter selects · N creates · D deletes",
            Screen::History | Screen::Records => "Left/right page · F filter · E export · I import",
            Screen::Custom => "F2 / Ctrl-S starts · Esc returns · paste allowed",
            Screen::Adaptive => "Enter starts · O explains",
            Screen::Tests => "Left/right presets · D duration · W word count",
            _ => "Controls: arrows, Enter, Esc",
        };
        let mut children = Vec::new();
        if !(self.screen == Screen::Training && m.settings.focus) {
            children.push(
                Node::text(
                    "header",
                    if height <= 12 {
                        t(title)
                    } else {
                        format!(
                            "{} · {} · {} / {}",
                            t(title),
                            m.profile,
                            m.settings.content_language,
                            m.settings.layout
                        )
                    },
                )
                .role(Role::Accent),
            );
        }
        children.push(body.height(Length::Fill(1)));
        if !(self.screen == Screen::Training && m.settings.focus) {
            if !m.save_status.is_empty() {
                children.push(
                    Node::text("save-status", localized_status(&m.save_status, lang))
                        .role(Role::Muted),
                );
            }
            children.push(
                Node::text(
                    "footer",
                    if height <= 8 {
                        if self.screen == Screen::Training {
                            "Esc · Ctrl-P".into()
                        } else if matches!(
                            self.screen,
                            Screen::Results | Screen::Help | Screen::Adaptive
                        ) {
                            "PgUp/PgDn · Esc".into()
                        } else {
                            match self.screen {
                                Screen::Settings => "←→ · Enter · Esc",
                                Screen::Profiles => "Enter · N · D · Esc",
                                Screen::History | Screen::Records => "←→ · F · E/I · Esc",
                                Screen::Custom => "F2 · Esc",
                                Screen::Tests => "←→ · D/W · Enter · Esc",
                                _ => "↑↓ · Enter · Esc",
                            }
                            .into()
                        }
                    } else {
                        t(footer)
                    },
                )
                .role(Role::Muted),
            );
        }
        let root = Node::column("screen", children).gap(
            if height > 12
                && self.screen != Screen::Training
                && !(self.screen == Screen::Results && height < 28)
            {
                1
            } else {
                0
            },
        );
        let root = if spacious {
            Node::panel("app-shell", "BLIND PRINTING", root.padding(2, 1))
                .role(Role::Muted)
                .surface(Role::Text)
                .bounded_center(shell_width, 40)
        } else {
            root
        };
        if let Some(modal) = &self.modal {
            let modal_node = match modal {
                Modal::Edit {
                    purpose,
                    text,
                    error,
                } => {
                    let title = match purpose {
                        EditPurpose::Profile => t("Profile name"),
                        EditPurpose::Import => t("Import path"),
                        EditPurpose::Number(i) => t(SETTING_NAMES[*i]),
                    };
                    Node::panel(
                        "edit-dialog",
                        title,
                        Node::column(
                            "edit-dialog-body",
                            vec![
                                Node::text("edit-text", format!("{text}▏")),
                                Node::text("edit-error", error).role(Role::Error),
                                Node::text(
                                    "edit-controls",
                                    t("Press Enter to confirm · Esc cancels"),
                                )
                                .role(Role::Muted),
                            ],
                        )
                        .gap(1),
                    )
                }
                Modal::Delete(name) => Node::panel(
                    "delete-dialog",
                    t("Delete this profile?"),
                    Node::column(
                        "delete-body",
                        vec![
                            Node::text("delete-name", name),
                            Node::text(
                                "delete-controls",
                                t("Press Enter to confirm · Esc cancels"),
                            ),
                        ],
                    )
                    .gap(1),
                ),
                Modal::Message { title, text } => Node::panel(
                    "message-dialog",
                    title,
                    Node::column(
                        "message-body",
                        vec![
                            Node::text("message-text", text),
                            Node::text(
                                "message-controls",
                                t("Press Enter to confirm · Esc cancels"),
                            )
                            .role(Role::Muted),
                        ],
                    )
                    .gap(1)
                    .scroll(self.modal_scroll),
                ),
                Modal::Detail(r) => Node::panel(
                    "detail-dialog",
                    t("Result"),
                    Node::column("detail-body", result_nodes(r, lang))
                        .gap(1)
                        .scroll(self.modal_scroll),
                ),
            };
            Node::new(
                "modal-overlay",
                Kind::Overlay(vec![
                    root,
                    modal_node
                        .max_width(64)
                        .width(Length::Percent(90))
                        .anchor(Alignment::Center, Alignment::Center),
                ]),
            )
        } else {
            root
        }
    }
    fn menu(&self, id: &str, items: Vec<String>) -> Node {
        Node::column(
            id,
            items
                .into_iter()
                .enumerate()
                .map(|(i, item)| {
                    Node::text(
                        format!("{id}-{i}"),
                        format!("{} {item}", if self.selected == i { "›" } else { " " }),
                    )
                    .role(if self.selected == i {
                        Role::Selected
                    } else {
                        Role::Text
                    })
                })
                .collect(),
        )
    }
    fn training(&self, m: &AppModel, width: u16, height: u16) -> Node {
        let lang = &m.settings.ui_language;
        let t = |s: &str| tr(lang, s).to_string();
        let Some(v) = &m.session else {
            return Node::text("training-wait", t("Type to start"));
        };
        if width < 12 || height < 4 {
            return Node::text(
                "terminal-small",
                t("Terminal too small. Resize to continue."),
            );
        }
        let typing_width = width;
        let viewport_height = if m.settings.tape {
            1
        } else if height >= 32 {
            5
        } else {
            3
        };
        let prepared = self.viewport_cache.borrow_mut().prepare(
            &v.target,
            v.target_id,
            typing_width,
            m.settings.tape,
        );
        let paint = toolkit::TypingPaint::visible(
            v,
            &prepared,
            &m.settings,
            m.animation_tick,
            viewport_height,
        );
        let typing = Node::new(
            "typing-viewport",
            Kind::Typing {
                prepared,
                paint: Box::new(paint),
            },
        )
        .width(Length::Fill(1))
        .height(Length::Cells(viewport_height));
        let mut children = vec![typing];
        if m.settings.separate_input {
            let word = if v.current_word.is_empty() {
                &v.typed
            } else {
                &v.current_word
            };
            let word = input_tail(word, width.saturating_sub(3));
            if height <= 12 {
                children.push(Node::text("current-word", format!("{word}▏")));
            } else {
                children.push(Node::panel(
                    "current-input",
                    t("Separate input"),
                    Node::text("current-word", word),
                ));
            }
        }
        if !m.settings.hide_extras
            && !m.settings.separate_input
            && !v.extras.is_empty()
            && height >= 12
        {
            children.push(
                Node::text(
                    "extra-input",
                    format!(
                        "{}: {}",
                        t("Extra characters"),
                        input_tail(
                            &v.extras,
                            width.saturating_sub(
                                UnicodeWidthStr::width(t("Extra characters").as_str()) as u16 + 2
                            )
                        )
                    ),
                )
                .role(Role::Error),
            );
        }
        if v.paused {
            children.push(Node::text("pause-status", t("Paused")).role(Role::Selected));
        }
        if !m.settings.focus {
            let metrics = if height <= 12 {
                format!(
                    "{:.0} WPM · {:.0}% · {}!",
                    v.correct_wpm, v.accuracy, v.errors
                )
            } else {
                format!(
                    "{:.1} WPM · {:.1} raw · {} {:.1}% · {} {} · {:.1}s{}",
                    v.correct_wpm,
                    v.raw_wpm,
                    t("Accuracy"),
                    v.accuracy,
                    t("Errors"),
                    v.errors,
                    v.elapsed_secs,
                    v.remaining_secs
                        .map_or_else(String::new, |s| format!(" / {s:.1}s"))
                )
            };
            children.push(Node::text("live-metrics", metrics));
            if height >= 14 && !(height >= 20 && width >= 62) {
                children.push(
                    Node::text(
                        "finger-hint",
                        format!(
                            "{}: {} · {}",
                            t("Target key"),
                            v.key_hint,
                            localized_finger_hint(&v.finger_hint, lang)
                        ),
                    )
                    .role(Role::Muted),
                );
            }
        }

        if !m.settings.focus && height >= 20 && width >= 62 {
            children.push(
                keyboard_node(
                    m,
                    &v.key_hint,
                    width >= 90 && height >= 32 && !m.settings.separate_input,
                    Some(&v.finger_hint),
                )
                .anchor(Alignment::Center, Alignment::Start)
                .height(Length::Content),
            );
        }
        Node::column("training", children).gap(if height >= 32 { 1 } else { 0 })
    }
}
const SETTING_NAMES: &[&str] = &[
    "UI language",
    "Content language",
    "Keyboard layout",
    "Duration (seconds)",
    "Word count",
    "No backtracking",
    "Final space required",
    "Text view",
    "Tape cursor offset (%)",
    "Cursor shape",
    "Cursor animation",
    "Theme",
    "Invert colors",
    "Monochrome",
    "Focus mode",
    "Separate input",
    "Hide extra characters",
    "High contrast",
];
fn setting_values(s: &Settings) -> Vec<String> {
    vec![
        s.ui_language.clone(),
        s.content_language.clone(),
        s.layout.clone(),
        s.duration_secs.to_string(),
        s.word_count.to_string(),
        s.no_backtracking.to_string(),
        s.final_space.to_string(),
        s.tape.to_string(),
        format!("{:.1}", s.tape_offset),
        s.cursor.clone(),
        s.animation.clone(),
        s.theme.clone(),
        s.invert.to_string(),
        s.monochrome.to_string(),
        s.focus.to_string(),
        s.separate_input.to_string(),
        s.hide_extras.to_string(),
        s.high_contrast.to_string(),
    ]
}
fn setting_bool(s: &Settings, i: usize) -> Option<bool> {
    match i {
        5 => Some(s.no_backtracking),
        6 => Some(s.final_space),
        12 => Some(s.invert),
        13 => Some(s.monochrome),
        14 => Some(s.focus),
        15 => Some(s.separate_input),
        16 => Some(s.hide_extras),
        17 => Some(s.high_contrast),
        _ => None,
    }
}
fn cycle(value: &mut String, choices: &[&str], direction: i32) {
    let i = choices.iter().position(|x| *x == value).unwrap_or(0) as i32;
    *value = choices[(i + direction).rem_euclid(choices.len() as i32) as usize].into();
}
fn pop_grapheme(s: &mut String) {
    if let Some((i, _)) = s.grapheme_indices(true).next_back() {
        s.truncate(i);
    }
}
fn segments(done: usize, total: usize) -> String {
    (0..total.min(12))
        .map(|i| if i < done { '■' } else { '□' })
        .collect()
}
fn result_nodes(r: &ResultView, lang: &str) -> Vec<Node> {
    let t = |s: &str| tr(lang, s).to_string();
    vec![
        Node::row(
            "result-highlights",
            vec![
                Node::panel(
                    "result-speed-card",
                    t("Correct speed"),
                    Node::column(
                        "result-speed-value",
                        vec![
                            Node::text("result-correct", format!("{:.1} WPM", r.correct_wpm))
                                .role(Role::Accent),
                            Node::text("result-cpm", format!("{:.1} CPM", r.cpm)).role(Role::Muted),
                        ],
                    ),
                )
                .width(Length::Fill(1))
                .role(Role::Muted),
                Node::panel(
                    "result-accuracy-card",
                    t("Accuracy"),
                    Node::column(
                        "result-accuracy-value",
                        vec![
                            Node::text("result-accuracy", format!("{:.2}%", r.accuracy))
                                .role(Role::Correct),
                            Node::text(
                                "result-raw",
                                format!("{}: {:.1} WPM", t("Raw speed"), r.raw_wpm),
                            )
                            .role(Role::Muted),
                        ],
                    ),
                )
                .width(Length::Fill(1))
                .role(Role::Muted),
            ],
        )
        .gap(2)
        .width(Length::Fill(1)),
        Node::text(
            "result-category",
            format!("{} · {} / {}", r.category, r.language, r.layout),
        )
        .role(Role::Muted),
        Node::text(
            "result-errors",
            format!(
                "{}: {} · {}: {} · {}: {}",
                t("Substitutions"),
                r.substitutions,
                t("Extra characters"),
                r.extras,
                t("Omissions"),
                r.omissions
            ),
        ),
        Node::text(
            "result-duration",
            if r.wall_duration_secs > r.duration_secs + 0.001 {
                format!(
                    "{}: {:.2}s · {}: {:.2}s",
                    tr(lang, "Active duration"),
                    r.duration_secs,
                    tr(lang, "Elapsed duration"),
                    r.wall_duration_secs
                )
            } else {
                format!("{}: {:.2}s", t("Duration"), r.duration_secs)
            },
        ),
        Node::text(
            "result-valid",
            t(if r.valid {
                "Eligible for records"
            } else {
                "Practice / interrupted"
            }),
        )
        .role(if r.valid { Role::Correct } else { Role::Muted }),
        Node::panel(
            "result-chart",
            t("Speed by second"),
            Node::new("speed-graph", Kind::Graph(r.samples.clone())).height(Length::Cells(3)),
        ),
    ]
}
fn keyboard_node(m: &AppModel, target: &str, comfortable: bool, live_hint: Option<&str>) -> Node {
    use typing_core::{KeyboardLayout, key_hint_for, keyboard_keys};
    let layout = match m.settings.layout.as_str() {
        "jcuken" => KeyboardLayout::Jcuken,
        "azerty" => KeyboardLayout::Azerty,
        "qwertz" => KeyboardLayout::Qwertz,
        _ => KeyboardLayout::Qwerty,
    };
    let hint = key_hint_for(layout, target);
    let keys = keyboard_keys(layout);
    let mut children = Vec::new();
    for row in 0..5 {
        let indent = if comfortable {
            [0, 2, 3, 5, 14][row]
        } else {
            [0, 1, 2, 3, 10][row]
        };
        let mut cells =
            vec![Node::text(format!("key-indent-{row}"), "").width(Length::Cells(indent))];
        cells.extend(keys.iter().filter(|k| usize::from(k.row) == row).map(|k| {
            let selected = hint.as_ref().is_some_and(|h| h.label == k.label);
            let same_finger = hint.as_ref().is_some_and(|h| h.finger == k.finger);
            let role = if selected {
                Role::Selected
            } else if same_finger {
                Role::Accent
            } else {
                Role::Muted
            };
            let label = if k.label == "space" {
                "␣".into()
            } else {
                k.label.to_uppercase()
            };
            if comfortable {
                Node::panel(
                    format!("key-{row}-{}", k.label),
                    "",
                    Node::text(format!("key-label-{row}-{}", k.label), label)
                        .role(role)
                        .anchor(Alignment::Center, Alignment::Center)
                        .surface(if selected { Role::Selected } else { Role::Text }),
                )
                .width(Length::Cells(if k.label == "space" { 27 } else { 5 }))
                .height(Length::Cells(3))
                .role(if selected { Role::Accent } else { role })
            } else {
                Node::text(
                    format!("key-{row}-{}", k.label),
                    if k.label == "space" {
                        "[        ␣        ]".into()
                    } else {
                        format!("[{label}]")
                    },
                )
                .width(Length::Cells(if k.label == "space" { 19 } else { 3 }))
                .role(role)
            }
        }));
        children.push(
            Node::row(format!("keyboard-row-{row}"), cells).gap(if comfortable { 0 } else { 1 }),
        );
    }
    let finger = hint.as_ref().map_or("", |h| h.finger.as_str());
    children.push(
        Node::text(
            "finger-name",
            localized_finger_hint(
                live_hint.filter(|s| !s.is_empty()).unwrap_or(finger),
                &m.settings.ui_language,
            ),
        )
        .role(Role::Accent),
    );
    if let Some(modifier) = hint
        .and_then(|h| h.modifier)
        .filter(|_| live_hint.is_none_or(str::is_empty))
    {
        children.push(
            Node::text("key-modifier", tr(&m.settings.ui_language, &modifier)).role(Role::Muted),
        );
    }
    Node::panel(
        "keyboard",
        tr(&m.settings.ui_language, "Keyboard / fingers"),
        Node::column("keyboard-keys", children),
    )
}

fn input_tail(text: &str, columns: u16) -> String {
    let mut start = text.len();
    let mut used = 0;
    for (index, grapheme) in text.grapheme_indices(true).rev() {
        let cells = UnicodeWidthStr::width(grapheme) as u16;
        if used + cells > columns.saturating_sub(1) {
            break;
        }
        used += cells;
        start = index;
    }
    if start > 0 {
        format!("…{}", &text[start..])
    } else {
        text.to_owned()
    }
}

fn editor_tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn localized_finger_hint(hint: &str, lang: &str) -> String {
    hint.split(" + ")
        .map(|part| tr(lang, part))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn localized_exercise(name: &str, index: usize, lang: &str) -> String {
    for prefix in ["Words", "Слова", "Mots", "Wörter", "Palabras"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return format!("{}{}", tr(lang, "Word count"), rest);
        }
    }
    for prefix in [
        "Key drills",
        "Упражнение букв",
        "Exercices de touches",
        "Tastenübung",
        "Ejercicios de teclas",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return format!("{}{}", tr(lang, "Key drills"), rest);
        }
    }
    if name.len() > 80 {
        format!(
            "{} {} · {}…",
            tr(lang, "Exercise"),
            index + 1,
            name.chars().take(48).collect::<String>()
        )
    } else {
        name.to_string()
    }
}

fn localized_adaptive(explanation: &str, lang: &str) -> String {
    let reasons = [
        "Unlock two keys after 25 observations at 95%; drills if no words fit",
        "Открываем две буквы после 25 наблюдений с 95%; упражнения, если слов нет",
        "Deux touches après 25 observations à 95%; exercices sans mots adaptés",
        "Zwei Tasten nach 25 Beobachtungen mit 95%; sonst Tastenübungen",
        "Dos teclas tras 25 observaciones al 95%; ejercicios si no hay palabras",
    ];
    let column = match lang {
        "ru" => 1,
        "fr" => 2,
        "de" => 3,
        "es" => 4,
        _ => 0,
    };
    for reason in reasons {
        if let Some(rest) = explanation.strip_prefix(reason) {
            return format!("{}{}", reasons[column], rest);
        }
    }
    explanation.to_owned()
}

fn localized_status(status: &str, lang: &str) -> String {
    if let Some((prefix, rest)) = status.split_once(": ") {
        format!("{}: {}", tr(lang, prefix), tr(lang, rest))
    } else {
        tr(lang, status).to_owned()
    }
}
