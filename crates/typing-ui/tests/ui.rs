use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use proptest::prelude::*;
use ratatui::{buffer::Buffer, layout::Rect};
use typing_ui::toolkit::*;
use typing_ui::*;
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn model() -> AppModel {
    AppModel {
        profile: "Ada".into(),
        profiles: vec!["Ada".into(), "Лена".into()],
        session: Some(SessionView {
            target: "été über mañana привет hello world".into(),
            target_id: 17,
            current_index: 8,
            marks: vec![
                Mark::Correct,
                Mark::Correct,
                Mark::Correct,
                Mark::Correct,
                Mark::Wrong,
                Mark::Correct,
                Mark::Skipped,
                Mark::Correct,
            ],
            current_word: "üxer".into(),
            extras: "xx".into(),
            key_hint: "é".into(),
            accuracy: 94.4,
            correct_wpm: 52.3,
            raw_wpm: 56.0,
            ..SessionView::default()
        }),
        result: Some(ResultView {
            id: "1".into(),
            category: "words25".into(),
            language: "fr".into(),
            layout: "azerty".into(),
            correct_wpm: 52.3,
            raw_wpm: 56.0,
            cpm: 261.5,
            accuracy: 94.4,
            substitutions: 2,
            extras: 1,
            omissions: 3,
            duration_secs: 30.0,
            samples: vec![10.0, 20.0, 45.0, 52.0],
            valid: true,
            ..ResultView::default()
        }),
        lessons: (0..12)
            .map(|i| LessonView {
                id: format!("lesson-{i}"),
                title: format!("Group {i}"),
                keys: "F J U É Ü".into(),
                completed: i % 3,
                total: 3,
                unlocked: i < 3,
                exercises: vec!["Keys".into(), "Pairs".into(), "Words".into()],
            })
            .collect(),
        adaptive: AdaptiveView {
            target: "é".into(),
            total: 25,
            available: "e é a r".into(),
            locked: "w q".into(),
            mastered: "f j".into(),
            confidence: 0.4,
            explanation: "25 target opportunities".into(),
            ..AdaptiveView::default()
        },
        ..AppModel::default()
    }
}
#[test]
fn all_settings_operable_and_persistent_actions() {
    let mut ui = Ui::default();
    let mut m = model();
    ui.set_screen(Screen::Settings);
    for i in 0..18 {
        let before = m.settings.clone();
        let actions = ui.handle(key(KeyCode::Right), &m);
        assert!(matches!(&actions[0], UiAction::SettingsChanged(_)));
        if let UiAction::SettingsChanged(s) = &actions[0] {
            assert_ne!(*s, before, "setting {i}");
            m.settings = s.clone();
        }
        ui.handle(key(KeyCode::Down), &m);
    }
    assert_eq!(m.settings.tape_offset, 50.5);
}
#[test]
fn menu_end_and_wrapped_selection_are_visible() {
    let mut ui = Ui::default();
    let mut m = model();
    for lang in ["en", "ru", "fr", "de", "es"] {
        m.settings.ui_language = lang.into();
        ui.set_screen(Screen::Home);
        ui.handle(key(KeyCode::End), &m);
        let picture = ui.snapshot(30, 8, &m);
        assert!(
            picture.contains(match lang {
                "ru" => "Выход",
                "fr" => "Quitter",
                "de" => "Beenden",
                "es" => "Salir",
                _ => "Quit",
            }),
            "{picture}"
        );
        ui.set_screen(Screen::Tests);
        ui.handle(key(KeyCode::End), &m);
        let picture = ui.snapshot(30, 8, &m);
        assert!(
            picture.contains(match lang {
                "ru" => "Смешанный",
                "fr" => "Mixte",
                "de" => "Gemischt",
                "es" => "Mixto",
                _ => "Mixed",
            }),
            "{picture}"
        );
    }
}
#[test]
fn custom_paste_f2_start_failure_and_modal_capture() {
    let mut ui = Ui::default();
    let m = model();
    ui.set_screen(Screen::Custom);
    ui.paste("été\nпривет");
    let actions = ui.handle(key(KeyCode::F(2)), &m);
    assert!(matches!(&actions[0],UiAction::Start(r) if r.text.as_deref()==Some("été\nпривет")));
    assert_eq!(ui.screen(), Screen::Training);
    assert!(matches!(ui.paste("cheat")[0], UiAction::RejectedPaste));
    ui.start_failed();
    assert_eq!(ui.screen(), Screen::Custom);
    ui.set_screen(Screen::Profiles);
    ui.handle(key(KeyCode::Char('n')), &m);
    for c in "Ada".chars() {
        ui.handle(key(KeyCode::Char(c)), &m);
    }
    assert!(ui.handle(key(KeyCode::Enter), &m).is_empty());
    assert!(ui.snapshot(80, 24, &m).contains("Name already exists"));
    ui.handle(key(KeyCode::Esc), &m);
    assert_eq!(ui.screen(), Screen::Profiles);
}
#[test]
fn training_routes_text_commands_and_release() {
    let mut ui = Ui::default();
    let mut m = model();
    ui.show_training();
    assert!(matches!(
        ui.handle(key(KeyCode::Char('é')), &m)[0],
        UiAction::Text(_)
    ));
    assert!(matches!(
        ui.handle(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL), &m)[0],
        UiAction::DeleteWord
    ));
    assert!(matches!(
        ui.handle(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL), &m)[0],
        UiAction::Pause
    ));
    m.session.as_mut().unwrap().paused = true;
    assert!(matches!(
        ui.handle(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL), &m)[0],
        UiAction::Resume
    ));
    let mut release = key(KeyCode::Char('x'));
    release.kind = KeyEventKind::Release;
    assert!(ui.handle(release, &m).is_empty());
}
#[test]
fn snapshot_matrix() {
    let m = model();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    for (w, h) in [(120, 40), (80, 24), (50, 16), (30, 8)] {
        for lang in ["en", "ru", "fr"] {
            for screen in [
                Screen::Home,
                Screen::Settings,
                Screen::Training,
                Screen::Results,
                Screen::Lessons,
                Screen::Adaptive,
            ] {
                let mut ui = Ui::default();
                let mut m = m.clone();
                m.settings.ui_language = lang.into();
                ui.set_screen(screen);
                let actual = ui.snapshot(w, h, &m);
                let file = dir.join(format!("{screen:?}-{lang}-{w}x{h}.txt"));
                if std::env::var_os("UPDATE_UI_SNAPSHOTS").is_some() {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(&file, &actual).unwrap();
                }
                let expected = std::fs::read_to_string(&file).expect("checked-in UI snapshot");
                assert_eq!(actual, expected, "{}", file.display());
            }
        }
    }
}
#[test]
fn viewport_cache_large_tape_and_missing_marks() {
    let text = "a ".repeat(50_000);
    let mut cache = ViewportCache::default();
    let first = cache.prepare(&text, 9, 80, true);
    assert!(first.cursor(80_000).column > 65_535);
    for _ in 0..100 {
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &cache.prepare(&text, 9, 80, true)
        ));
    }
    assert_eq!(cache.rebuilds, 1);
    let view = SessionView {
        target_id: 9,
        current_index: 80_000,
        marks_start: 79_998,
        marks: vec![Mark::Wrong, Mark::Skipped],
        ..SessionView::default()
    };
    let paint = TypingPaint::visible(
        &view,
        &first,
        &Settings {
            tape: true,
            ..Settings::default()
        },
        0,
        8,
    );
    let node = Node::new(
        "viewport",
        Kind::Typing {
            prepared: first,
            paint: Box::new(paint),
        },
    );
    let area = Rect::new(0, 0, 80, 8);
    let mut buf = Buffer::empty(area);
    let p = Palette::from_settings(&Settings::default());
    render(&node, area, &mut buf, &p);
    assert_eq!(buf[(38, 0)].fg, p.error.fg.unwrap());
    assert_ne!(buf[(0, 0)].fg, p.correct.fg.unwrap());
}
#[test]
fn end_slot_wrap_and_composed_width() {
    let map = grapheme_map("abcd", 4, false);
    assert_eq!(
        map[4],
        CellPosition {
            row: 1,
            column: 0,
            width: 1
        }
    );
    let map = grapheme_map("e\u{301}界a", 3, false);
    assert_eq!(map.len(), 4);
    assert_eq!(map[1].column, 1);
    assert_eq!(map[1].width, 2);
    assert_eq!(map[2].row, 1);
    let map = grapheme_map("a\n", 4, false);
    assert_eq!(map.last().unwrap().row, 1);
}
#[test]
fn wrapped_row_measurement_and_scroll_clip() {
    let row = Node::row(
        "row",
        vec![
            Node::text("a", "abcdefghij").width(Length::Fill(1)),
            Node::text("b", "klmnopqrst").width(Length::Fill(1)),
        ],
    );
    assert_eq!(row.measure(10).1, 2);
    let child = Node::column(
        "list",
        (0..10)
            .map(|i| Node::text(format!("item{i}"), format!("line{i}")))
            .collect(),
    );
    let root = child.scroll(7);
    let area = Rect::new(0, 0, 10, 3);
    let mut buf = Buffer::empty(area);
    let placements = render(
        &root,
        area,
        &mut buf,
        &Palette::from_settings(&Settings::default()),
    );
    assert!(placements.iter().all(|p| p.id != "item0"));
    assert_eq!(buf[(0, 0)].symbol(), "l");
    assert!(placements.iter().find(|p| p.id == "item7").unwrap().rect.y == 0);
}
#[test]
fn cursor_blink_uses_milliseconds() {
    let prepared = std::sync::Arc::new(PreparedViewport::new("a", 5, false));
    let s = Settings {
        animation: "fast".into(),
        cursor: "underline".into(),
        ..Settings::default()
    };
    let area = Rect::new(0, 0, 5, 2);
    let p = Palette::from_settings(&s);
    let mut styles = Vec::new();
    for tick in [0, 349, 350, 700] {
        let paint = TypingPaint::visible(&SessionView::default(), &prepared, &s, tick, 2);
        let node = Node::new(
            "v",
            Kind::Typing {
                prepared: prepared.clone(),
                paint: Box::new(paint),
            },
        );
        let mut b = Buffer::empty(area);
        render(&node, area, &mut b, &p);
        styles.push(b[(0, 0)].modifier);
    }
    assert_eq!(styles[0], styles[1]);
    assert_ne!(styles[0], styles[2]);
    assert_eq!(styles[0], styles[3]);
}
proptest! {
 #[test] fn allocation_never_overflows(weights in prop::collection::vec(1u16..100,1..30),available in 0u16..2000){let s:Vec<_>=weights.iter().map(|w|Sizing{length:Length::Fill(*w),..Sizing::default()}).collect();let result=allocate(&s,&vec![0;s.len()],available);prop_assert_eq!(result.iter().map(|n|u32::from(*n)).sum::<u32>(),u32::from(available));prop_assert_eq!(&result,&allocate(&s,&vec![0;s.len()],available));}
 #[test] fn resize_map_monotonic(text in "[a-zéü ]{0,1000}",width in 1u16..120){let map=grapheme_map(&text,width,false);for pair in map.windows(2){prop_assert!(pair[0].row<pair[1].row||(pair[0].row==pair[1].row&&pair[0].column<=pair[1].column));}prop_assert!(map.iter().all(|p|p.column<u32::from(width)));}
}

#[test]
fn intrinsic_cache_and_modal_focus_restore() {
    let text = Node::text("label", "long long long");
    assert_eq!(text.measurement_cache_entries(), 0);
    let size = text.measure(5);
    assert_eq!(text.measure(5), size);
    assert_eq!(text.measurement_cache_entries(), 1);
    let text = text.width(Length::Cells(3));
    assert_eq!(text.measurement_cache_entries(), 0);
    assert_eq!(text.measure(20).0, 3);
    let mut focus = FocusRing::default();
    focus.set_nodes(vec!["a".into(), "b".into()]);
    focus.advance(false);
    assert_eq!(focus.current(), Some("b"));
    focus.push_scope(vec!["modal".into()]);
    focus.advance(false);
    assert_eq!(focus.current(), Some("modal"));
    focus.pop_scope();
    assert_eq!(focus.current(), Some("b"));
}
#[test]
fn small_training_keeps_target_visible_and_native_bar_position() {
    let mut ui = Ui::default();
    let mut m = model();
    ui.show_training();
    for lang in ["en", "ru", "fr", "de", "es"] {
        m.settings.ui_language = lang.into();
        let text = ui.snapshot(30, 8, &m);
        assert!(text.contains("été über"), "{text}");
    }
    m.settings.ui_language = "en".into();
    let backend = ratatui::backend::TestBackend::new(80, 24);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| ui.render(f, &m)).unwrap();
    let pos = terminal.get_cursor_position().unwrap();
    let viewport = layout_rect(&ui.dump_layout(80, 24, &m), "typing-viewport");
    assert_eq!(pos.x, viewport.x + 8);
    assert_eq!(pos.y, viewport.y);
}

#[test]
fn page_scroll_reaches_results_help_adaptive_and_details() {
    let mut ui = Ui::default();
    let mut m = model();
    for (screen, needle) in [
        (Screen::Results, "Accuracy"),
        (Screen::Help, "rankings"),
        (Screen::Adaptive, "Confidence"),
    ] {
        ui.set_screen(screen);
        let mut found = ui.snapshot(30, 8, &m).contains(needle);
        for _ in 0..20 {
            ui.handle(key(KeyCode::PageDown), &m);
            found |= ui.snapshot(30, 8, &m).contains(needle);
        }
        assert!(found, "{screen:?}: {needle}");
    }
    m.history = vec![m.result.clone().unwrap()];
    ui.set_screen(Screen::History);
    ui.handle(key(KeyCode::Enter), &m);
    let mut found = false;
    for _ in 0..20 {
        found |= ui.snapshot(30, 8, &m).contains("Accuracy");
        ui.handle(key(KeyCode::PageDown), &m);
    }
    assert!(found, "modal details must scroll");
}

#[test]
fn percent_measured_once_and_fill_largest_remainder() {
    let node = Node::panel(
        "p",
        "dialog",
        Node::text("body", "abcdefghijklmnopqrstuvwx"),
    )
    .width(Length::Percent(90));
    assert_eq!(node.measure(30).0, 27);
    let sizes = [
        Sizing {
            length: Length::Fill(1),
            ..Sizing::default()
        },
        Sizing {
            length: Length::Fill(2),
            ..Sizing::default()
        },
    ];
    assert_eq!(allocate(&sizes, &[0, 0], 4), vec![1, 3]);
}

#[test]
fn ui_language_controls_fingers_lessons_and_adaptive_independently() {
    let mut m = model();
    m.settings.content_language = "fr".into();
    m.settings.layout = "azerty".into();
    m.lessons[0].title = "Leçon 1 · F J".into();
    m.lessons[0].exercises = vec!["Exercices de touches · 1".into()];
    m.adaptive.explanation =
        "Deux touches après 25 observations à 95%; exercices sans mots adaptés\n é/a 12/25".into();
    for (lang, finger, shift, thumb, lesson, reason) in [
        (
            "en",
            "left index",
            "Shift",
            "thumb",
            "Lesson 1",
            "Unlock two keys",
        ),
        (
            "ru",
            "Левый указательный",
            "Верхний регистр",
            "Большой палец",
            "Урок 1",
            "Открываем две буквы",
        ),
        (
            "fr",
            "Index gauche",
            "Majuscule",
            "Pouce",
            "Leçon 1",
            "Deux touches",
        ),
        (
            "de",
            "Linker Zeigefinger",
            "Umschalt",
            "Daumen",
            "Lektion 1",
            "Zwei Tasten",
        ),
        (
            "es",
            "Índice izquierdo",
            "Mayúsculas",
            "Pulgar",
            "Lección 1",
            "Dos teclas",
        ),
    ] {
        let mut ui = Ui::default();
        m.settings.ui_language = lang.into();
        m.session.as_mut().unwrap().finger_hint = "left index + Shift".into();
        ui.show_training();
        let text = ui.snapshot(120, 40, &m);
        assert!(
            text.contains(&format!("{finger} + {shift}")),
            "{lang}: {text}"
        );
        m.session.as_mut().unwrap().finger_hint = "thumb".into();
        assert!(ui.snapshot(120, 40, &m).contains(thumb));
        ui.set_screen(Screen::Lessons);
        let text = ui.snapshot(120, 40, &m);
        assert!(text.contains(lesson), "{lang}: {text}");
        ui.handle(key(KeyCode::Enter), &m);
        let text = ui.snapshot(120, 40, &m);
        assert!(text.contains(lesson), "exercise header {lang}: {text}");
        if lang == "ru" {
            assert!(!text.contains("Leçon") && !text.contains("Exercices"));
        }
        ui.set_screen(Screen::Adaptive);
        let text = ui.snapshot(120, 40, &m);
        assert!(
            text.contains(reason) && text.contains("é/a 12/25"),
            "{lang}: {text}"
        );
        if lang == "ru" {
            assert!(!text.contains("Deux touches") && !text.contains("left index"));
        }
    }
}

fn layout_rect(dump: &str, id: &str) -> Rect {
    let line = dump
        .lines()
        .find(|line| line.starts_with(&format!("{id}: ")))
        .unwrap_or_else(|| panic!("missing {id}: {dump}"));
    let values: Vec<u16> = line
        .split_whitespace()
        .skip(1)
        .take(4)
        .map(|field| field.split_once('=').unwrap().1.parse().unwrap())
        .collect();
    Rect::new(values[0], values[1], values[2], values[3])
}

#[test]
fn spacious_screens_are_centered_bounded_and_training_is_compact() {
    let mut m = model();
    m.session.as_mut().unwrap().target = "readable words ".repeat(10000);
    for (width, height) in [(80, 24), (100, 36), (160, 50), (240, 70)] {
        for screen in [
            Screen::Home,
            Screen::Tests,
            Screen::Training,
            Screen::Results,
            Screen::Settings,
            Screen::Profiles,
            Screen::History,
            Screen::Records,
            Screen::Lessons,
            Screen::Adaptive,
            Screen::Custom,
            Screen::Help,
        ] {
            let mut ui = Ui::default();
            ui.set_screen(screen);
            let dump = ui.dump_layout(width, height, &m);
            let shell = layout_rect(&dump, "app-shell");
            assert!(
                shell.width <= 96 && shell.height <= 40,
                "{screen:?}: {dump}"
            );
            assert!(
                shell.x.abs_diff((width - shell.width) / 2) <= 1
                    && shell.y.abs_diff((height - shell.height) / 2) <= 1,
                "{screen:?}: {dump}"
            );
            if screen == Screen::Training {
                let viewport = layout_rect(&dump, "typing-viewport");
                assert!((3..=5).contains(&viewport.height), "{dump}");
                let keyboard = layout_rect(&dump, "keyboard");
                assert!(keyboard.y >= viewport.bottom(), "{dump}");
                assert!(
                    keyboard.bottom() <= shell.bottom() && keyboard.right() <= shell.right(),
                    "{dump}"
                );
                let space = layout_rect(&dump, "key-4-space");
                let finger = layout_rect(&dump, "finger-name");
                assert!(
                    space.height > 0
                        && finger.height > 0
                        && space.bottom() <= keyboard.bottom()
                        && finger.bottom() <= keyboard.bottom(),
                    "{dump}"
                );
                let key = layout_rect(&dump, "key-2-a");
                assert_eq!(
                    key.height,
                    if width >= 100 && height >= 36 { 3 } else { 1 },
                    "{dump}"
                );
            }
            if screen == Screen::Results {
                let chart = layout_rect(&dump, "result-chart");
                let actions = layout_rect(&dump, "result-actions");
                assert!(
                    actions.y >= chart.bottom() && actions.y - chart.bottom() <= 2,
                    "{dump}"
                );
            }
        }
    }
}

#[test]
fn compact_training_keeps_keyboard_with_long_input_and_pause() {
    let mut m = model();
    m.save_status = "Saved".into();
    m.settings.separate_input = true;
    let v = m.session.as_mut().unwrap();
    v.current_word = "é".repeat(256);
    v.extras = "x".repeat(128);
    v.paused = true;
    v.finger_hint = "left index + Shift".into();
    for lang in ["en", "ru", "fr", "de", "es"] {
        m.settings.ui_language = lang.into();
        for (w, h) in [(80, 24), (100, 36)] {
            let mut ui = Ui::default();
            ui.show_training();
            let dump = ui.dump_layout(w, h, &m);
            for id in [
                "key-4-space",
                "finger-name",
                "pause-status",
                "footer",
                "current-word",
            ] {
                assert!(layout_rect(&dump, id).height > 0, "{lang}: {dump}");
            }
        }
    }
}

#[test]
fn wrapped_history_and_records_follow_last_selection() {
    let mut m = model();
    m.history = (0..8)
        .map(|i| {
            let mut r = m.result.clone().unwrap();
            r.timestamp = format!("RECORD-{i}");
            r.category = "language/layout/duration/strict/final-space".into();
            r
        })
        .collect();
    m.records = m.history.clone();
    for screen in [Screen::History, Screen::Records] {
        let mut ui = Ui::default();
        ui.set_screen(screen);
        ui.handle(key(KeyCode::End), &m);
        let dump = ui.dump_layout(30, 8, &m);
        assert!(layout_rect(&dump, "history-items-7").height > 0, "{dump}");
        assert!(ui.snapshot(30, 8, &m).contains("RECORD-7"));
    }
}

#[test]
fn tiny_focus_lessons_and_result_prioritize_visible_content() {
    let mut m = model();
    m.settings.ui_language = "ru".into();
    m.settings.focus = true;
    m.settings.separate_input = true;
    m.session.as_mut().unwrap().target = "target words ".repeat(2000);
    let mut ui = Ui::default();
    ui.show_training();
    let dump = ui.dump_layout(30, 8, &m);
    assert!(layout_rect(&dump, "typing-viewport").height <= 5);
    assert!(layout_rect(&dump, "current-word").height > 0);
    ui.set_screen(Screen::Lessons);
    let text = ui.snapshot(30, 8, &m);
    assert!(text.contains("Урок 1"), "{text}");
    ui.set_screen(Screen::Results);
    let text = ui.snapshot(30, 8, &m);
    assert!(text.contains("52.3") && text.contains("94.40"), "{text}");
    let dump = ui.dump_layout(80, 24, &m);
    assert_eq!(layout_rect(&dump, "result-chart").height, 5, "{dump}");
    assert_eq!(layout_rect(&dump, "speed-graph").height, 3, "{dump}");
}
