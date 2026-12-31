use crate::{CoreError, KeyboardLayout, Language, Preset, SessionSpec, TestMode};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
const EN: &str = include_str!("../../../data/words/en.txt");
const RU: &str = include_str!("../../../data/words/ru.txt");
const FR: &str = include_str!("../../../data/words/fr.txt");
const DE: &str = include_str!("../../../data/words/de.txt");
const ES: &str = include_str!("../../../data/words/es.txt");
pub fn word_list(language: Language) -> Vec<&'static str> {
    match language {
        Language::English => EN,
        Language::Russian => RU,
        Language::French => FR,
        Language::German => DE,
        Language::Spanish => ES,
    }
    .split_whitespace()
    .collect()
}
/// Fixed xorshift algorithm deliberately versioned independently of dependency RNGs.
pub(crate) struct Rng(u64);
impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub(crate) fn pick(&mut self, n: usize) -> usize {
        (self.next() % (n as u64)) as usize
    }
}
pub fn normalize_custom_text(text: &str) -> Result<String, CoreError> {
    if text.len() > 5 * 1024 * 1024 {
        return Err(CoreError::Invalid("custom text exceeds 5 MiB".into()));
    }
    let normalized = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ");
    if normalized.chars().any(forbidden_character) {
        return Err(CoreError::Invalid(
            "custom text contains terminal/control characters".into(),
        ));
    }
    let text: String = normalized.nfc().collect();
    let text = text.trim_matches([' ', '\n']).to_owned();
    if text.is_empty()
        || crate::graphemes(&text)
            .iter()
            .any(|g| g != "\n" && unicode_width::UnicodeWidthStr::width(g.as_str()) == 0)
    {
        return Err(CoreError::Invalid("text is empty".into()));
    }
    if unicode_segmentation::UnicodeSegmentation::graphemes(text.as_str(), true)
        .take(1_000_001)
        .count()
        > 1_000_000
    {
        return Err(CoreError::Invalid(
            "text exceeds one million graphemes".into(),
        ));
    }
    if text.split([' ', '\n']).any(|word| {
        unicode_segmentation::UnicodeSegmentation::graphemes(word, true)
            .take(257)
            .count()
            > 256
    }) {
        return Err(CoreError::Invalid(
            "a word exceeds 256 graphemes; split long tokens with spaces or newlines".into(),
        ));
    }
    Ok(text)
}
pub fn prepare_text(spec: &SessionSpec, custom: Option<&str>) -> Result<String, CoreError> {
    spec.validate()?;
    if matches!(spec.mode, TestMode::Text) {
        if let Some(custom) = custom {
            return normalize_custom_text(custom);
        }
        let corpus = text_list(spec.language);
        let mut rng = Rng::new(spec.seed);
        return normalize_custom_text(corpus[rng.pick(corpus.len())]);
    }
    let count = match spec.mode {
        TestMode::Words { count } => count as usize,
        TestMode::Time { seconds } => seconds as usize * 20 + 256,
        TestMode::Text => unreachable!(),
    };
    let words = word_list(spec.language);
    let mut rng = Rng::new(spec.seed);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut word = if spec.preset == Preset::Numbers
            || (spec.preset == Preset::Mixed && rng.pick(4) == 0)
        {
            format!("{}", rng.next() % 10000)
        } else {
            words[rng.pick(words.len())].to_owned()
        };
        if matches!(spec.preset, Preset::Punctuation | Preset::Mixed) {
            let marks = [".", ",", "!", "?", ":", ";"];
            if i % 3 == 2 {
                word.push_str(marks[rng.pick(marks.len())]);
            }
            if i % 7 == 0 {
                word = format!("({word})");
            }
        }
        out.push(word);
    }
    Ok(out.join(" "))
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHint {
    pub label: String,
    pub finger: String,
    pub row: u8,
    pub modifier: Option<String>,
}
pub fn keyboard_keys(layout: KeyboardLayout) -> Vec<KeyHint> {
    let rows = match layout {
        KeyboardLayout::Qwerty => ["qwertyuiop", "asdfghjkl;", "zxcvbnm,./"],
        KeyboardLayout::Jcuken => ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю."],
        KeyboardLayout::Azerty => ["azertyuiop", "qsdfghjklm", "wxcvbn,;:!"],
        KeyboardLayout::Qwertz => ["qwertzuiopü", "asdfghjklöä", "yxcvbnm,.-"],
    };
    let fingers = [
        "left pinky",
        "left ring",
        "left middle",
        "left index",
        "left index",
        "right index",
        "right index",
        "right middle",
        "right ring",
        "right pinky",
    ];
    let mut result = vec![];
    for (i, label) in "1234567890".chars().enumerate() {
        result.push(KeyHint {
            label: label.to_string(),
            finger: fingers[i].to_owned(),
            row: 0,
            modifier: (layout == KeyboardLayout::Azerty).then(|| "Shift".to_owned()),
        });
    }
    for (row, text) in rows.iter().enumerate() {
        for (i, label) in crate::graphemes(text).into_iter().enumerate() {
            result.push(KeyHint {
                label,
                finger: fingers[i.min(9)].to_owned(),
                row: row as u8 + 1,
                modifier: None,
            });
        }
    }
    let accents: &[(&str, u8, usize)] = match layout {
        KeyboardLayout::Jcuken => &[("ё", 0, 0)],
        KeyboardLayout::Azerty => &[
            ("é", 0, 1),
            ("è", 0, 6),
            ("ç", 0, 8),
            ("à", 0, 9),
            ("ù", 2, 9),
        ],
        KeyboardLayout::Qwertz => &[("ß", 0, 9)],
        KeyboardLayout::Qwerty => &[],
    };
    for (label, row, finger) in accents {
        result.push(KeyHint {
            label: (*label).to_owned(),
            finger: fingers[*finger].to_owned(),
            row: *row,
            modifier: None,
        });
    }
    result.push(KeyHint {
        label: "space".into(),
        finger: "thumb".into(),
        row: 4,
        modifier: None,
    });
    result
}

/// Teaching hint only: terminal events cannot identify physical keys.
pub fn key_hint_for(layout: KeyboardLayout, grapheme: &str) -> Option<KeyHint> {
    let keys = keyboard_keys(layout);
    if let Some(key) = keys
        .iter()
        .find(|k| k.label == grapheme || (k.label == "space" && grapheme == " "))
    {
        return Some(key.clone());
    }
    let lower = grapheme.to_lowercase();
    if let Some(key) = keys.iter().find(|k| k.label == lower) {
        let mut key = key.clone();
        key.modifier = Some("Shift".into());
        return Some(key);
    }
    let base = grapheme.nfd().next()?.to_lowercase().collect::<String>();
    if base != lower
        && let Some(key) = keys.iter().find(|k| k.label == base)
    {
        let mut key = key.clone();
        key.modifier = Some("compose (OS layout dependent)".into());
        return Some(key);
    }
    let (shifted, physical) = match layout {
        KeyboardLayout::Qwerty => ("!@#$%^&*():?", "1234567890;/"),
        KeyboardLayout::Qwertz => ("!\"§$%&/()=?", "1234567890ß"),
        KeyboardLayout::Jcuken => ("!\"№;%:?*()", "1234567890"),
        KeyboardLayout::Azerty => ("", ""),
    };
    let position = shifted.chars().position(|c| c.to_string() == grapheme)?;
    let label = physical.chars().nth(position)?.to_string();
    let mut key = keys.into_iter().find(|k| k.label == label)?;
    key.modifier = Some("Shift".into());
    Some(key)
}

pub(crate) fn forbidden_character(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'|'\u{200c}'|'\u{200d}'|'\u{200e}'|'\u{200f}'|'\u{2060}'|'\u{feff}'|'\u{00ad}')
}

pub fn text_list(language: Language) -> Vec<&'static str> {
    match language {
        Language::English => include_str!("../../../data/texts/en.txt"),
        Language::Russian => include_str!("../../../data/texts/ru.txt"),
        Language::French => include_str!("../../../data/texts/fr.txt"),
        Language::German => include_str!("../../../data/texts/de.txt"),
        Language::Spanish => include_str!("../../../data/texts/es.txt"),
    }
    .lines()
    .filter(|line| !line.trim().is_empty())
    .collect()
}
