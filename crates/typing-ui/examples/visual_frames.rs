//! Export the real styled Ratatui cells for independent visual QA.
use ratatui::{
    Terminal,
    backend::{Backend, TestBackend},
};
use serde_json::json;
use std::{error::Error, fs, path::PathBuf};
use typing_ui::{AppModel, LessonView, Mark, ResultView, Screen, SessionView, Ui};

fn fixture(language: &str) -> AppModel {
    let mut m = AppModel {
        profile: "Ada".into(),
        profiles: vec!["Ada".into(), "Лена".into()],
        save_status: "Saved".into(),
        ..AppModel::default()
    };
    m.settings.ui_language = language.into();
    m.settings.content_language = language.into();
    m.settings.layout = if language == "ru" { "jcuken" } else { "qwerty" }.into();
    let sentence = if language == "ru" {
        "Код — это ответственность, а не просто текст на экране. "
    } else {
        "Code readability is more important than writing speed. "
    };
    let current_index = 23;
    let prefix: String = sentence.chars().take(current_index).collect();
    let current_word = prefix.rsplit(' ').next().unwrap_or("").to_owned();
    let expected = sentence.chars().nth(current_index).unwrap().to_string();
    let layout = if language == "ru" {
        typing_core::KeyboardLayout::Jcuken
    } else {
        typing_core::KeyboardLayout::Qwerty
    };
    let hint = typing_core::key_hint_for(layout, &expected).unwrap();
    m.session = Some(SessionView {
        target: sentence.repeat(400),
        target_id: 44,
        current_index,
        marks: (0..32)
            .map(|i| {
                if i == 10 {
                    Mark::Wrong
                } else if i == 13 {
                    Mark::Skipped
                } else if i < current_index {
                    Mark::Correct
                } else {
                    Mark::Pending
                }
            })
            .collect(),
        typed: current_word.clone(),
        current_word,
        extras: "x".into(),
        elapsed_secs: 17.4,
        wall_elapsed_secs: 17.4,
        remaining_secs: Some(42.6),
        correct_wpm: 52.3,
        raw_wpm: 56.0,
        accuracy: 94.4,
        errors: 2,
        key_hint: hint.label,
        finger_hint: hint.finger,
        ..SessionView::default()
    });
    m.result = Some(ResultView {
        id: "qa-result".into(),
        category: format!("{language}/{}/time60/edit/space", m.settings.layout),
        language: language.into(),
        layout: m.settings.layout.clone(),
        timestamp: "2026-10-09 12:34:56 UTC".into(),
        correct_wpm: 52.3,
        raw_wpm: 56.0,
        cpm: 261.5,
        accuracy: 94.4,
        substitutions: 2,
        extras: 1,
        omissions: 3,
        duration_secs: 60.0,
        wall_duration_secs: 60.0,
        samples: (0..60)
            .map(|i| {
                if i % 11 == 0 {
                    0.0
                } else {
                    35.0 + (i % 17) as f64 * 1.8
                }
            })
            .collect(),
        valid: true,
    });
    m.lessons = (0..14)
        .map(|i| LessonView {
            id: format!("lesson-{i}"),
            title: ["Home row", "Index fingers", "Middle fingers", "Upper row"][i % 4].into(),
            keys: if language == "ru" {
                "Ф Ы В А"
            } else {
                "F J D K"
            }
            .into(),
            completed: if i < 2 { 3 } else { 0 },
            total: 3,
            unlocked: i < 3,
            exercises: vec!["Keys".into(), "Pairs".into(), "Words".into()],
        })
        .collect();
    m
}
fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "/tmp/typing-visual-qa/cells".into()),
    );
    fs::create_dir_all(&out)?;
    let sizes = [(30, 8), (80, 24), (120, 40), (160, 50), (240, 70)];
    for language in ["en", "ru"] {
        for variant in [
            "dark",
            "light",
            "ocean",
            "invert",
            "monochrome",
            "contrast",
            "tape",
            "focus-input",
        ] {
            for (w, h) in sizes {
                for screen in [
                    Screen::Home,
                    Screen::Training,
                    Screen::Results,
                    Screen::Settings,
                    Screen::Lessons,
                ] {
                    let mut m = fixture(language);
                    match variant {
                        "light" | "ocean" => m.settings.theme = variant.into(),
                        "invert" => m.settings.invert = true,
                        "monochrome" => m.settings.monochrome = true,
                        "contrast" => m.settings.high_contrast = true,
                        "focus-input" => {
                            m.settings.focus = true;
                            m.settings.separate_input = true;
                        }
                        "tape" => {
                            m.settings.tape = true;
                            m.settings.tape_offset = 37.5;
                        }
                        _ => {}
                    }
                    let mut ui = Ui::default();
                    ui.set_screen(screen);
                    let mut terminal = Terminal::new(TestBackend::new(w, h))?;
                    terminal.draw(|f| ui.render(f, &m))?;
                    let cursor = terminal.backend_mut().get_cursor_position()?;
                    let buffer = terminal.backend().buffer();
                    let cells: Vec<_> = buffer.content.iter().map(|c| json!({"s":c.symbol(),"fg":format!("{:?}",c.fg),"bg":format!("{:?}",c.bg),"m":format!("{:?}",c.modifier)})).collect();
                    let doc = json!({"screen":format!("{screen:?}"),"variant":variant,"language":language,"width":w,"height":h,"cursor":{"x":cursor.x,"y":cursor.y,"visible":terminal.backend().cursor_visible()},"layout":ui.dump_layout(w,h,&m),"cells":cells});
                    let name = format!("{screen:?}-{language}-{variant}-{w}x{h}.json");
                    fs::write(out.join(name), serde_json::to_vec(&doc)?)?;
                }
            }
        }
    }
    println!("Exported 400 styled Ratatui buffers to {}", out.display());
    Ok(())
}
