use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub id: String,
    pub title: String,
    pub keys: Vec<String>,
    pub prerequisites: Vec<String>,
    pub exercises: Vec<Exercise>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exercise {
    pub id: String,
    pub title: String,
    pub text: String,
}
pub fn courses(language: Language, layout: KeyboardLayout) -> Vec<Lesson> {
    let groups = match layout {
        KeyboardLayout::Qwerty => vec![
            "fj", "dk", "sl", "a;", "gh", "ru", "ei", "wo", "qp", "ty", "vn", "cm", "x,", "z.",
        ],
        KeyboardLayout::Jcuken => vec![
            "ао", "вл", "ыд", "фж", "пр", "кг", "уш", "цщ", "йз", "ен", "ми", "ст", "чь", "яб",
            "юэ", "хъ",
        ],
        KeyboardLayout::Azerty => vec![
            "fj", "dk", "sl", "qm", "gh", "ru", "ei", "zo", "ap", "ty", "vn", "cb", "x,", "w;",
        ],
        KeyboardLayout::Qwertz => vec![
            "fj", "dk", "sl", "aö", "gh", "ru", "ei", "wo", "qp", "tz", "vn", "cm", "x,", "y.",
            "üä",
        ],
    };
    let title_prefix = match language {
        Language::English => "Lesson",
        Language::Russian => "Урок",
        Language::French => "Leçon",
        Language::German => "Lektion",
        Language::Spanish => "Lección",
    };
    let mut lessons = vec![];
    let mut available = vec![];
    for (i, group) in groups.iter().enumerate() {
        let keys = graphemes(group);
        available.extend(keys.clone());
        let id = format!("{}-{}-{}", language.code(), layout.code(), i + 1);
        let mut exercises = vec![];
        for exercise in 0..3 {
            let pool = if exercise == 0 { &keys } else { &available };
            let mut rng = crate::content::Rng::new((i * 17 + exercise + 1) as u64);
            let mut text = (0..25)
                .map(|n| {
                    let mut word = String::new();
                    for j in 0..4 {
                        let k = if exercise == 2 && j == 0 {
                            &keys[n % keys.len()]
                        } else {
                            &pool[rng.pick(pool.len())]
                        };
                        word.push_str(k);
                    }
                    word
                })
                .collect::<Vec<_>>()
                .join(" ");
            let real_words = word_list(language)
                .into_iter()
                .filter(|w| graphemes(w).iter().all(|g| available.contains(g)))
                .collect::<Vec<_>>();
            let stage = if exercise == 2 && !real_words.is_empty() {
                text = (0..25)
                    .map(|_| real_words[rng.pick(real_words.len())])
                    .collect::<Vec<_>>()
                    .join(" ");
                match language {
                    Language::English => "Words",
                    Language::Russian => "Слова",
                    Language::French => "Mots",
                    Language::German => "Wörter",
                    Language::Spanish => "Palabras",
                }
            } else {
                match language {
                    Language::English => "Key drills",
                    Language::Russian => "Упражнение букв",
                    Language::French => "Exercices de touches",
                    Language::German => "Tastenübung",
                    Language::Spanish => "Ejercicios de teclas",
                }
            };
            exercises.push(Exercise {
                id: format!("{id}-{}", exercise + 1),
                title: format!("{stage} · {} / {}", group.to_uppercase(), exercise + 1),
                text,
            });
        }
        let prerequisites = lessons
            .last()
            .map(|l: &Lesson| vec![l.id.clone()])
            .unwrap_or_default();
        lessons.push(Lesson {
            id,
            title: format!("{title_prefix} {} · {}", i + 1, group.to_uppercase()),
            keys,
            prerequisites,
            exercises,
        });
    }
    lessons
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonProgress {
    pub completed: BTreeSet<String>,
}
impl LessonProgress {
    pub fn is_unlocked(&self, lesson: &Lesson) -> bool {
        lesson
            .prerequisites
            .iter()
            .all(|id| self.completed.contains(id))
    }
    pub fn complete(
        &mut self,
        lesson: &Lesson,
        exercise: &Exercise,
        result: &SessionResult,
    ) -> bool {
        if !self.is_unlocked(lesson)
            || !result.completed
            || !result.spec.rules.strict
            || result.spec.mode != TestMode::Text
            || result.metrics.completion < 1.0
            || result.spec.lesson.as_deref() != Some(lesson.id.as_str())
            || result.target != exercise.text
            || result.metrics.accuracy < 95.0
            || result.metrics.omissions > 0
            || result.metrics.substitutions > 0
            || result.metrics.extras > 0
            || result.integrity_flags.iter().any(|flag| flag != "paused")
        {
            return false;
        }
        self.completed.insert(exercise.id.clone());
        if lesson
            .exercises
            .iter()
            .all(|e| self.completed.contains(&e.id))
        {
            self.completed.insert(lesson.id.clone());
        }
        true
    }
    pub fn fraction(&self, lessons: &[Lesson]) -> f64 {
        let total = lessons.iter().map(|l| l.exercises.len()).sum::<usize>();
        if total == 0 {
            return 0.0;
        }
        lessons
            .iter()
            .flat_map(|l| &l.exercises)
            .filter(|e| self.completed.contains(&e.id))
            .count() as f64
            / total as f64
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySkill {
    pub opportunities: u64,
    pub correct: u64,
    pub latency_total_us: u64,
    pub latency_samples: u64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBook {
    pub keys: BTreeMap<String, KeySkill>,
    pub pairs: BTreeMap<String, u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdaptivePlan {
    pub target: String,
    pub explanation: String,
    pub text: String,
    pub observations: u64,
    pub confidence: f64,
    pub goal: u32,
    pub mastered: Vec<String>,
    pub locked: Vec<String>,
    pub pool: Vec<String>,
}
impl SkillBook {
    pub fn observe(&mut self, result: &SessionResult) {
        if !result.completed || result.integrity_flags.iter().any(|f| f != "paused") {
            return;
        }
        // One opportunity per expected position. Repeated correct retyping does not farm mastery;
        // any failed attempt at that position remains an error even after correction.
        let mut unique = BTreeMap::<usize, KeyObservation>::new();
        for obs in &result.observations {
            if obs.expected.is_empty() || obs.expected == " " || obs.expected == "\n" {
                continue;
            }
            unique
                .entry(obs.position)
                .and_modify(|previous| {
                    if !obs.correct {
                        *previous = obs.clone();
                    }
                })
                .or_insert_with(|| obs.clone());
        }
        for obs in unique.values() {
            if obs.expected.is_empty() || obs.expected == " " || obs.expected == "\n" {
                continue;
            }
            let key = format!(
                "{}:{}:{}",
                result.spec.language.code(),
                result.spec.layout.code(),
                obs.expected
            );
            let skill = self.keys.entry(key.clone()).or_default();
            skill.opportunities += 1;
            skill.correct += u64::from(obs.correct);
            if obs.correct {
                if let Some(latency) = obs.interval_us.filter(|n| *n > 0 && *n <= 2_000_000) {
                    skill.latency_total_us += latency;
                    skill.latency_samples += 1;
                }
            } else if let Some(actual) = &obs.actual {
                *self.pairs.entry(format!("{key}>{actual}")).or_default() += 1;
            }
        }
    }
    pub fn adaptive_plan(
        &self,
        language: Language,
        layout: KeyboardLayout,
        seed: u64,
    ) -> AdaptivePlan {
        let words = word_list(language);
        let prefix = format!("{}:{}:", language.code(), layout.code());
        let alphabet: BTreeSet<String> = words
            .iter()
            .flat_map(|w| graphemes(w))
            .filter(|g| g.chars().all(char::is_alphabetic))
            .collect();
        let mut order = vec![];
        for key in courses(language, layout).into_iter().flat_map(|l| l.keys) {
            if alphabet.contains(&key) && !order.contains(&key) {
                order.push(key);
            }
        }
        // When the chosen layout has another script, use the content's own alphabet.
        for key in &alphabet {
            if !order.contains(key) {
                order.push(key.clone());
            }
        }
        let skill_for = |letter: &str| {
            self.keys
                .get(&format!("{prefix}{letter}"))
                .cloned()
                .unwrap_or_default()
        };
        let is_mastered = |letter: &str| {
            let skill = skill_for(letter);
            skill.opportunities >= 25
                && skill.correct.min(skill.opportunities) as f64 / skill.opportunities as f64
                    >= 0.95
        };
        let mut unlocked = 2.min(order.len());
        while unlocked < order.len() && order[..unlocked].iter().all(|g| is_mastered(g)) {
            unlocked = (unlocked + 2).min(order.len());
        }
        let mut pool: BTreeSet<String> = order[..unlocked].iter().cloned().collect();
        // Previously observed keys remain available after imported/prior unrestricted practice.
        pool.extend(
            order
                .iter()
                .filter(|g| skill_for(g).opportunities > 0)
                .cloned(),
        );
        let mut rng = crate::content::Rng::new(seed);
        let explore = rng.pick(5) == 0;
        let mut candidates = pool
            .iter()
            .map(|letter| {
                let skill = skill_for(letter);
                let error = (skill.opportunities - skill.correct.min(skill.opportunities) + 1)
                    as f64
                    / (skill.opportunities + 5) as f64;
                let latency = if skill.latency_samples > 0 {
                    skill.latency_total_us as f64 / skill.latency_samples as f64 / 1_000_000.0
                } else {
                    0.0
                };
                let score = if explore {
                    1.0 / (1.0 + skill.opportunities as f64)
                } else {
                    error + latency.min(2.0) * 0.15 + 1.0 / (skill.opportunities + 10) as f64
                };
                (letter.clone(), skill, score)
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        let pick = if candidates.iter().all(|(_, s, _)| s.opportunities == 0) {
            rng.pick(candidates.len())
        } else {
            0
        };
        let (target, skill, _) = candidates[pick].clone();
        let confusion = self
            .pairs
            .iter()
            .filter(|(p, _)| p.starts_with(&format!("{prefix}{target}>")))
            .max_by_key(|(_, count)| *count)
            .map(|(p, _)| p.rsplit('>').next().unwrap_or("").to_owned())
            .filter(|p| alphabet.contains(p));
        if let Some(pair) = &confusion {
            pool.insert(pair.clone());
        }
        let pool: Vec<_> = pool.into_iter().collect();
        let locked = order
            .iter()
            .filter(|g| !pool.contains(g))
            .cloned()
            .collect::<Vec<_>>();
        let eligible: Vec<_> = words
            .iter()
            .filter(|w| w.contains(&target) && graphemes(w).iter().all(|g| pool.contains(g)))
            .collect();
        let mut selected = vec![];
        let mut occurrences = 0;
        while occurrences < 25 {
            let word = if eligible.is_empty() {
                format!("{target}{}{target}", pool[rng.pick(pool.len())])
            } else {
                (*eligible[rng.pick(eligible.len())]).to_string()
            };
            occurrences += graphemes(&word).iter().filter(|g| *g == &target).count();
            selected.push(word);
            if selected.len() % 3 == 0 {
                if let Some(pair) = &confusion {
                    selected.push(format!("{target}{pair}{target}"));
                    occurrences += 2;
                } else {
                    let review = (0..3)
                        .map(|_| pool[rng.pick(pool.len())].as_str())
                        .collect::<String>();
                    occurrences += graphemes(&review).iter().filter(|g| *g == &target).count();
                    selected.push(review);
                }
            }
        }
        let confidence = (skill.opportunities as f64 / 25.0).min(1.0);
        let reason = match language {
            Language::English => {
                "Unlock two keys after 25 observations at 95%; drills if no words fit"
            }
            Language::Russian => {
                "Открываем две буквы после 25 наблюдений с 95%; упражнения, если слов нет"
            }
            Language::French => {
                "Deux touches après 25 observations à 95%; exercices sans mots adaptés"
            }
            Language::German => "Zwei Tasten nach 25 Beobachtungen mit 95%; sonst Tastenübungen",
            Language::Spanish => {
                "Dos teclas tras 25 observaciones al 95%; ejercicios si no hay palabras"
            }
        };
        let mastered = order.iter().filter(|l| is_mastered(l)).cloned().collect();
        AdaptivePlan {
            target: target.clone(),
            explanation: format!(
                "{reason}. {target}: n={}, {:.0}%; {} / {}{}",
                skill.opportunities,
                if skill.opportunities == 0 {
                    0.0
                } else {
                    100.0 * skill.correct.min(skill.opportunities) as f64
                        / skill.opportunities as f64
                },
                pool.len(),
                order.len(),
                confusion.map_or(String::new(), |p| format!("; {target} → {p}"))
            ),
            text: selected.join(" "),
            observations: skill.opportunities,
            confidence,
            goal: 25,
            mastered,
            locked,
            pool,
        }
    }
}
