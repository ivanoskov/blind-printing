use typing_core::*;
fn engine(target: &str, final_space: bool) -> Engine {
    let spec = SessionSpec {
        mode: TestMode::Text,
        rules: SessionRules {
            require_final_space: final_space,
            ..Default::default()
        },
        ..Default::default()
    };
    Engine::new(spec, target.into()).unwrap()
}
fn text(engine: &mut Engine, text: &str, time: u64) {
    engine.apply(InputAction::Text(text.into()), time);
}
#[test]
fn corrections_retain_errors_without_farming_credit() {
    let mut e = engine("cat", true);
    text(&mut e, "x", 0);
    e.apply(InputAction::Backspace, 100_000);
    text(&mut e, "c", 200_000);
    for i in 0..5 {
        e.apply(InputAction::Backspace, 300_000 + i * 100_000);
        text(&mut e, "c", 350_000 + i * 100_000);
    }
    text(&mut e, "at ", 1_000_000);
    let r = e.result().unwrap();
    assert_eq!(r.metrics.correct, 4);
    assert_eq!(r.metrics.attempts, 10);
    assert_eq!(r.metrics.correct_attempts, 9);
    assert_eq!(r.metrics.accuracy, 90.0);
    assert_eq!(r.metrics.wpm, 48.0);
    assert_eq!(r.buckets.iter().map(|b| b.correct).sum::<u64>(), 4);
}
#[test]
fn word_local_corrections_never_reopen_closed_word() {
    let mut e = engine("a b", true);
    text(&mut e, "a ", 0);
    e.apply(InputAction::DeleteWord, 1);
    e.apply(InputAction::Backspace, 2);
    assert_eq!(e.cursor(), 2);
    text(&mut e, "b ", 1_000_000);
    assert_eq!(e.result().unwrap().metrics.correct, 4);
}
#[test]
fn no_backtracking_and_strict_override_default() {
    for strict in [false, true] {
        let mut e = engine("a", true);
        let mut spec = e.spec().clone();
        spec.rules.strict = strict;
        spec.rules.allow_corrections = strict;
        e = Engine::new(spec, "a".into()).unwrap();
        text(&mut e, "x", 0);
        e.apply(InputAction::Backspace, 1);
        text(&mut e, " ", 1_000_000);
        assert_eq!(e.result().unwrap().metrics.substitutions, 1);
    }
}
#[test]
fn omissions_and_extras_have_independent_display_positions() {
    let mut e = engine("cat dog", true);
    text(&mut e, "c dogg ", 1_000_000);
    let r = e.result().unwrap();
    assert_eq!(r.metrics.omissions, 2);
    assert_eq!(r.metrics.extras, 1);
    assert_eq!(r.metrics.correct, 6);
    assert_eq!(
        e.display_marks(),
        vec![
            CoreMark::Correct,
            CoreMark::Omitted,
            CoreMark::Omitted,
            CoreMark::Correct,
            CoreMark::Correct,
            CoreMark::Correct,
            CoreMark::Correct,
            CoreMark::Correct
        ]
    );
    assert_eq!(e.display_typed()[4], Some("d".into()));
}
#[test]
fn duplicate_separator_does_not_skip_words() {
    let mut e = engine("one two", true);
    text(&mut e, "one  ", 0);
    assert_eq!(e.cursor(), 4);
    text(&mut e, "two ", 1_000_000);
    assert_eq!(e.result().unwrap().metrics.extras, 1);
    assert_eq!(e.result().unwrap().metrics.omissions, 0);
}
#[test]
fn last_error_finishes_without_final_space() {
    let mut e = engine("cat", false);
    text(&mut e, "cax", 1_000_000);
    assert_eq!(e.phase(), Phase::Finished);
    assert_eq!(e.result().unwrap().metrics.substitutions, 1);
}
#[test]
fn split_accents_do_not_finish_early() {
    for target in ["é", "ñ", "ü", "ё"] {
        let decomposed =
            unicode_normalization::UnicodeNormalization::nfd(target).collect::<String>();
        let mut e = engine(target, false);
        let mut chars = decomposed.chars();
        text(&mut e, &chars.next().unwrap().to_string(), 0);
        assert_eq!(e.phase(), Phase::Running);
        for c in chars {
            text(&mut e, &c.to_string(), 500_000);
        }
        assert_eq!(e.phase(), Phase::Finished);
        assert_eq!(e.result().unwrap().metrics.correct, 1);
        assert_eq!(e.result().unwrap().metrics.attempts, 1);
        assert_eq!(e.result().unwrap().metrics.accuracy, 100.0);
    }
}
#[test]
fn deadline_rejects_equal_and_late_input_without_tick_dependency() {
    for at in [1_000_000, 2_000_000] {
        let spec = SessionSpec {
            mode: TestMode::Time { seconds: 1 },
            ..Default::default()
        };
        let mut e = Engine::new(spec, "abc def ghi".into()).unwrap();
        text(&mut e, "a", 0);
        text(&mut e, "b", at);
        let r = e.result().unwrap();
        assert_eq!(r.metrics.attempts, 1);
        assert_eq!(r.metrics.elapsed_us, 1_000_000);
        assert_eq!(r.metrics.correct, 1);
        assert!(!e.tick(at + 1).finished);
    }
}
#[test]
fn practice_pause_excludes_time_and_records_flag() {
    let mut e = engine("ab", true);
    text(&mut e, "a", 10);
    e.apply(InputAction::Pause, 1_000_010);
    text(&mut e, "b", 2_000_010);
    assert_eq!(e.current_word(), "a");
    e.apply(InputAction::Resume, 3_000_010);
    text(&mut e, "b ", 4_000_010);
    let r = e.result().unwrap();
    assert_eq!(r.metrics.elapsed_us, 2_000_000);
    assert_eq!(r.metrics.wall_elapsed_us, 4_000_000);
    assert!(r.integrity_flags.contains(&"paused".into()));
}
#[test]
fn timed_pause_is_rejected() {
    let spec = SessionSpec {
        mode: TestMode::Time { seconds: 1 },
        ..Default::default()
    };
    let mut e = Engine::new(spec, "a b c".into()).unwrap();
    text(&mut e, "a", 0);
    e.apply(InputAction::Pause, 500_000);
    e.tick(1_000_000);
    assert_eq!(e.phase(), Phase::Finished);
    assert!(
        e.result()
            .unwrap()
            .integrity_flags
            .contains(&"pause_rejected".into())
    );
}
#[test]
fn paste_and_controls_do_not_start_timer() {
    let mut e = engine("a", true);
    e.apply(InputAction::PasteRejected, 0);
    text(&mut e, "\u{1b}[31m", 1);
    assert_eq!(e.phase(), Phase::Ready);
    text(&mut e, "a ", 1_000_000);
    assert!(
        e.result()
            .unwrap()
            .integrity_flags
            .contains(&"paste_rejected".into())
    );
}
#[test]
fn custom_text_validation_and_newlines() {
    assert_eq!(normalize_custom_text("a\tb\r\nc").unwrap(), "a    b\nc");
    for input in ["\u{1b}", "a\u{202e}b", "\u{200b}", ""] {
        assert!(normalize_custom_text(input).is_err());
    }
    let mut e = engine("a\nb", false);
    text(&mut e, "a\nb", 1_000_000);
    assert_eq!(e.result().unwrap().metrics.correct, 3);
}
#[test]
fn deterministic_generation_exact_count_and_language_accents() {
    for lang in Language::ALL {
        let spec = SessionSpec {
            language: lang,
            mode: TestMode::Words { count: 25 },
            seed: 42,
            ..Default::default()
        };
        let a = prepare_text(&spec, None).unwrap();
        assert_eq!(a, prepare_text(&spec, None).unwrap());
        assert_eq!(a.split_whitespace().count(), 25);
        assert!(!a.is_empty());
    }
    assert!(word_list(Language::French).contains(&"été"));
    assert!(word_list(Language::German).contains(&"Straße"));
    assert!(word_list(Language::Spanish).contains(&"niño"));
    assert!(!word_list(Language::Russian).contains(&"ё"));
}
#[test]
fn strict_course_unlocks_only_after_all_exercises() {
    let lessons = courses(Language::Russian, KeyboardLayout::Jcuken);
    let lesson = &lessons[0];
    let mut progress = LessonProgress::default();
    assert!(!progress.is_unlocked(&lessons[1]));
    for exercise in &lesson.exercises {
        let spec = SessionSpec {
            mode: TestMode::Text,
            language: Language::Russian,
            layout: KeyboardLayout::Jcuken,
            lesson: Some(lesson.id.clone()),
            rules: SessionRules {
                strict: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut e = Engine::new(spec, exercise.text.clone()).unwrap();
        text(&mut e, &format!("{} ", exercise.text), 1_000_000);
        assert!(progress.complete(lesson, exercise, e.result().unwrap()));
    }
    assert!(progress.is_unlocked(&lessons[1]));
}
#[test]
fn adaptive_guarantees_goal_localized_pool_and_confusion() {
    for language in Language::ALL {
        let book = SkillBook::default();
        let plan = book.adaptive_plan(language, KeyboardLayout::Qwerty, 7);
        assert!(
            graphemes(&plan.text)
                .iter()
                .filter(|g| *g == &plan.target)
                .count()
                >= 25
        );
        assert!(!plan.pool.is_empty());
        assert_eq!(plan.confidence, 0.0);
        assert_eq!(
            plan,
            book.adaptive_plan(language, KeyboardLayout::Qwerty, 7)
        );
    }
    let mut book = SkillBook::default();
    book.keys.insert(
        "en:qwerty:e".into(),
        KeySkill {
            opportunities: 100,
            correct: 1,
            ..Default::default()
        },
    );
    book.pairs.insert("en:qwerty:e>i".into(), 80);
    let plan = book.adaptive_plan(Language::English, KeyboardLayout::Qwerty, 3);
    assert_eq!(plan.target, "e");
    assert!(plan.explanation.contains("e → i"));
    assert!(plan.text.contains("eie"));
}
#[test]
fn replay_tick_completes_and_is_byte_identical() {
    let replay = Replay {
        version: 1,
        spec: SessionSpec {
            mode: TestMode::Time { seconds: 1 },
            ..Default::default()
        },
        target: "one two three".into(),
        events: vec![
            TimedAction {
                at_us: 0,
                action: InputAction::Text("o".into()),
            },
            TimedAction {
                at_us: 1_000_000,
                action: InputAction::Tick,
            },
        ],
    };
    assert_eq!(
        serde_json::to_string(&replay.run().unwrap()).unwrap(),
        serde_json::to_string(&replay.run().unwrap()).unwrap()
    );
}
proptest::proptest! {#[test]fn arbitrary_input_stays_in_bounds(actions in proptest::collection::vec("[a-zéñ ]{0,5}",0..100)){let mut e=engine("café niño text",true);let mut cursor=0;for (i,action) in actions.iter().enumerate(){text(&mut e,action,i as u64*1000);let m=e.metrics(i as u64*1000);proptest::prop_assert!(m.correct<=14);proptest::prop_assert!(m.correct_attempts<=m.attempts);proptest::prop_assert!(m.accuracy>=0.0&&m.accuracy<=100.0);proptest::prop_assert!(e.cursor()>=cursor);cursor=e.cursor();}}}

#[test]
fn viewport_window_matches_full_marks() {
    let mut e = engine("cat dog", true);
    text(&mut e, "c dog", 0);
    assert_eq!(e.display_marks_range(3, 4), e.display_marks()[3..7]);
    assert_eq!(e.display_typed_range(3, 4), e.display_typed()[3..7]);
    assert!(e.display_marks_range(999, usize::MAX).is_empty());
}
#[test]
fn bundled_acceptance_replays_complete() {
    for fixture in [
        include_str!("../../../data/replays/correction.json"),
        include_str!("../../../data/replays/split-accent.json"),
        include_str!("../../../data/replays/omission-extra.json"),
        include_str!("../../../data/replays/deadline.json"),
        include_str!("../../../data/replays/practice-pause.json"),
        include_str!("../../../data/replays/strict.json"),
    ] {
        let replay: Replay = serde_json::from_str(fixture).unwrap();
        assert!(replay.run().unwrap().completed);
    }
}

#[test]
fn adaptive_unlocks_from_persisted_mastery_and_never_uses_locked_keys() {
    let mut book = SkillBook::default();
    let first = book.adaptive_plan(Language::English, KeyboardLayout::Qwerty, 1);
    assert_eq!(first.pool.len(), 2);
    assert!(!first.locked.is_empty());
    for g in graphemes(&first.text).iter().filter(|g| g.as_str() != " ") {
        assert!(first.pool.contains(g));
    }
    for key in &first.pool {
        book.keys.insert(
            format!("en:qwerty:{key}"),
            KeySkill {
                opportunities: 25,
                correct: 25,
                ..Default::default()
            },
        );
    }
    let book: SkillBook = serde_json::from_str(&serde_json::to_string(&book).unwrap()).unwrap();
    let next = book.adaptive_plan(Language::English, KeyboardLayout::Qwerty, 1);
    assert_eq!(next.pool.len(), 4);
    assert!(next.locked.len() < first.locked.len());
    assert_eq!(next.mastered.len(), 2);
    let other = book.adaptive_plan(Language::Russian, KeyboardLayout::Jcuken, 1);
    assert_eq!(other.pool.len(), 2);
    assert!(other.mastered.is_empty());
}
#[test]
fn courses_offer_real_words_when_letters_allow_and_label_drills() {
    for language in Language::ALL {
        let layout = if language == Language::Russian {
            KeyboardLayout::Jcuken
        } else {
            KeyboardLayout::Qwerty
        };
        let lessons = courses(language, layout);
        let dictionary = word_list(language);
        assert!(
            !dictionary.contains(
                &lessons[0].exercises[2]
                    .text
                    .split_whitespace()
                    .next()
                    .unwrap()
            )
        );
        assert!(lessons.iter().any(|l| {
            l.exercises[2]
                .text
                .split_whitespace()
                .all(|w| dictionary.contains(&w))
        }));
    }
}
#[test]
fn strict_wrong_attempt_cannot_earn_lesson_mastery() {
    let lesson = courses(Language::English, KeyboardLayout::Qwerty).remove(0);
    let exercise = &lesson.exercises[0];
    let spec = SessionSpec {
        mode: TestMode::Text,
        lesson: Some(lesson.id.clone()),
        rules: SessionRules {
            strict: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut e = Engine::new(spec, exercise.text.clone()).unwrap();
    text(&mut e, "x", 0);
    e.apply(InputAction::Backspace, 1);
    let rest: String = exercise.text.chars().skip(1).collect();
    text(&mut e, &format!("{rest} "), 1_000_000);
    assert_eq!(e.result().unwrap().metrics.substitutions, 1);
    assert!(!LessonProgress::default().complete(&lesson, exercise, e.result().unwrap()));
}
#[test]
fn numeric_and_direct_accent_keys_have_teaching_hints() {
    for layout in KeyboardLayout::ALL {
        let hints = keyboard_keys(layout);
        for digit in 0..10 {
            assert!(hints.iter().any(|k| k.label == digit.to_string()));
        }
    }
    assert!(
        keyboard_keys(KeyboardLayout::Azerty)
            .iter()
            .any(|k| k.label == "é")
    );
}

#[test]
fn correct_retyping_does_not_farm_adaptive_mastery() {
    let mut e = engine("f", true);
    for i in 0..30 {
        text(&mut e, "f", i * 100_000);
        e.apply(InputAction::Backspace, i * 100_000 + 10);
    }
    text(&mut e, "f ", 4_000_000);
    let mut book = SkillBook::default();
    book.observe(e.result().unwrap());
    assert_eq!(book.keys["en:qwerty:f"].opportunities, 1);
    assert_eq!(book.keys["en:qwerty:f"].correct, 1);
    assert!(
        book.adaptive_plan(Language::English, KeyboardLayout::Qwerty, 1)
            .mastered
            .is_empty()
    );
}
#[test]
fn corrected_error_is_one_failed_learning_opportunity() {
    let mut e = engine("f", true);
    text(&mut e, "x", 0);
    e.apply(InputAction::Backspace, 1);
    text(&mut e, "f ", 1_000_000);
    let mut book = SkillBook::default();
    book.observe(e.result().unwrap());
    assert_eq!(book.keys["en:qwerty:f"].opportunities, 1);
    assert_eq!(book.keys["en:qwerty:f"].correct, 0);
    assert_eq!(book.pairs["en:qwerty:f>x"], 1);
}
#[test]
fn standalone_invisible_input_does_not_start_but_combining_suffix_works() {
    let mut e = engine("é", false);
    text(&mut e, "\u{0301}", 0);
    assert_eq!(e.phase(), Phase::Ready);
    text(&mut e, "e", 10);
    text(&mut e, "\u{0301}", 500_000);
    assert_eq!(e.phase(), Phase::Finished);
    assert!(normalize_custom_text("a\u{200e}b").is_err());
}
#[test]
fn maximum_duration_text_fits_import_limit_with_extreme_human_capacity() {
    for language in Language::ALL {
        let spec = SessionSpec {
            mode: TestMode::Time { seconds: 3600 },
            language,
            seed: 42,
            ..Default::default()
        };
        let text = prepare_text(&spec, None).unwrap();
        assert!(text.split_whitespace().count() >= 72_000);
        assert!(text.len() < 5 * 1024 * 1024);
        Engine::new(spec, text).unwrap();
    }
}

#[test]
fn timed_test_never_finishes_before_clock_even_if_artificial_target_exhausted() {
    let spec = SessionSpec {
        mode: TestMode::Time { seconds: 1 },
        ..Default::default()
    };
    let mut e = Engine::new(spec, "a".into()).unwrap();
    text(&mut e, "a ", 0);
    assert_eq!(e.phase(), Phase::Running);
    text(&mut e, "z", 500_000);
    assert_eq!(e.phase(), Phase::Running);
    e.tick(1_000_000);
    assert_eq!(e.result().unwrap().metrics.elapsed_us, 1_000_000);
    assert!(
        e.result()
            .unwrap()
            .integrity_flags
            .contains(&"target_exhausted".into())
    );
}

#[test]
fn extras_do_not_poison_next_words_skill_position() {
    let mut e = engine("a b", true);
    text(&mut e, "axx b ", 1_000_000);
    let mut book = SkillBook::default();
    book.observe(e.result().unwrap());
    assert_eq!(book.keys["en:qwerty:b"].opportunities, 1);
    assert_eq!(book.keys["en:qwerty:b"].correct, 1);
}
#[test]
fn partial_timed_lesson_does_not_earn_mastery() {
    let lesson = courses(Language::English, KeyboardLayout::Qwerty).remove(0);
    let exercise = &lesson.exercises[0];
    let spec = SessionSpec {
        mode: TestMode::Time { seconds: 1 },
        lesson: Some(lesson.id.clone()),
        rules: SessionRules {
            strict: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut e = Engine::new(spec, exercise.text.clone()).unwrap();
    text(
        &mut e,
        &exercise.text.chars().next().unwrap().to_string(),
        0,
    );
    e.tick(1_000_000);
    assert!(!LessonProgress::default().complete(&lesson, exercise, e.result().unwrap()));
}
#[test]
fn huge_tokens_and_overshoot_are_bounded() {
    assert!(normalize_custom_text(&"a".repeat(257)).is_err());
    let mut e = engine("a", true);
    text(&mut e, &"a".repeat(1000), 0);
    assert_eq!(e.phase(), Phase::Aborted);
    assert!(e.current_word().len() <= 257);
    assert!(
        e.result()
            .unwrap()
            .integrity_flags
            .contains(&"input_limit".into())
    );
}

#[test]
fn unfinished_accent_prefix_settles_at_grace_without_key() {
    let mut e = engine("é", false);
    text(&mut e, "e", 0);
    assert_eq!(e.next_deadline_us(), Some(750_000));
    e.tick(749_999);
    assert_eq!(e.phase(), Phase::Running);
    e.tick(1_000_000);
    assert_eq!(e.phase(), Phase::Finished);
    assert_eq!(e.result().unwrap().metrics.substitutions, 1);
    assert_eq!(e.result().unwrap().metrics.elapsed_us, 750_000);
    text(&mut e, "\u{0301}", 1_000_001);
    assert_eq!(e.result().unwrap().metrics.correct, 0);
}
#[test]
fn composition_before_grace_is_correct_and_pause_preserves_grace() {
    let mut e = engine("é", false);
    text(&mut e, "e", 0);
    e.apply(InputAction::Pause, 100_000);
    assert_eq!(e.next_deadline_us(), None);
    e.apply(InputAction::Resume, 2_100_000);
    assert_eq!(e.next_deadline_us(), Some(2_750_000));
    text(&mut e, "\u{0301}", 2_500_000);
    assert_eq!(e.result().unwrap().metrics.correct, 1);
    assert_eq!(e.result().unwrap().metrics.elapsed_us, 500_000);
}

#[test]
fn ready_text_corpora_are_offline_varied_and_seeded() {
    for language in Language::ALL {
        let corpus = text_list(language);
        assert!(corpus.len() >= 10);
        assert!(
            corpus
                .iter()
                .all(|paragraph| paragraph.chars().count() > 80)
        );
        let outputs = (1..50)
            .map(|seed| {
                let spec = SessionSpec {
                    mode: TestMode::Text,
                    language,
                    seed,
                    ..Default::default()
                };
                let a = prepare_text(&spec, None).unwrap();
                assert_eq!(a, prepare_text(&spec, None).unwrap());
                a
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert!(outputs.len() >= 5);
        let custom = SessionSpec {
            mode: TestMode::Text,
            language,
            ..Default::default()
        };
        assert_eq!(
            prepare_text(&custom, Some("explicit text")).unwrap(),
            "explicit text"
        );
    }
}
#[test]
fn transport_integrity_flags_are_replayable_and_bounded() {
    let replay = Replay {
        version: 1,
        spec: SessionSpec {
            mode: TestMode::Text,
            ..Default::default()
        },
        target: "a".into(),
        events: vec![
            TimedAction {
                at_us: 0,
                action: InputAction::Flag("input_backlog".into()),
            },
            TimedAction {
                at_us: 10,
                action: InputAction::Text("a ".into()),
            },
        ],
    };
    assert!(
        replay
            .run()
            .unwrap()
            .integrity_flags
            .contains(&"input_backlog".into())
    );
    let mut e = engine("a", true);
    e.mark_integrity("bad\u{1b}");
    text(&mut e, "a ", 1);
    assert!(
        e.result()
            .unwrap()
            .integrity_flags
            .contains(&"invalid_integrity_flag".into())
    );
}

#[test]
fn any_invalid_transport_flag_prevents_skill_learning() {
    for flag in [
        "input_backlog",
        "input_overflow",
        "truncated",
        "target_exhausted",
    ] {
        let mut e = engine("f", true);
        e.apply(InputAction::Flag(flag.into()), 0);
        text(&mut e, "f ", 1_000_000);
        let mut book = SkillBook::default();
        book.observe(e.result().unwrap());
        assert!(book.keys.is_empty());
    }
    let mut e = engine("f", true);
    e.mark_integrity("paused");
    text(&mut e, "f ", 1_000_000);
    let mut book = SkillBook::default();
    book.observe(e.result().unwrap());
    assert_eq!(book.keys["en:qwerty:f"].opportunities, 1);
}

#[test]
fn perfect_paused_strict_lessons_unlock_but_invalid_input_does_not() {
    let lessons = courses(Language::English, KeyboardLayout::Qwerty);
    let lesson = &lessons[0];
    let mut progress = LessonProgress::default();
    for exercise in &lesson.exercises {
        let spec = SessionSpec {
            mode: TestMode::Text,
            lesson: Some(lesson.id.clone()),
            rules: SessionRules {
                strict: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut e = Engine::new(spec.clone(), exercise.text.clone()).unwrap();
        let target = graphemes(&exercise.text);
        text(&mut e, &target[0], 0);
        e.apply(InputAction::Pause, 100_000);
        e.apply(InputAction::Resume, 500_000);
        text(&mut e, &format!("{} ", target[1..].concat()), 1_000_000);
        let result = e.result().unwrap();
        assert_eq!(result.integrity_flags, vec!["paused"]);
        assert!(progress.complete(lesson, exercise, result));
        for flag in ["paste_rejected", "input_backlog"] {
            let mut invalid = result.clone();
            invalid.integrity_flags.push(flag.into());
            assert!(!LessonProgress::default().complete(lesson, exercise, &invalid));
        }
    }
    assert!(progress.is_unlocked(&lessons[1]));
}
