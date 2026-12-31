use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use typing_ui::{Settings, toolkit::*};

fn palettes() -> Vec<Palette> {
    let mut out = Vec::new();
    for theme in ["dark", "light", "ocean"] {
        for invert in [false, true] {
            for monochrome in [false, true] {
                for high_contrast in [false, true] {
                    out.push(Palette::from_settings(&Settings {
                        theme: theme.into(),
                        invert,
                        monochrome,
                        high_contrast,
                        ..Settings::default()
                    }));
                }
            }
        }
    }
    out
}
#[test]
fn every_blank_scroll_margin_and_wide_continuation_keeps_surface() {
    for p in palettes() {
        let rect = Rect::new(0, 0, 40, 16);
        let mut buf = Buffer::empty(rect);
        buf.set_style(
            rect,
            Style::default()
                .bg(Color::Magenta)
                .add_modifier(Modifier::ITALIC),
        );
        let content = Node::column(
            "body",
            vec![
                Node::text("wide", "界🙂"),
                Node::new("blank", Kind::Spacer).height(Length::Cells(3)),
            ],
        )
        .width(Length::Fill(1));
        let root = content
            .scroll(0)
            .height(Length::Cells(6))
            .width(Length::Fill(1))
            .padding(2, 1)
            .surface(Role::Text)
            .bounded_center(20, 12);
        render(&root, rect, &mut buf, &p);
        for cell in &buf.content {
            assert_eq!(cell.bg, p.background.bg.unwrap());
            assert_ne!(cell.bg, Color::Reset);
            assert!(!cell.modifier.contains(Modifier::ITALIC));
        }
    }
}
#[test]
fn selected_surface_inherits_background_through_scroll_and_padding() {
    for p in palettes() {
        let rect = Rect::new(0, 0, 12, 5);
        let mut buf = Buffer::empty(rect);
        let root = Node::text("text", "界")
            .scroll(0)
            .padding(1, 1)
            .surface(Role::Selected);
        render(&root, rect, &mut buf, &p);
        for cell in &buf.content {
            assert_eq!(cell.bg, p.selected.bg.unwrap());
            assert_eq!(cell.modifier, p.selected.add_modifier);
        }
    }
}
#[test]
fn bounded_center_uses_wrapped_natural_height_and_exact_insets() {
    let root = Node::text("body", "abcdefghijklmnopqrstuvwxyz")
        .width(Length::Fill(1))
        .padding(2, 1)
        .bounded_center(12, 20);
    let rect = Rect::new(3, 4, 30, 20);
    let mut buf = Buffer::empty(rect);
    let positions = render(&root, rect, &mut buf, &palettes()[0]);
    let body = positions.iter().find(|p| p.id == "body").unwrap();
    assert_eq!(body.rect, Rect::new(14, 12, 8, 4));
    for w in 0..12 {
        for h in 0..8 {
            let r = Rect::new(0, 0, w, h);
            let mut b = Buffer::empty(r);
            let placements = render(&root, r, &mut b, &palettes()[0]);
            assert!(placements.iter().all(|p| p.clip.intersection(r) == p.clip));
        }
    }
}
#[test]
fn column_respects_cross_axis_sizing() {
    let root = Node::column(
        "column",
        vec![
            Node::text("content", "abc"),
            Node::text("fixed", "a").width(Length::Cells(7)),
            Node::text("percent", "a").width(Length::Percent(50)),
            Node::text("fill", "a").width(Length::Fill(1)).max_width(15),
        ],
    );
    let rect = Rect::new(0, 0, 20, 8);
    let mut buf = Buffer::empty(rect);
    let placements = render(&root, rect, &mut buf, &palettes()[0]);
    for (id, expected) in [("content", 3), ("fixed", 7), ("percent", 10), ("fill", 15)] {
        assert_eq!(
            placements.iter().find(|p| p.id == id).unwrap().rect.width,
            expected
        );
    }
}
fn luminance(c: Color) -> f64 {
    let Color::Rgb(r, g, b) = c else {
        panic!("explicit RGB required")
    };
    let linear = |v: u8| {
        let v = f64::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
#[test]
fn text_and_muted_have_readable_contrast_in_every_palette() {
    for p in palettes() {
        for style in [p.text, p.muted, p.accent, p.correct, p.error] {
            let a = luminance(style.fg.unwrap());
            let b = luminance(style.bg.unwrap());
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{style:?}");
        }
    }
}

#[test]
fn every_custom_painter_retains_background_and_render_clips_to_buffer() {
    use std::sync::Arc;
    use typing_ui::Mark;
    for p in palettes() {
        let prepared = Arc::new(PreparedViewport::new("界 é wrong gap", 18, false));
        let typing = Node::new(
            "typing",
            Kind::Typing {
                prepared,
                paint: Box::new(TypingPaint {
                    current_index: 4,
                    mark_start: 0,
                    marks: vec![Mark::Correct, Mark::Wrong, Mark::Skipped, Mark::Correct],
                    settings: Settings::default(),
                    tick: 0,
                }),
            },
        )
        .height(Length::Cells(3))
        .width(Length::Fill(1));
        let root = Node::column(
            "all",
            vec![
                Node::panel("panel", "Title", Node::text("text", "界")),
                Node::new("graph", Kind::Graph(vec![1., 2., 3.])),
                typing,
                Node::text("overlay", "é")
                    .anchor(Alignment::Center, Alignment::Center)
                    .height(Length::Cells(3)),
            ],
        )
        .width(Length::Fill(1));
        let rect = Rect::new(0, 0, 20, 18);
        let mut b = Buffer::empty(rect);
        render(&root, Rect::new(0, 0, 30, 25), &mut b, &p);
        assert!(b.content.iter().all(|c| c.bg == p.background.bg.unwrap()));
    }
}
#[test]
fn scrolled_focus_translates_placements_and_keeps_blank_row_style() {
    for p in palettes() {
        let root = Node::column(
            "list",
            (0..10)
                .map(|i| Node::text(format!("item{i}"), format!("row{i}")))
                .collect(),
        )
        .width(Length::Fill(1))
        .scroll_follow(0, "item9");
        let r = Rect::new(5, 7, 12, 3);
        let mut b = Buffer::empty(r);
        let placements = render(&root, r, &mut b, &p);
        assert_eq!(
            placements.iter().find(|x| x.id == "item9").unwrap().rect.y,
            9
        );
        assert_eq!(b[(5, 7)].symbol(), "r");
        assert!(b.content.iter().all(|c| c.bg == p.background.bg.unwrap()));
    }
}

#[test]
fn graph_uses_full_height_and_bottom_aligned_fractional_bars() {
    let p = palettes().remove(0);
    let mut b = Buffer::empty(Rect::new(0, 0, 3, 3));
    render(
        &Node::new("graph", Kind::Graph(vec![1., 0.5, 0.])),
        b.area,
        &mut b,
        &p,
    );
    assert_eq!(b[(0, 0)].symbol(), "█");
    assert_eq!(b[(0, 2)].symbol(), "█");
    assert_eq!(b[(1, 0)].symbol(), " ");
    assert_eq!(b[(1, 1)].symbol(), "▄");
    assert_eq!(b[(1, 2)].symbol(), "█");
    assert_eq!(b[(2, 2)].symbol(), " ");
    assert!(b.content.iter().all(|c| c.bg == p.background.bg.unwrap()));
    let mut one = Buffer::empty(Rect::new(0, 0, 3, 1));
    render(
        &Node::new("graph", Kind::Graph(vec![1., 0.5, 0.])),
        one.area,
        &mut one,
        &p,
    );
    assert_eq!(one[(0, 0)].symbol(), "█");
    assert_eq!(one[(2, 0)].symbol(), "▁");
}
