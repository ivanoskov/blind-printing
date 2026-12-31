//! Small cell-based toolkit. Geometry is independent of product screens.
use crate::{Mark, SessionView, Settings};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use std::{cell::RefCell, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default)]
pub enum Length {
    Cells(u16),
    #[default]
    Content,
    Fill(u16),
    Percent(u8),
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Sizing {
    pub length: Length,
    pub min: u16,
    pub max: Option<u16>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Text,
    Muted,
    Accent,
    Correct,
    Error,
    Selected,
}
#[derive(Clone, Copy, Debug, Default)]
pub enum Alignment {
    Start,
    #[default]
    Center,
    End,
}
#[derive(Clone, Debug)]
pub enum Kind {
    Text(String),
    Row(Vec<Node>),
    Column(Vec<Node>),
    Grid {
        children: Vec<Node>,
        min_column: u16,
    },
    Panel {
        title: String,
        child: Box<Node>,
    },
    Overlay(Vec<Node>),
    Anchor {
        child: Box<Node>,
        horizontal: Alignment,
        vertical: Alignment,
    },
    Padding {
        child: Box<Node>,
        horizontal: u16,
        vertical: u16,
    },
    Surface {
        child: Box<Node>,
        role: Role,
    },
    Bounded {
        child: Box<Node>,
        max_width: u16,
        max_height: u16,
    },
    Scroll {
        child: Box<Node>,
        offset: u16,
        focus: Option<String>,
    },
    Typing {
        prepared: Arc<PreparedViewport>,
        paint: Box<TypingPaint>,
    },
    Graph(Vec<f64>),
    Spacer,
}
#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    pub width: Sizing,
    pub height: Sizing,
    pub role: Role,
    pub gap: u16,
    measured: RefCell<Vec<(u16, (u16, u16))>>,
}
impl Node {
    pub fn new(id: impl Into<String>, kind: Kind) -> Self {
        Self {
            id: id.into(),
            kind,
            width: Sizing::default(),
            height: Sizing::default(),
            role: Role::Text,
            gap: 0,
            measured: RefCell::new(Vec::new()),
        }
    }
    pub fn text(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(id, Kind::Text(text.into()))
    }
    pub fn row(id: impl Into<String>, children: Vec<Node>) -> Self {
        Self::new(id, Kind::Row(children))
    }
    pub fn column(id: impl Into<String>, children: Vec<Node>) -> Self {
        Self::new(id, Kind::Column(children))
    }
    pub fn panel(id: impl Into<String>, title: impl Into<String>, child: Node) -> Self {
        Self::new(
            id,
            Kind::Panel {
                title: title.into(),
                child: Box::new(child),
            },
        )
    }
    pub fn width(mut self, length: Length) -> Self {
        self.invalidate_measurement();
        self.width.length = length;
        self
    }
    pub fn height(mut self, length: Length) -> Self {
        self.invalidate_measurement();
        self.height.length = length;
        self
    }
    pub fn min_width(mut self, min: u16) -> Self {
        self.invalidate_measurement();
        self.width.min = min;
        self
    }
    pub fn max_width(mut self, max: u16) -> Self {
        self.invalidate_measurement();
        self.width.max = Some(max);
        self
    }
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
    pub fn gap(mut self, gap: u16) -> Self {
        self.invalidate_measurement();
        self.gap = gap;
        self
    }
    pub fn scroll(self, offset: u16) -> Self {
        Self::new(
            format!("{}-scroll", self.id),
            Kind::Scroll {
                child: Box::new(self),
                offset,
                focus: None,
            },
        )
        .height(Length::Fill(1))
    }
    pub fn scroll_follow(self, offset: u16, focus: impl Into<String>) -> Self {
        Self::new(
            format!("{}-scroll", self.id),
            Kind::Scroll {
                child: Box::new(self),
                offset,
                focus: Some(focus.into()),
            },
        )
        .height(Length::Fill(1))
    }
    pub fn anchor(self, horizontal: Alignment, vertical: Alignment) -> Self {
        Self::new(
            format!("{}-anchor", self.id),
            Kind::Anchor {
                child: Box::new(self),
                horizontal,
                vertical,
            },
        )
        .width(Length::Fill(1))
        .height(Length::Fill(1))
    }
    /// Adds symmetric insets; small allocations clamp them safely.
    pub fn padding(self, horizontal: u16, vertical: u16) -> Self {
        Self::new(
            format!("{}-padding", self.id),
            Kind::Padding {
                child: Box::new(self),
                horizontal,
                vertical,
            },
        )
    }
    /// Paints a complete surface, including blank cells, with inherited background.
    pub fn surface(self, role: Role) -> Self {
        Self::new(
            format!("{}-surface", self.id),
            Kind::Surface {
                child: Box::new(self),
                role,
            },
        )
    }
    /// Centers bounded width and intrinsic height inside the available rectangle.
    pub fn bounded_center(self, max_width: u16, max_height: u16) -> Self {
        Self::new(
            format!("{}-bounded", self.id),
            Kind::Bounded {
                child: Box::new(self),
                max_width,
                max_height,
            },
        )
        .width(Length::Fill(1))
        .height(Length::Fill(1))
    }
    /// Retained intrinsic results. Invalidate after direct geometry edits.
    pub fn invalidate_measurement(&self) {
        self.measured.borrow_mut().clear();
    }
    pub fn measurement_cache_entries(&self) -> usize {
        self.measured.borrow().len()
    }
    pub fn measure(&self, available_width: u16) -> (u16, u16) {
        if let Some((_, size)) = self
            .measured
            .borrow()
            .iter()
            .find(|(w, _)| *w == available_width)
        {
            return *size;
        }
        let constraint_width = available_width;
        let available_width = match self.width.length {
            Length::Cells(n) => n.min(available_width),
            Length::Percent(p) => {
                ((u32::from(available_width) * u32::from(p.min(100))) / 100) as u16
            }
            _ => available_width,
        }
        .min(self.width.max.unwrap_or(u16::MAX));
        let natural = match &self.kind {
            Kind::Text(text) => {
                let lines = wrap(text, available_width.max(1));
                (
                    lines.iter().map(|s| width(s)).max().unwrap_or(0),
                    to_u16(lines.len()),
                )
            }
            Kind::Row(children) => {
                let sizes: Vec<_> = children.iter().map(|n| n.width).collect();
                let intrinsic: Vec<_> = children
                    .iter()
                    .map(|n| n.measure(available_width).0)
                    .collect();
                let allocations = allocate(
                    &sizes,
                    &intrinsic,
                    available_width.saturating_sub(gaps(children.len(), self.gap)),
                );
                let height = children
                    .iter()
                    .zip(&allocations)
                    .map(|(n, w)| n.measure(*w).1)
                    .max()
                    .unwrap_or(0);
                (
                    allocations
                        .iter()
                        .fold(0u16, |a, b| a.saturating_add(*b))
                        .saturating_add(gaps(children.len(), self.gap)),
                    height,
                )
            }
            Kind::Column(children) | Kind::Overlay(children) => {
                let sizes: Vec<_> = children
                    .iter()
                    .map(|n| n.measure(available_width))
                    .collect();
                let h = if matches!(&self.kind, Kind::Overlay(_)) {
                    sizes.iter().map(|s| s.1).max().unwrap_or(0)
                } else {
                    sizes
                        .iter()
                        .fold(0u16, |a, b| a.saturating_add(b.1))
                        .saturating_add(gaps(children.len(), self.gap))
                };
                (sizes.iter().map(|s| s.0).max().unwrap_or(0), h)
            }
            Kind::Grid {
                children,
                min_column,
            } => {
                let count = (available_width.saturating_add(self.gap)
                    / (min_column.saturating_add(self.gap)).max(1))
                .max(1);
                let cw = available_width / count;
                let mut heights = Vec::new();
                for chunk in children.chunks(usize::from(count)) {
                    heights.push(chunk.iter().map(|n| n.measure(cw).1).max().unwrap_or(0));
                }
                (
                    available_width,
                    heights
                        .iter()
                        .fold(0u16, |a, b| a.saturating_add(*b))
                        .saturating_add(gaps(heights.len(), self.gap)),
                )
            }
            Kind::Panel { child, title } => {
                let (w, h) = child.measure(available_width.saturating_sub(2));
                (w.max(width(title)).saturating_add(2), h.saturating_add(2))
            }
            Kind::Padding {
                child,
                horizontal,
                vertical,
            } => {
                let inset = horizontal.saturating_mul(2);
                let (w, h) = child.measure(available_width.saturating_sub(inset));
                (
                    w.saturating_add(inset),
                    h.saturating_add(vertical.saturating_mul(2)),
                )
            }
            Kind::Bounded {
                child,
                max_width,
                max_height,
            } => {
                let w = available_width.min(*max_width);
                (w, child.measure(w).1.min(*max_height))
            }
            Kind::Surface { child, .. }
            | Kind::Anchor { child, .. }
            | Kind::Scroll { child, .. } => child.measure(available_width),
            Kind::Typing { prepared, .. } => (
                available_width,
                to_u16(
                    prepared
                        .glyphs
                        .last()
                        .map_or(1, |g| g.position.row as usize + 1),
                )
                .max(1),
            ),
            Kind::Graph(_) => (available_width, 4),
            Kind::Spacer => (0, 0),
        };
        let result = (
            measure_size(self.width, natural.0, constraint_width),
            measure_size(self.height, natural.1, u16::MAX),
        );
        let mut cached = self.measured.borrow_mut();
        if cached.len() >= 8 {
            cached.remove(0);
        }
        cached.push((constraint_width, result));
        result
    }
}
fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}
fn width(s: &str) -> u16 {
    to_u16(UnicodeWidthStr::width(s))
}
fn gaps(n: usize, gap: u16) -> u16 {
    to_u16(n.saturating_sub(1)).saturating_mul(gap)
}
fn measure_size(s: Sizing, natural: u16, available: u16) -> u16 {
    let n = match s.length {
        Length::Cells(n) => n,
        Length::Percent(p) => ((u32::from(available) * u32::from(p.min(100))) / 100) as u16,
        _ => natural,
    };
    n.max(s.min).min(s.max.unwrap_or(u16::MAX))
}

/// Allocates integer cells deterministically. Every cell goes to at most one child.
pub fn allocate(sizes: &[Sizing], intrinsic: &[u16], available: u16) -> Vec<u16> {
    let mut out = Vec::with_capacity(sizes.len());
    for (s, n) in sizes.iter().zip(intrinsic) {
        out.push(match s.length {
            Length::Fill(_) => s.min,
            _ => measure_size(*s, *n, available),
        });
    }
    let mut total: u32 = out.iter().map(|n| u32::from(*n)).sum();
    // In impossible small layouts clip allocations, rather than overflowing coordinates.
    if total > u32::from(available) {
        let mut remaining = available;
        for n in &mut out {
            *n = (*n).min(remaining);
            remaining -= *n;
        }
        return out;
    }
    while total < u32::from(available) {
        let eligible: Vec<usize> = sizes
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                matches!(s.length,Length::Fill(w) if w>0) && out[*i] < s.max.unwrap_or(u16::MAX)
            })
            .map(|(i, _)| i)
            .collect();
        if eligible.is_empty() {
            break;
        }
        let weights: u32 = eligible
            .iter()
            .map(|i| {
                if let Length::Fill(w) = sizes[*i].length {
                    u32::from(w)
                } else {
                    0
                }
            })
            .sum();
        let left = u32::from(available) - total;
        let mut given = 0;
        let mut remainders = Vec::new();
        for i in &eligible {
            let w = if let Length::Fill(w) = sizes[*i].length {
                u32::from(w)
            } else {
                0
            };
            let numerator = left * w;
            let share = (numerator / weights).min(u32::from(
                sizes[*i].max.unwrap_or(u16::MAX).saturating_sub(out[*i]),
            ));
            out[*i] += share as u16;
            given += share;
            remainders.push((*i, numerator % weights));
        }
        total += given;
        remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (i, _) in remainders {
            if total == u32::from(available) {
                break;
            }
            if out[i] < sizes[i].max.unwrap_or(u16::MAX) {
                out[i] += 1;
                total += 1;
            }
        }
    }
    out
}
#[derive(Clone, Debug)]
pub struct Placement {
    pub id: String,
    pub rect: Rect,
    pub clip: Rect,
}
#[derive(Clone, Debug)]
pub struct Palette {
    pub text: Style,
    pub muted: Style,
    pub accent: Style,
    pub correct: Style,
    pub error: Style,
    pub selected: Style,
    pub background: Style,
}
impl Palette {
    pub fn from_settings(s: &Settings) -> Self {
        let (mut fg, mut bg) = match s.theme.as_str() {
            "light" => (Color::Rgb(24, 28, 36), Color::Rgb(248, 249, 252)),
            "ocean" => (Color::Rgb(230, 238, 245), Color::Rgb(0, 20, 36)),
            _ => (Color::Rgb(220, 224, 232), Color::Rgb(16, 18, 24)),
        };
        if s.high_contrast {
            fg = Color::Rgb(255, 255, 255);
            bg = Color::Rgb(0, 0, 0);
        }
        if s.invert {
            std::mem::swap(&mut fg, &mut bg);
        }
        let light_background =
            matches!(bg, Color::Rgb(r, g, b) if u16::from(r)+u16::from(g)+u16::from(b)>450);
        let accent = if light_background {
            Color::Rgb(0, 82, 145)
        } else {
            Color::Rgb(100, 210, 240)
        };
        let muted = if s.high_contrast {
            fg
        } else if light_background {
            Color::Rgb(80, 86, 98)
        } else {
            Color::Rgb(155, 166, 180)
        };
        let correct = if light_background {
            Color::Rgb(25, 112, 55)
        } else {
            Color::Rgb(112, 210, 140)
        };
        let error = if light_background {
            Color::Rgb(165, 35, 45)
        } else {
            Color::Rgb(245, 125, 135)
        };
        let base = Style::default().fg(fg).bg(bg);
        if s.monochrome {
            return Self {
                text: base,
                muted: base,
                accent: base.add_modifier(Modifier::BOLD),
                correct: base,
                error: base.add_modifier(Modifier::UNDERLINED),
                selected: base.add_modifier(Modifier::REVERSED),
                background: base,
            };
        }
        Self {
            text: base,
            muted: base.fg(muted),
            accent: base.fg(accent).add_modifier(Modifier::BOLD),
            correct: base.fg(correct),
            error: base.fg(error).add_modifier(Modifier::UNDERLINED),
            selected: base.bg(accent).fg(bg).add_modifier(Modifier::BOLD),
            background: base,
        }
    }
    pub fn style(&self, role: Role) -> Style {
        match role {
            Role::Text => self.text,
            Role::Muted => self.muted,
            Role::Accent => self.accent,
            Role::Correct => self.correct,
            Role::Error => self.error,
            Role::Selected => self.selected,
        }
    }
}
pub fn render(node: &Node, rect: Rect, buf: &mut Buffer, palette: &Palette) -> Vec<Placement> {
    let mut placements = Vec::new();
    let clip = rect.intersection(buf.area);
    fill(buf, clip, palette.background);
    place(node, rect, clip, buf, palette, &mut placements);
    placements
}
fn intersection(a: Rect, b: Rect) -> Rect {
    a.intersection(b)
}
fn fill(buf: &mut Buffer, rect: Rect, style: Style) {
    let rect = rect.intersection(buf.area);
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_style(style);
            }
        }
    }
}
fn cross_size(s: Sizing, natural: u16, available: u16) -> u16 {
    let natural = if matches!(s.length, Length::Fill(_)) {
        available
    } else {
        natural
    };
    measure_size(s, natural, available).min(available)
}
fn put(buf: &mut Buffer, clip: Rect, x: u16, y: u16, s: &str, style: Style) {
    if y < clip.y || y >= clip.bottom() || x < clip.x || x >= clip.right() {
        return;
    }
    let mut col = x;
    for g in s.graphemes(true) {
        let w = width(g);
        if w == 0 {
            continue;
        }
        if col.saturating_add(w) > clip.right() {
            break;
        }
        // Ratatui resets wide-glyph continuation cells. Reapply their surface style.
        for x in col..col.saturating_add(w) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
            }
        }
        buf.set_stringn(col, y, g, usize::from(w), style);
        for x in col..col.saturating_add(w) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(style);
            }
        }
        col = col.saturating_add(w);
    }
}
fn place(
    node: &Node,
    rect: Rect,
    clip: Rect,
    buf: &mut Buffer,
    p: &Palette,
    out: &mut Vec<Placement>,
) {
    let clip = intersection(clip, rect);
    out.push(Placement {
        id: node.id.clone(),
        rect,
        clip,
    });
    if clip.is_empty() {
        return;
    }
    match &node.kind {
        Kind::Text(text) => {
            for (i, line) in wrap(text, rect.width.max(1)).iter().enumerate() {
                let y = rect.y.saturating_add(to_u16(i));
                if y >= rect.bottom() {
                    break;
                }
                put(buf, clip, rect.x, y, line, p.style(node.role));
            }
        }
        Kind::Row(children) | Kind::Column(children) => {
            let row = matches!(&node.kind, Kind::Row(_));
            let extent = if row { rect.width } else { rect.height };
            let available = extent.saturating_sub(gaps(children.len(), node.gap));
            let sizes: Vec<_> = children
                .iter()
                .map(|n| if row { n.width } else { n.height })
                .collect();
            let intrinsic: Vec<_> = children
                .iter()
                .map(|n| {
                    let m = n.measure(rect.width);
                    if row { m.0 } else { m.1 }
                })
                .collect();
            let allocated = allocate(&sizes, &intrinsic, available);
            let mut pos = if row { rect.x } else { rect.y };
            for (child, size) in children.iter().zip(allocated) {
                let child_rect = if row {
                    let cross = cross_size(child.height, child.measure(size).1, rect.height);
                    Rect::new(pos, rect.y, size, cross)
                } else {
                    let cross = cross_size(child.width, child.measure(rect.width).0, rect.width);
                    Rect::new(rect.x, pos, cross, size)
                };
                place(child, child_rect, clip, buf, p, out);
                pos = pos.saturating_add(size).saturating_add(node.gap);
            }
        }
        Kind::Grid {
            children,
            min_column,
        } => {
            let columns = (rect.width.saturating_add(node.gap)
                / (min_column.saturating_add(node.gap)).max(1))
            .max(1);
            let cols = usize::from(columns);
            let widths = allocate(
                &vec![
                    Sizing {
                        length: Length::Fill(1),
                        ..Sizing::default()
                    };
                    cols
                ],
                &vec![0; cols],
                rect.width.saturating_sub(gaps(cols, node.gap)),
            );
            let mut y = rect.y;
            for chunk in children.chunks(cols) {
                let h = chunk
                    .iter()
                    .zip(&widths)
                    .map(|(n, w)| n.measure(*w).1)
                    .max()
                    .unwrap_or(0);
                let mut x = rect.x;
                for (child, w) in chunk.iter().zip(&widths) {
                    place(child, Rect::new(x, y, *w, h), clip, buf, p, out);
                    x = x.saturating_add(*w).saturating_add(node.gap);
                }
                y = y.saturating_add(h).saturating_add(node.gap);
            }
        }
        Kind::Panel { title, child } => {
            let style = p.style(node.role);
            if rect.width >= 2 && rect.height >= 2 {
                let horizontal = "─".repeat(usize::from(rect.width.saturating_sub(2)));
                put(buf, clip, rect.x, rect.y, &format!("┌{horizontal}┐"), style);
                put(
                    buf,
                    clip,
                    rect.x,
                    rect.bottom() - 1,
                    &format!("└{horizontal}┘"),
                    style,
                );
                for y in rect.y + 1..rect.bottom() - 1 {
                    put(buf, clip, rect.x, y, "│", style);
                    put(buf, clip, rect.right() - 1, y, "│", style);
                }
                put(buf, clip, rect.x.saturating_add(2), rect.y, title, p.accent);
                let inner = Rect::new(rect.x + 1, rect.y + 1, rect.width - 2, rect.height - 2);
                place(child, inner, clip, buf, p, out);
            } else {
                place(child, rect, clip, buf, p, out);
            }
        }
        Kind::Overlay(children) => {
            for child in children {
                place(child, rect, clip, buf, p, out);
            }
        }
        Kind::Padding {
            child,
            horizontal,
            vertical,
        } => {
            let x = (*horizontal).min(rect.width / 2);
            let y = (*vertical).min(rect.height / 2);
            let inner = Rect::new(
                rect.x + x,
                rect.y + y,
                rect.width.saturating_sub(x.saturating_mul(2)),
                rect.height.saturating_sub(y.saturating_mul(2)),
            );
            place(child, inner, clip, buf, p, out);
        }
        Kind::Bounded {
            child,
            max_width,
            max_height,
        } => {
            let w = rect.width.min(*max_width);
            let h = child.measure(w).1.min(*max_height).min(rect.height);
            let inner = Rect::new(
                rect.x + (rect.width - w) / 2,
                rect.y + (rect.height - h) / 2,
                w,
                h,
            );
            place(child, inner, clip, buf, p, out);
        }
        Kind::Surface { child, role } => {
            let style = p.style(*role);
            fill(buf, clip, style);
            let mut inherited = p.clone();
            inherited.background = style;
            inherited.text = style;
            for descendant in [
                &mut inherited.muted,
                &mut inherited.accent,
                &mut inherited.correct,
                &mut inherited.error,
            ] {
                descendant.bg = style.bg;
                descendant.add_modifier |= style.add_modifier;
            }
            place(child, rect, clip, buf, &inherited, out);
        }
        Kind::Anchor {
            child,
            horizontal,
            vertical,
        } => {
            let (w, h) = child.measure(rect.width);
            let w = w.min(rect.width);
            let h = h.min(rect.height);
            let align = |extent: u16, size: u16, a: Alignment| match a {
                Alignment::Start => 0,
                Alignment::Center => extent.saturating_sub(size) / 2,
                Alignment::End => extent.saturating_sub(size),
            };
            let r = Rect::new(
                rect.x + align(rect.width, w, *horizontal),
                rect.y + align(rect.height, h, *vertical),
                w,
                h,
            );
            fill(buf, r.intersection(clip), p.background);
            place(child, r, clip, buf, p, out);
        }
        Kind::Scroll {
            child,
            offset,
            focus,
        } => {
            let (_, height) = child.measure(rect.width);
            let offset = (*offset).min(height.saturating_sub(rect.height));
            paint_scrolled(child, rect, clip, (offset, focus.as_deref()), buf, p, out);
        }
        Kind::Typing { prepared, paint } => paint_typing(prepared, paint, rect, clip, buf, p),
        Kind::Graph(samples) => {
            let max = samples.iter().copied().fold(1.0f64, f64::max);
            let chars = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
            let step = samples
                .len()
                .div_ceil(usize::from(rect.width.max(1)))
                .max(1);
            let means: Vec<f64> = samples
                .chunks(step)
                .map(|c| c.iter().sum::<f64>() / c.len() as f64)
                .collect();
            if rect.height == 1 {
                let line: String = means
                    .iter()
                    .map(|mean| chars[((mean / max * 7.0).round() as usize).min(7)])
                    .collect();
                put(buf, clip, rect.x, rect.y, &line, p.accent);
            } else {
                for (column, mean) in means.iter().enumerate() {
                    let units = (mean / max * f64::from(rect.height) * 8.0)
                        .round()
                        .clamp(0.0, f64::from(rect.height) * 8.0)
                        as u32;
                    for row in 0..rect.height {
                        let below = u32::from(rect.height - row - 1) * 8;
                        let part = units.saturating_sub(below).min(8);
                        if part > 0 {
                            put(
                                buf,
                                clip,
                                rect.x.saturating_add(to_u16(column)),
                                rect.y + row,
                                chars[(part - 1) as usize],
                                p.accent,
                            );
                        }
                    }
                }
            }
        }
        Kind::Spacer => {}
    }
}
// Virtual buffer avoids negative coordinates and guarantees clipping for scroll children.
fn paint_scrolled(
    child: &Node,
    rect: Rect,
    clip: Rect,
    scroll: (u16, Option<&str>),
    buf: &mut Buffer,
    p: &Palette,
    out: &mut Vec<Placement>,
) {
    let (offset, focus) = scroll;
    let height = child.measure(rect.width).1.max(rect.height).min(4096);
    let virtual_rect = Rect::new(0, 0, rect.width, height);
    let mut virtual_buf = Buffer::empty(virtual_rect);
    fill(&mut virtual_buf, virtual_rect, p.background);
    let mut inner = Vec::new();
    place(
        child,
        virtual_rect,
        virtual_rect,
        &mut virtual_buf,
        p,
        &mut inner,
    );
    let mut offset = offset;
    if let Some(selected) = focus.and_then(|id| inner.iter().find(|n| n.id == id)) {
        if selected.rect.y < offset {
            offset = selected.rect.y;
        } else if selected.rect.bottom() > offset.saturating_add(rect.height) {
            offset = selected.rect.bottom().saturating_sub(rect.height);
        }
        offset = offset.min(height.saturating_sub(rect.height));
    }
    for y in 0..rect.height {
        for x in 0..rect.width {
            if let (Some(source), Some(dest)) = (
                virtual_buf.cell((x, y.saturating_add(offset))),
                buf.cell_mut((rect.x + x, rect.y + y)),
            ) && clip.contains((rect.x + x, rect.y + y).into())
            {
                *dest = source.clone();
            }
        }
    }
    for item in inner {
        let visible_top = item.rect.y.max(offset);
        let visible_bottom = item.rect.bottom().min(offset.saturating_add(rect.height));
        if visible_bottom <= visible_top {
            continue;
        }
        let r = Rect::new(
            rect.x.saturating_add(item.rect.x),
            rect.y + visible_top - offset,
            item.rect.width,
            visible_bottom - visible_top,
        );
        out.push(Placement {
            id: item.id,
            rect: r,
            clip: r.intersection(clip),
        });
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPosition {
    pub row: u32,
    pub column: u32,
    pub width: u16,
}
#[derive(Clone, Debug)]
pub struct Glyph {
    pub start: u32,
    pub end: u32,
    pub position: CellPosition,
}
#[derive(Clone, Debug)]
pub struct PreparedViewport {
    pub text: String,
    pub glyphs: Vec<Glyph>,
    pub end: CellPosition,
    pub columns: u16,
    pub tape: bool,
}
impl PreparedViewport {
    pub fn new(text: &str, columns: u16, tape: bool) -> Self {
        let columns = columns.max(1);
        let positions = grapheme_map(text, columns, tape);
        let glyphs = text
            .grapheme_indices(true)
            .zip(&positions)
            .map(|((i, g), position)| Glyph {
                start: i as u32,
                end: (i + g.len()) as u32,
                position: *position,
            })
            .collect();
        Self {
            text: text.into(),
            glyphs,
            end: *positions.last().expect("end position"),
            columns,
            tape,
        }
    }
    pub fn cursor(&self, index: usize) -> CellPosition {
        self.glyphs.get(index).map_or(self.end, |g| g.position)
    }
    pub fn cursor_cell(&self, index: usize, rect: Rect, offset: f64) -> Option<(u16, u16)> {
        let (_, _, left, top) = self.window(index, rect.width, rect.height, offset);
        let cursor = self.cursor(index);
        if cursor.column < left
            || cursor.row < top
            || cursor.column - left >= u32::from(rect.width)
            || cursor.row - top >= u32::from(rect.height)
        {
            None
        } else {
            Some((
                rect.x + (cursor.column - left) as u16,
                rect.y + (cursor.row - top) as u16,
            ))
        }
    }
    fn window(
        &self,
        index: usize,
        width: u16,
        height: u16,
        offset: f64,
    ) -> (usize, usize, u32, u32) {
        let cursor = self.cursor(index);
        let desired =
            (f64::from(width.saturating_sub(1)) * offset.clamp(0.0, 100.0) / 100.0).floor() as u32;
        if self.tape {
            let desired_left = cursor.column.saturating_sub(desired);
            let first = self
                .glyphs
                .partition_point(|g| g.position.column < desired_left);
            let first = if first > 0
                && self
                    .glyphs
                    .get(first)
                    .is_none_or(|g| g.position.column > desired_left)
            {
                first - 1
            } else {
                first
            };
            let left = self
                .glyphs
                .get(first)
                .map_or(desired_left, |g| g.position.column);
            let last = self
                .glyphs
                .partition_point(|g| g.position.column < left + u32::from(width));
            (first, last, left, 0)
        } else {
            let top = cursor.row.saturating_sub(u32::from(height / 2));
            let first = self.glyphs.partition_point(|g| g.position.row < top);
            let last = self
                .glyphs
                .partition_point(|g| g.position.row < top + u32::from(height));
            (first, last, 0, top)
        }
    }
}
#[derive(Default)]
pub struct ViewportCache {
    key: Option<(u64, usize, u16, bool)>,
    prepared: Option<Arc<PreparedViewport>>,
    pub rebuilds: usize,
}
impl ViewportCache {
    pub fn cached(&self) -> Option<Arc<PreparedViewport>> {
        self.prepared.clone()
    }
    pub fn prepare(
        &mut self,
        text: &str,
        id: u64,
        width: u16,
        tape: bool,
    ) -> Arc<PreparedViewport> {
        // A nonzero target_id is a runtime generation, not a hash calculated on every key.
        let identity = if id == 0 {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            h.finish()
        } else {
            id
        };
        let key = (identity, text.len(), width.max(1), tape);
        if self.key != Some(key) {
            self.prepared = Some(Arc::new(PreparedViewport::new(text, width, tape)));
            self.key = Some(key);
            self.rebuilds += 1;
        }
        Arc::clone(self.prepared.as_ref().expect("prepared text"))
    }
}
#[derive(Clone, Debug)]
pub struct TypingPaint {
    pub current_index: usize,
    pub mark_start: usize,
    pub marks: Vec<Mark>,
    pub settings: Settings,
    pub tick: u64,
}
impl TypingPaint {
    pub fn visible(
        view: &SessionView,
        prepared: &PreparedViewport,
        settings: &Settings,
        tick: u64,
        height: u16,
    ) -> Self {
        // Keep only a bounded visible band; model contains aligned marks from the engine.
        let (first, last, _, _) = prepared.window(
            view.current_index,
            prepared.columns,
            height.saturating_add(8),
            settings.tape_offset,
        );
        let first = first
            .saturating_sub(usize::from(prepared.columns) * 4)
            .max(view.marks_start);
        let last = last
            .saturating_add(usize::from(prepared.columns) * 4)
            .min(view.marks_start + view.marks.len());
        Self {
            current_index: view.current_index,
            mark_start: first,
            marks: if first < last {
                view.marks[first - view.marks_start..last - view.marks_start].to_vec()
            } else {
                Vec::new()
            },
            settings: settings.clone(),
            tick,
        }
    }
}
pub fn grapheme_map(text: &str, columns: u16, tape: bool) -> Vec<CellPosition> {
    let columns = u32::from(columns.max(1));
    let gs: Vec<_> = text.graphemes(true).collect();
    let mut map = Vec::with_capacity(gs.len() + 1);
    let (mut row, mut col) = (0u32, 0u32);
    for (i, g) in gs.iter().enumerate() {
        let w = width(g).max(1);
        if !tape {
            if *g == "\n" {
                map.push(CellPosition {
                    row,
                    column: col,
                    width: 1,
                });
                row += 1;
                col = 0;
                continue;
            }
            if (i == 0 || gs[i - 1].chars().all(char::is_whitespace))
                && !g.chars().all(char::is_whitespace)
            {
                let word_width = gs[i..]
                    .iter()
                    .take_while(|g| !g.chars().all(char::is_whitespace))
                    .fold(0u32, |a, g| a.saturating_add(u32::from(width(g))));
                if word_width <= columns && col > 0 && col.saturating_add(word_width) > columns {
                    row += 1;
                    col = 0;
                }
            }
            if col > 0 && col.saturating_add(u32::from(w)) > columns {
                row += 1;
                col = 0;
            }
        }
        map.push(CellPosition {
            row,
            column: col,
            width: w,
        });
        col = col.saturating_add(u32::from(w));
    }
    if !tape && col >= columns {
        row += 1;
        col = 0;
    }
    map.push(CellPosition {
        row,
        column: col,
        width: 1,
    });
    map
}
fn paint_typing(
    prepared: &PreparedViewport,
    v: &TypingPaint,
    rect: Rect,
    clip: Rect,
    buf: &mut Buffer,
    p: &Palette,
) {
    let s = &v.settings;
    let (first, last, left, top) =
        prepared.window(v.current_index, rect.width, rect.height, s.tape_offset);
    for i in first..last {
        let glyph = &prepared.glyphs[i];
        let pos = glyph.position;
        if pos.column < left {
            continue;
        }
        let column = pos.column - left;
        let row = pos.row - top;
        if column + u32::from(pos.width) > u32::from(rect.width) || row >= u32::from(rect.height) {
            continue;
        }
        let mark = i
            .checked_sub(v.mark_start)
            .and_then(|j| v.marks.get(j))
            .copied()
            .unwrap_or(Mark::Pending);
        let style = match mark {
            Mark::Correct => p.correct,
            Mark::Wrong | Mark::Skipped => p.error,
            Mark::Pending => p.muted,
        };
        let g = &prepared.text[glyph.start as usize..glyph.end as usize];
        let text = if g == "\n" {
            "↵"
        } else if g == "\t" {
            "⇥"
        } else {
            g
        };
        put(
            buf,
            clip,
            rect.x + column as u16,
            rect.y + row as u16,
            text,
            style,
        );
    }
    let cursor = prepared.cursor(v.current_index);
    let blink = match s.animation.as_str() {
        "slow" => 1200,
        "medium" => 700,
        "fast" => 350,
        _ => 0,
    };
    let visible = blink == 0 || (v.tick / blink).is_multiple_of(2);
    if s.cursor != "bar"
        && visible
        && cursor.column >= left
        && cursor.row >= top
        && cursor.column - left < u32::from(rect.width)
        && cursor.row - top < u32::from(rect.height)
    {
        let x = rect.x + (cursor.column - left) as u16;
        let y = rect.y + (cursor.row - top) as u16;
        if clip.contains((x, y).into())
            && let Some(cell) = buf.cell_mut((x, y))
        {
            let style = match s.cursor.as_str() {
                "block" => p.accent.add_modifier(Modifier::REVERSED),
                "underline" => p.accent.add_modifier(Modifier::UNDERLINED),
                _ => p.accent.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            };
            cell.set_style(style);
            if cell.symbol() == " " {
                cell.set_symbol(if s.cursor == "bar" { "▏" } else { "_" });
            }
        }
    }
}
pub fn wrap(text: &str, columns: u16) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = vec![String::new()];
    let mut used = 0u16;
    for g in text.graphemes(true) {
        if g == "\n" {
            lines.push(String::new());
            used = 0;
            continue;
        }
        let w = width(g).max(1);
        if used > 0 && used.saturating_add(w) > columns {
            lines.push(String::new());
            used = 0;
        }
        if w <= columns {
            lines.last_mut().expect("line exists").push_str(g);
            used += w;
        }
    }
    lines
}

/// Focus scopes keep modal navigation separate from the underlying screen.
#[derive(Clone, Debug, Default)]
pub struct FocusRing {
    nodes: Vec<String>,
    index: usize,
    scopes: Vec<(Vec<String>, usize)>,
}
impl FocusRing {
    pub fn set_nodes(&mut self, nodes: Vec<String>) {
        let focused = self.current().map(str::to_owned);
        self.nodes = nodes;
        self.index = focused
            .and_then(|id| self.nodes.iter().position(|n| *n == id))
            .unwrap_or(self.index)
            .min(self.nodes.len().saturating_sub(1));
    }
    pub fn current(&self) -> Option<&str> {
        self.nodes.get(self.index).map(String::as_str)
    }
    pub fn set_index(&mut self, index: usize) {
        self.index = index.min(self.nodes.len().saturating_sub(1));
    }
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn advance(&mut self, backwards: bool) {
        if self.nodes.is_empty() {
            return;
        }
        self.index = if backwards {
            (self.index + self.nodes.len() - 1) % self.nodes.len()
        } else {
            (self.index + 1) % self.nodes.len()
        };
    }
    pub fn push_scope(&mut self, nodes: Vec<String>) {
        self.scopes
            .push((std::mem::take(&mut self.nodes), self.index));
        self.nodes = nodes;
        self.index = 0;
    }
    pub fn pop_scope(&mut self) {
        if let Some((nodes, index)) = self.scopes.pop() {
            self.nodes = nodes;
            self.index = index;
        }
    }
}
