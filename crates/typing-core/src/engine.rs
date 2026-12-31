use crate::*;
use std::{collections::BTreeMap, sync::Arc};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
#[derive(Debug, Clone)]
struct Word {
    text: Vec<Arc<str>>,
    start: usize,
    separator: Option<String>,
}
#[derive(Debug, Clone)]
struct Entered {
    text: String,
    at_us: u64,
    observation: usize,
}
/// State transitions are independent of render frequency and system clock.
#[derive(Debug, Clone)]
pub struct Engine {
    spec: SessionSpec,
    target: String,
    words: Vec<Word>,
    word: usize,
    input: Vec<Entered>,
    closed_typed: String,
    phase: Phase,
    start: Option<u64>,
    last_time: u64,
    last_input: Option<u64>,
    pause_start: Option<u64>,
    composition_deadline: Option<u64>,
    paused_us: u64,
    closed_correct: u64,
    closed_substitutions: u64,
    closed_extras: u64,
    closed_omissions: u64,
    closed_positions: usize,
    credits: Vec<u64>,
    observations: Vec<KeyObservation>,
    attempt_times: Vec<u64>,
    flags: Vec<String>,
    total_positions: usize,
    correct_attempts: u64,
    marks: Vec<CoreMark>,
    aligned: BTreeMap<usize, String>,
    result: Option<SessionResult>,
}
impl Engine {
    pub fn new(spec: SessionSpec, target: String) -> Result<Self, CoreError> {
        spec.validate()?;
        let target = normalize_custom_text(&target)?;
        let mut words = vec![];
        let mut start = 0;
        let mut current = vec![];
        let mut intern = BTreeMap::<String, Arc<str>>::new();
        let mut graph_count = 0;
        for (i, g) in target.graphemes(true).enumerate() {
            graph_count = i + 1;
            if g == " " || g == "\n" {
                words.push(Word {
                    text: std::mem::take(&mut current),
                    start,
                    separator: Some(g.to_owned()),
                });
                start = i + 1;
            } else {
                let value = if let Some(value) = intern.get(g) {
                    value.clone()
                } else {
                    let value = Arc::<str>::from(g);
                    intern.insert(g.to_owned(), value.clone());
                    value
                };
                current.push(value);
            }
        }
        words.push(Word {
            text: current,
            start,
            separator: spec.rules.require_final_space.then(|| " ".into()),
        });
        let total_positions = graph_count + usize::from(spec.rules.require_final_space);
        Ok(Self {
            spec,
            target,
            words,
            word: 0,
            input: vec![],
            closed_typed: String::new(),
            phase: Phase::Ready,
            start: None,
            last_time: 0,
            last_input: None,
            pause_start: None,
            composition_deadline: None,
            paused_us: 0,
            closed_correct: 0,
            closed_substitutions: 0,
            closed_extras: 0,
            closed_omissions: 0,
            closed_positions: 0,
            credits: vec![],
            observations: vec![],
            attempt_times: vec![],
            flags: vec![],
            total_positions,
            correct_attempts: 0,
            marks: vec![CoreMark::Pending; total_positions],
            aligned: BTreeMap::new(),
            result: None,
        })
    }
    pub fn spec(&self) -> &SessionSpec {
        &self.spec
    }
    pub fn target(&self) -> &str {
        &self.target
    }
    pub fn typed(&self) -> String {
        let mut s = self.closed_typed.clone();
        for g in &self.input {
            s.push_str(&g.text);
        }
        s
    }
    pub fn cursor(&self) -> usize {
        self.words.get(self.word).map_or_else(
            || self.total_positions - usize::from(self.spec.rules.require_final_space),
            |w| w.start + self.input.len().min(w.text.len()),
        )
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn current_word(&self) -> String {
        self.input.iter().map(|g| g.text.as_str()).collect()
    }
    pub fn expected(&self) -> Option<String> {
        let w = self.words.get(self.word)?;
        w.text
            .get(self.input.len())
            .map(ToString::to_string)
            .or_else(|| w.separator.clone())
    }
    pub fn display_marks(&self) -> Vec<CoreMark> {
        self.display_marks_range(0, self.total_positions)
    }
    pub fn display_marks_range(&self, start: usize, len: usize) -> Vec<CoreMark> {
        let start = start.min(self.total_positions);
        let end = start.saturating_add(len).min(self.total_positions);
        let mut marks = self.marks[start..end].to_vec();
        if let Some(w) = self.words.get(self.word) {
            for (i, g) in self.input.iter().take(w.text.len()).enumerate() {
                let index = w.start + i;
                if (start..end).contains(&index) {
                    marks[index - start] = if w.text[i].as_ref() == g.text {
                        CoreMark::Correct
                    } else {
                        CoreMark::Error
                    };
                }
            }
        }
        marks
    }
    pub fn display_typed(&self) -> Vec<Option<String>> {
        self.display_typed_range(0, self.total_positions)
    }
    pub fn display_typed_range(&self, start: usize, len: usize) -> Vec<Option<String>> {
        let start = start.min(self.total_positions);
        let end = start.saturating_add(len).min(self.total_positions);
        let mut aligned = (start..end)
            .map(|index| self.aligned.get(&index).cloned())
            .collect::<Vec<_>>();
        if let Some(w) = self.words.get(self.word) {
            for (i, g) in self.input.iter().take(w.text.len()).enumerate() {
                let index = w.start + i;
                if (start..end).contains(&index) {
                    aligned[index - start] = Some(g.text.clone());
                }
            }
        }
        aligned
    }
    pub fn current_extras(&self) -> String {
        self.words.get(self.word).map_or(String::new(), |w| {
            self.input
                .iter()
                .skip(w.text.len())
                .map(|g| g.text.as_str())
                .collect()
        })
    }
    pub fn deadline_us(&self) -> Option<u64> {
        match (&self.spec.mode, self.start) {
            (TestMode::Time { seconds }, Some(start)) => {
                Some(start.saturating_add(u64::from(*seconds) * 1_000_000))
            }
            _ => None,
        }
    }
    pub fn next_deadline_us(&self) -> Option<u64> {
        if self.phase == Phase::Paused {
            return None;
        }
        match (self.deadline_us(), self.composition_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            _ => None,
        }
    }
    pub fn result(&self) -> Option<&SessionResult> {
        self.result.as_ref()
    }
    pub fn mark_integrity(&mut self, value: &str) {
        let value = if !value.is_empty()
            && value.len() <= 64
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            value
        } else {
            "invalid_integrity_flag"
        };
        self.flag(value);
        if let Some(result) = &mut self.result {
            result.integrity_flags = self.flags.clone();
        }
    }
    fn flag(&mut self, s: &str) {
        if !self.flags.iter().any(|f| f == s) {
            self.flags.push(s.to_owned());
        }
    }
    fn active_elapsed(&self, now: u64) -> u64 {
        self.start.map_or(0, |start| {
            let end = self.pause_start.unwrap_or(now);
            end.saturating_sub(start).saturating_sub(self.paused_us)
        })
    }
    fn effective_now(&self, now: u64) -> u64 {
        if let Some(start) = self.start
            && let TestMode::Time { seconds } = self.spec.mode
        {
            return now.min(start.saturating_add(u64::from(seconds) * 1_000_000));
        }
        now
    }
    pub fn metrics(&self, now: u64) -> Metrics {
        if let Some(r) = &self.result {
            return r.metrics.clone();
        }
        let now = self.effective_now(now.max(self.last_time));
        let elapsed = self.active_elapsed(now);
        let mut correct = self.closed_correct;
        let mut sub = self.closed_substitutions;
        let mut extra = self.closed_extras;
        if let Some(w) = self.words.get(self.word) {
            for (i, g) in self.input.iter().enumerate() {
                match w.text.get(i) {
                    Some(t) if t.as_ref() == g.text => correct += 1,
                    Some(_) => sub += 1,
                    None => extra += 1,
                }
            }
        }
        let attempts = self.attempt_times.len() as u64;
        let correct_attempts = self.correct_attempts;
        let minutes = elapsed as f64 / 60_000_000.0;
        let total = self.total_positions;
        let progress = self.closed_positions
            + self
                .words
                .get(self.word)
                .map_or(0, |w| self.input.len().min(w.text.len()));
        Metrics {
            elapsed_us: elapsed,
            wall_elapsed_us: self.start.map_or(0, |s| now.saturating_sub(s)),
            attempts,
            correct_attempts,
            correct,
            substitutions: sub,
            extras: extra,
            omissions: self.closed_omissions,
            raw_wpm: if minutes > 0.0 {
                attempts as f64 / 5.0 / minutes
            } else {
                0.0
            },
            wpm: if minutes > 0.0 {
                correct as f64 / 5.0 / minutes
            } else {
                0.0
            },
            cpm: if minutes > 0.0 {
                correct as f64 / minutes
            } else {
                0.0
            },
            accuracy: if attempts + self.closed_omissions > 0 {
                100.0 * correct_attempts as f64 / (attempts + self.closed_omissions) as f64
            } else {
                100.0
            },
            completion: if total > 0 {
                (progress as f64 / total as f64).min(1.0)
            } else {
                0.0
            },
        }
    }
    pub fn tick(&mut self, now: u64) -> Update {
        self.apply(InputAction::Tick, now)
    }
    pub fn apply(&mut self, action: InputAction, now: u64) -> Update {
        if let InputAction::Flag(value) = &action {
            self.mark_integrity(value);
            let mut update = self.apply(InputAction::Tick, now);
            update.changed = true;
            return update;
        }
        if matches!(self.phase, Phase::Finished | Phase::Aborted) {
            return Update::default();
        }
        if now < self.last_time {
            self.flag("non_monotonic_clock");
            return Update::default();
        }
        self.last_time = now;
        if self.phase == Phase::Running
            && let (Some(start), TestMode::Time { seconds }) = (self.start, &self.spec.mode)
        {
            let deadline = start.saturating_add(u64::from(*seconds) * 1_000_000);
            if now >= deadline {
                self.finish(deadline, true);
                return Update {
                    changed: true,
                    finished: true,
                };
            }
        }
        if self.phase == Phase::Running
            && self
                .composition_deadline
                .is_some_and(|deadline| now >= deadline)
        {
            let deadline = self.composition_deadline.take().unwrap();
            self.last_time = deadline;
            self.close_word("", deadline);
            return Update {
                changed: true,
                finished: self.phase == Phase::Finished,
            };
        }
        match action {
            InputAction::Tick | InputAction::Flag(_) => Update::default(),
            InputAction::Abort => {
                self.finish(now, false);
                Update {
                    changed: true,
                    finished: true,
                }
            }
            InputAction::PasteRejected => {
                self.flag("paste_rejected");
                Update {
                    changed: true,
                    finished: false,
                }
            }
            InputAction::Pause => {
                if matches!(self.spec.mode, TestMode::Time { .. }) {
                    self.flag("pause_rejected");
                } else if self.phase == Phase::Running {
                    self.pause_start = Some(now);
                    self.phase = Phase::Paused;
                    self.flag("paused");
                }
                Update {
                    changed: true,
                    finished: false,
                }
            }
            InputAction::Resume => {
                if let Some(start) = self.pause_start.take() {
                    let duration = now.saturating_sub(start);
                    self.paused_us += duration;
                    if let Some(deadline) = &mut self.composition_deadline {
                        *deadline = deadline.saturating_add(duration);
                    }
                    self.last_input = None;
                    self.phase = Phase::Running;
                }
                Update {
                    changed: true,
                    finished: false,
                }
            }
            InputAction::Backspace | InputAction::DeleteWord => {
                if self.phase == Phase::Paused
                    || !self.spec.rules.allow_corrections
                    || self.spec.rules.strict
                {
                    return Update::default();
                }
                self.composition_deadline = None;
                if action == InputAction::DeleteWord {
                    self.input.clear();
                } else {
                    self.input.pop();
                }
                Update {
                    changed: true,
                    finished: false,
                }
            }
            InputAction::Text(text) => {
                if self.phase == Phase::Paused {
                    return Update::default();
                }
                if text.chars().any(crate::content::forbidden_character) {
                    self.flag("control_rejected");
                    return Update {
                        changed: true,
                        finished: false,
                    };
                }
                for graph in graphemes(&text) {
                    if matches!(self.phase, Phase::Finished | Phase::Aborted) {
                        break;
                    }
                    self.enter(&graph, now);
                }
                Update {
                    changed: !text.is_empty(),
                    finished: matches!(self.phase, Phase::Finished | Phase::Aborted),
                }
            }
        }
    }
    fn enter(&mut self, graph: &str, now: u64) {
        if self.word >= self.words.len() {
            self.flag("target_exhausted");
            return;
        }

        if self.attempt_times.len() >= 1_000_000 {
            self.flag("input_limit");
            self.finish(now, false);
            return;
        }
        if let Some(last) = self.input.last() {
            let combined = format!("{}{graph}", last.text);
            if graphemes(&combined).len() == 1 {
                let nfc: String = combined.nfc().collect();
                let index = self.input.len() - 1;
                let observation = last.observation;
                self.input[index].text = nfc.clone();
                let expected = self.words[self.word]
                    .text
                    .get(index)
                    .map(ToString::to_string)
                    .unwrap_or_default();
                self.correct_attempts -= u64::from(self.observations[observation].correct);
                self.observations[observation].actual = Some(nfc.clone());
                self.observations[observation].correct = nfc == expected;
                self.correct_attempts += u64::from(nfc == expected);
                self.maybe_auto_finish(now);
                return;
            }
        }
        if graph != "\n" && unicode_width::UnicodeWidthStr::width(graph) == 0 {
            self.flag("invisible_rejected");
            return;
        }
        if self.start.is_none() {
            self.start = Some(now);
            self.phase = Phase::Running;
        }
        let w = &self.words[self.word];
        if self.input.len() >= w.text.len() + 256 {
            self.flag("input_limit");
            self.finish(now, false);
            return;
        }
        let separator = graph == " " || graph == "\n";
        let expected = if separator {
            w.separator.clone().unwrap_or_default()
        } else {
            w.text
                .get(self.input.len())
                .map(ToString::to_string)
                .unwrap_or_default()
        };
        let normalized: String = graph.nfc().collect();
        let interval = self
            .last_input
            .map(|t| now.saturating_sub(t))
            .filter(|d| *d <= 2_000_000);
        self.last_input = Some(now);
        let observation = self.observations.len();
        self.observations.push(KeyObservation {
            position: if separator {
                w.start + w.text.len()
            } else {
                w.start + self.input.len()
            },
            expected: expected.clone(),
            actual: Some(normalized.clone()),
            correct: expected == normalized,
            interval_us: interval,
        });
        self.correct_attempts += u64::from(expected == normalized);
        self.attempt_times.push(self.active_elapsed(now));
        if separator {
            if self.input.is_empty() && !w.text.is_empty() {
                self.closed_extras += 1;
                self.correct_attempts -= u64::from(expected == normalized);
                self.observations[observation].correct = false;
            } else {
                self.close_word(&normalized, now);
            }
        } else {
            self.input.push(Entered {
                text: normalized,
                at_us: self.active_elapsed(now),
                observation,
            });
            self.maybe_auto_finish(now);
        }
    }
    fn maybe_auto_finish(&mut self, now: u64) {
        if self.spec.rules.require_final_space || self.word + 1 != self.words.len() {
            return;
        }
        let w = &self.words[self.word];
        if self.input.len() < w.text.len() {
            return;
        }
        if self.input.len() == w.text.len()
            && let (Some(last), Some(target)) = (self.input.last(), w.text.last())
        {
            let actual: String = last.text.nfd().collect();
            let desired: String = target.nfd().collect();
            if actual != desired && desired.starts_with(&actual) {
                self.composition_deadline
                    .get_or_insert(now.saturating_add(750_000));
                return;
            }
        }
        self.close_word("", now);
    }
    fn close_word(&mut self, separator: &str, now: u64) {
        self.composition_deadline = None;
        let w = self.words[self.word].clone();
        for (i, target) in w.text.iter().enumerate() {
            let index = w.start + i;
            self.marks[index] = match self.input.get(i) {
                Some(g) if g.text == target.as_ref() => CoreMark::Correct,
                Some(_) => CoreMark::Error,
                None => CoreMark::Omitted,
            };
            if let Some(g) = self.input.get(i) {
                self.aligned.insert(index, g.text.clone());
            }
        }
        for (i, g) in self.input.iter().enumerate() {
            match w.text.get(i) {
                Some(t) if t.as_ref() == g.text => {
                    self.closed_correct += 1;
                    self.credits.push(g.at_us);
                }
                Some(_) => self.closed_substitutions += 1,
                None => self.closed_extras += 1,
            }
        }
        for (i, expected) in w.text.iter().enumerate().skip(self.input.len()) {
            self.closed_omissions += 1;
            self.observations.push(KeyObservation {
                position: w.start + i,
                expected: expected.to_string(),
                actual: None,
                correct: false,
                interval_us: None,
            });
        }
        for g in &self.input {
            self.closed_typed.push_str(&g.text);
        }
        self.closed_typed.push_str(separator);
        self.closed_positions += w.text.len();
        if w.separator.is_none() && !separator.is_empty() {
            self.closed_extras += 1;
        }
        if let Some(expected) = w.separator {
            let index = w.start + w.text.len();
            self.marks[index] = if separator == expected {
                CoreMark::Correct
            } else {
                CoreMark::Error
            };
            self.aligned.insert(index, separator.to_owned());
            self.closed_positions += 1;
            if separator == expected {
                self.closed_correct += 1;
                self.credits.push(self.active_elapsed(now));
            } else {
                self.closed_substitutions += 1;
            }
        }
        self.input.clear();
        self.word += 1;
        if self.word == self.words.len() && !matches!(self.spec.mode, TestMode::Time { .. }) {
            self.finish(now, true);
        }
    }
    fn finish(&mut self, now: u64, completed: bool) {
        let mut metrics = self.metrics(now);
        if completed && self.word == self.words.len() {
            metrics.completion = 1.0;
        }
        let mut credits = self.credits.clone();
        if let Some(w) = self.words.get(self.word) {
            for (i, g) in self.input.iter().enumerate() {
                if w.text
                    .get(i)
                    .is_some_and(|target| target.as_ref() == g.text)
                {
                    credits.push(g.at_us);
                }
            }
        }
        let mut buckets = std::collections::BTreeMap::<u32, SecondBucket>::new();
        for t in &self.attempt_times {
            let second = (t / 1_000_000) as u32;
            buckets
                .entry(second)
                .or_insert(SecondBucket {
                    second,
                    ..Default::default()
                })
                .attempts += 1;
        }
        for t in credits {
            let second = (t / 1_000_000) as u32;
            buckets
                .entry(second)
                .or_insert(SecondBucket {
                    second,
                    ..Default::default()
                })
                .correct += 1;
        }
        self.phase = if completed {
            Phase::Finished
        } else {
            Phase::Aborted
        };
        self.result = Some(SessionResult {
            spec: self.spec.clone(),
            target: self.target.clone(),
            metrics,
            buckets: buckets.into_values().collect(),
            observations: self.observations.clone(),
            integrity_flags: self.flags.clone(),
            completed,
        });
    }
}
