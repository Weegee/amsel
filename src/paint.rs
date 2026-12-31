// SPDX-License-Identifier: GPL-3.0-or-later
//! What a view consists of, and how cairo and pango draw it. A view is a plain list, so that the
//! window can compare it with what is on the screen and draw only what has changed.

use std::f64::consts::PI;

use pangocairo::{cairo, pango};
use svgtypes::{SimplePathSegment, SimplifyingPathParser};

use crate::theme::{BLACK, Colour, INK, ROSE, Theme, WHITE, faint, mix, rgb};

/// The drawing of the program's icon; the logo in the window is read from it.
const LOGO: &str = include_str!("../data/amsel.svg");

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// Whether they have a place in common.
    pub fn meets(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    pub fn grown(&self, by: f64) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }

    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The smallest one on whole numbers around it: x, y, width, height.
    pub fn whole(&self) -> (i32, i32, i32, i32) {
        let (x, y) = (self.x.floor(), self.y.floor());
        let (right, bottom) = ((self.x + self.w).ceil(), (self.y + self.h).ceil());
        (x as i32, y as i32, (right - x) as i32, (bottom - y) as i32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub words: String,
    /// Relative to the font of the desktop.
    pub size: f64,
    pub weight: i32,
    pub mono: bool,
    pub colour: Colour,
    /// This wide at most, in the units of the window.
    pub width: Option<f64>,
    /// Cut in the middle or at the end instead of wrapped.
    pub cut: Option<pango::EllipsizeMode>,
    pub align: Align,
    /// A dark edge, for text on a picture.
    pub edge: bool,
    /// These bytes of the words are bold and of equal width: digits to compare.
    pub digits: Option<(usize, usize)>,
}

impl Text {
    pub fn new(words: impl Into<String>, colour: Colour) -> Text {
        Text {
            words: words.into(),
            size: 1.0,
            weight: 400,
            mono: false,
            colour,
            width: None,
            cut: None,
            align: Align::Start,
            edge: false,
            digits: None,
        }
    }

    pub fn sized(mut self, size: f64, weight: i32) -> Text {
        (self.size, self.weight) = (size, weight);
        self
    }

    pub fn within(mut self, width: f64, align: Align) -> Text {
        (self.width, self.align) = (Some(width), align);
        self
    }

    pub fn cut(mut self, mode: pango::EllipsizeMode) -> Text {
        self.cut = Some(mode);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Box {
        at: Rect,
        radius: f64,
        fill: Colour,
        border: Option<(f64, Colour)>,
    },
    /// The soft shadow of a card.
    Shadow {
        at: Rect,
        radius: f64,
    },
    /// Dark below, clear above.
    Shade(Rect),
    Text {
        x: f64,
        y: f64,
        text: Text,
    },
    Icon {
        at: Rect,
        path: &'static str,
        colour: Colour,
    },
    /// The logo, decoration only: the name stands beside it.
    Logo(Rect),
    /// Around a round button which has the keyboard; with edges it stands out from any picture.
    Ring {
        at: Rect,
        colour: Colour,
        edges: bool,
    },
    Line {
        points: Vec<(f64, f64)>,
        width: f64,
        colour: Colour,
    },
    /// Darkens everything so far but this place.
    Dim {
        at: Rect,
        hole: Option<Rect>,
    },
    /// Only what lies inside is drawn, until `Unclip`.
    Clip(Rect),
    Unclip,
}

impl Item {
    pub fn shift(&mut self, dx: f64, dy: f64) {
        let moved = |r: &mut Rect| (r.x, r.y) = (r.x + dx, r.y + dy);
        match self {
            Item::Box { at, .. }
            | Item::Shadow { at, .. }
            | Item::Shade(at)
            | Item::Logo(at)
            | Item::Icon { at, .. }
            | Item::Ring { at, .. }
            | Item::Clip(at) => moved(at),
            Item::Dim { at, hole } => {
                moved(at);
                if let Some(hole) = hole {
                    moved(hole);
                }
            }
            Item::Text { x, y, .. } => (*x, *y) = (*x + dx, *y + dy),
            Item::Line { points, .. } => points.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy)),
            Item::Unclip => {}
        }
    }
}

/// Measures and draws in the colours and the font of the desktop.
pub struct Pen {
    pub theme: Theme,
    context: pango::Context,
    font: pango::FontDescription,
    /// Height of the font, which the sizes of text boxes follow.
    pub em: f64,
    /// Mean width of a letter.
    pub letter: f64,
}

impl Pen {
    pub fn new(theme: Theme) -> Pen {
        use pango::prelude::FontMapExt;
        crate::font::bring();
        let context = pangocairo::FontMap::default().create_context();
        pangocairo::functions::context_set_resolution(&context, theme.dpi);
        // Text has to be as wide on the screen as it was measured, on every scale.
        context.set_round_glyph_positions(false);
        if let Ok(mut options) = cairo::FontOptions::new() {
            options.set_hint_metrics(cairo::HintMetrics::Off);
            options.set_hint_style(cairo::HintStyle::Slight);
            options.set_antialias(cairo::Antialias::Gray);
            pangocairo::functions::context_set_font_options(&context, Some(&options));
        }
        let mut font = pango::FontDescription::from_string(&theme.font);
        if font.size() <= 0 {
            font.set_size(10 * pango::SCALE);
        }
        let points = f64::from(font.size()) / f64::from(pango::SCALE);
        let em = if font.is_size_absolute() { points } else { points * theme.dpi / 72.0 };
        let metrics = context.metrics(Some(&font), None);
        let letter = f64::from(metrics.approximate_char_width()) / f64::from(pango::SCALE);
        Pen { theme, context, font, em, letter: letter.max(em * 0.4) }
    }

    fn layout(&self, text: &Text) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        let mut font = self.font.clone();
        let size = f64::from(font.size()) * text.size;
        match font.is_size_absolute() {
            true => font.set_absolute_size(size),
            false => font.set_size(size as i32),
        }
        if text.weight != 400 {
            font.set_weight(if text.weight >= 700 { pango::Weight::Bold } else { pango::Weight::Semibold });
        }
        if text.mono {
            font.set_family("monospace");
        }
        layout.set_font_description(Some(&font));
        layout.set_text(&text.words);
        if let Some((from, to)) = text.digits {
            let attributes = pango::AttrList::new();
            let bold = pango::AttrInt::new_weight(pango::Weight::Bold).into();
            let mono = pango::AttrString::new_family("monospace").into();
            for mut attribute in [bold, mono] as [pango::Attribute; 2] {
                attribute.set_start_index(from as u32);
                attribute.set_end_index(to as u32);
                attributes.insert(attribute);
            }
            layout.set_attributes(Some(&attributes));
        }
        if let Some(width) = text.width {
            layout.set_width((width.max(1.0) * f64::from(pango::SCALE)) as i32);
            layout.set_wrap(pango::WrapMode::WordChar);
        }
        if let Some(mode) = text.cut {
            layout.set_ellipsize(mode);
        }
        layout.set_alignment(match text.align {
            Align::Start => pango::Alignment::Left,
            Align::Middle => pango::Alignment::Center,
            Align::End => pango::Alignment::Right,
        });
        layout
    }

    /// Width and height; the width is that of the words, not of the place they may take.
    pub fn measure(&self, text: &Text) -> (f64, f64) {
        let (_, logical) = self.layout(text).extents();
        let units = f64::from(pango::SCALE);
        ((f64::from(logical.width()) / units).ceil(), (f64::from(logical.height()) / units).ceil())
    }

    pub fn draw(&self, cr: &cairo::Context, items: &[Item]) {
        for item in items {
            match item {
                Item::Box { at, radius, fill, border } => {
                    rounded(cr, at, *radius);
                    colour(cr, *fill);
                    let _ = cr.fill();
                    if let Some((width, edge)) = border {
                        rounded(cr, &at.grown(-width / 2.0), radius - width / 2.0);
                        colour(cr, *edge);
                        cr.set_line_width(*width);
                        let _ = cr.stroke();
                    }
                }
                Item::Shadow { at, radius } => {
                    // Rings which overlap: soft enough for a shadow, and there is no blur in cairo.
                    for n in 0..12 {
                        let mut ring = at.grown(f64::from(n) * 2.0);
                        ring.y += 6.0;
                        rounded(cr, &ring, radius + f64::from(n) * 2.0);
                        colour(cr, faint(BLACK, 0.035));
                        let _ = cr.fill();
                    }
                }
                Item::Shade(at) => {
                    let shade = cairo::LinearGradient::new(0.0, at.y, 0.0, at.y + at.h);
                    shade.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
                    shade.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.7);
                    cr.rectangle(at.x, at.y, at.w, at.h);
                    let _ = cr.set_source(&shade);
                    let _ = cr.fill();
                }
                Item::Text { x, y, text } => {
                    let layout = self.layout(text);
                    cr.move_to(*x, *y);
                    if text.edge {
                        pangocairo::functions::layout_path(cr, &layout);
                        colour(cr, faint(BLACK, 0.35));
                        cr.set_line_width(2.5);
                        cr.set_line_join(cairo::LineJoin::Round);
                        let _ = cr.stroke();
                        cr.move_to(*x, *y);
                    }
                    colour(cr, text.colour);
                    pangocairo::functions::show_layout(cr, &layout);
                }
                Item::Icon { at, path, colour: c } => {
                    colour(cr, *c);
                    icon(cr, path, at);
                }
                Item::Logo(at) => logo(cr, at),
                Item::Ring { at, colour: c, edges } => {
                    let bands: &[(f64, f64, Colour)] = &[(6.0, 2.0, BLACK), (1.0, 2.0, WHITE)];
                    for (out, width, band) in bands.iter().filter(|_| *edges).chain(&[(3.5, 3.0, *c)]) {
                        let ring = at.grown(*out);
                        rounded(cr, &ring, ring.w / 2.0);
                        colour(cr, *band);
                        cr.set_line_width(*width);
                        let _ = cr.stroke();
                    }
                }
                Item::Line { points, width, colour: c } => {
                    cr.new_path();
                    points.iter().for_each(|(x, y)| cr.line_to(*x, *y));
                    colour(cr, *c);
                    cr.set_line_width(*width);
                    cr.set_line_cap(cairo::LineCap::Round);
                    cr.set_line_join(cairo::LineJoin::Round);
                    let _ = cr.stroke();
                }
                Item::Dim { at, hole } => {
                    cr.set_fill_rule(cairo::FillRule::EvenOdd);
                    cr.rectangle(at.x, at.y, at.w, at.h);
                    if let Some(hole) = hole {
                        // As round as the button in it.
                        rounded(cr, hole, hole.h / 2.0);
                    }
                    colour(cr, faint(BLACK, 0.55));
                    let _ = cr.fill();
                    cr.set_fill_rule(cairo::FillRule::Winding);
                }
                Item::Clip(at) => {
                    let _ = cr.save();
                    cr.rectangle(at.x, at.y, at.w, at.h);
                    cr.clip();
                }
                Item::Unclip => drop(cr.restore()),
            }
        }
    }
}

fn colour(cr: &cairo::Context, [r, g, b, a]: Colour) {
    cr.set_source_rgba(r, g, b, a);
}

/// Draws a picture softly stretched over a place. BGRA with nothing to see through.
pub fn stretched(cr: &cairo::Context, bgra: Vec<u8>, (width, height): (i32, i32), at: Rect) {
    let format = cairo::Format::Rgb24;
    if let Ok(picture) = cairo::ImageSurface::create_for_data(bgra, format, width, height, width * 4) {
        let pattern = cairo::SurfacePattern::create(&picture);
        // Over the edge the outermost pixels go on, or it would fade out there.
        pattern.set_extend(cairo::Extend::Pad);
        pattern.set_filter(cairo::Filter::Bilinear);
        let (across, down) = (f64::from(width) / at.w, f64::from(height) / at.h);
        pattern.set_matrix(cairo::Matrix::new(across, 0.0, 0.0, down, -at.x * across, -at.y * down));
        if cr.set_source(&pattern).is_ok() {
            let _ = cr.fill();
        }
    }
}

/// The own picture in its frame, on the same grey edge which the view has without a picture.
pub fn framed(cr: &cairo::Context, bgra: Vec<u8>, size: (i32, i32), at: Rect) {
    colour(cr, mix(rgb(0x15171b), WHITE, 0.55));
    rounded(cr, &at, 12.0);
    let _ = cr.fill();
    let inner = at.grown(-2.0);
    rounded(cr, &inner, 10.0);
    stretched(cr, bgra, size, inner);
}

fn rounded(cr: &cairo::Context, at: &Rect, radius: f64) {
    let r = radius.clamp(0.0, at.w.min(at.h) / 2.0);
    let (right, bottom) = (at.x + at.w, at.y + at.h);
    cr.new_sub_path();
    cr.arc(right - r, at.y + r, r, -PI / 2.0, 0.0);
    cr.arc(right - r, bottom - r, r, 0.0, PI / 2.0);
    cr.arc(at.x + r, bottom - r, r, PI / 2.0, PI);
    cr.arc(at.x + r, at.y + r, r, PI, PI * 1.5);
    cr.close_path();
}

/// Fills the path of an icon, see `icons`.
fn icon(cr: &cairo::Context, path: &str, at: &Rect) {
    let _ = cr.save();
    cr.translate(at.x, at.y);
    cr.scale(at.w / 960.0, at.h / 960.0);
    cr.translate(0.0, 960.0);
    trace(cr, path);
    let _ = cr.fill();
    let _ = cr.restore();
}

/// The paths of the logo, and its circles as middle, radius and colour.
fn drawing() -> (impl Iterator<Item = &'static str>, impl Iterator<Item = ([f64; 3], Colour)>) {
    let paths = LOGO.split(" d=\"").skip(1).filter_map(|rest| rest.split('"').next());
    let circles = LOGO.split("<circle ").skip(1).filter_map(|tag| {
        let value = |name: &str| tag.split_once(name)?.1.split('"').next();
        let number = |name: &str| value(name)?.parse().ok();
        let fill = u32::from_str_radix(value("fill=\"#")?, 16).ok()?;
        Some(([number("cx=\"")?, number("cy=\"")?, number("r=\"")?], rgb(fill)))
    });
    (paths, circles)
}

/// The rounded square of `data/amsel.svg` with the bird on it, `at` being the square. Rose with
/// dark ink reads on a light and on a dark window.
fn logo(cr: &cairo::Context, at: &Rect) {
    let _ = cr.save();
    cr.translate(at.x, at.y);
    // The square of the drawing: 66 units from 21 on, with corners of 16.
    cr.scale(at.w / 66.0, at.h / 66.0);
    cr.translate(-21.0, -21.0);
    rounded(cr, &Rect::new(21.0, 21.0, 66.0, 66.0), 16.0);
    colour(cr, ROSE);
    let _ = cr.fill();
    // The transform of the group around the bird.
    cr.translate(55.8, 52.5);
    cr.scale(0.819, 0.819);
    cr.translate(-56.0, -54.0);
    cr.set_line_width(4.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    let (paths, circles) = drawing();
    for path in paths {
        cr.new_path();
        trace(cr, path);
        colour(cr, INK);
        let _ = cr.fill_preserve();
        let _ = cr.stroke();
    }
    for ([x, y, radius], fill) in circles {
        cr.new_path();
        cr.arc(x, y, radius, 0.0, PI * 2.0);
        colour(cr, fill);
        let _ = cr.fill();
    }
    let _ = cr.restore();
}

/// Appends an SVG path to what cairo draws next.
fn trace(cr: &cairo::Context, path: &str) {
    let mut from = (0.0, 0.0);
    for segment in SimplifyingPathParser::from(path).flatten() {
        match segment {
            SimplePathSegment::MoveTo { x, y } => {
                cr.move_to(x, y);
                from = (x, y);
            }
            SimplePathSegment::LineTo { x, y } => {
                cr.line_to(x, y);
                from = (x, y);
            }
            SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => {
                cr.curve_to(x1, y1, x2, y2, x, y);
                from = (x, y);
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                let third = |from: f64, to: f64| from + (to - from) * 2.0 / 3.0;
                cr.curve_to(third(from.0, x1), third(from.1, y1), third(x, x1), third(y, y1), x, y);
                from = (x, y);
            }
            SimplePathSegment::ClosePath => cr.close_path(),
        }
    }
}

/// Lets cairo draw into the memory of a buffer, in the units of the window from `origin` on.
pub fn onto(
    pixels: &mut [u8],
    (width, height): (i32, i32),
    scale: f64,
    origin: (i32, i32),
    draw: impl FnOnce(&cairo::Context),
) {
    assert!(pixels.len() >= width as usize * height as usize * 4);
    // SAFETY: the memory is large enough, and the surface is finished before `pixels` ends.
    let surface = unsafe {
        let format = cairo::Format::ARgb32;
        cairo::ImageSurface::create_for_data_unsafe(pixels.as_mut_ptr(), format, width, height, width * 4)
    };
    if let Ok(surface) = surface {
        if let Ok(cr) = cairo::Context::new(&surface) {
            cr.scale(scale, scale);
            cr.translate(f64::from(-origin.0), f64::from(-origin.1));
            draw(&cr);
        }
        surface.finish();
    }
}

/// Puts what the panels show on a plain ground and writes it as a PPM.
#[cfg(test)]
pub fn picture(pen: &Pen, panels: &[crate::view::Panel], size: (i32, i32), path: &std::path::Path) {
    let mut out = vec![0; (size.0 * size.1 * 4) as usize];
    onto(&mut out, size, 1.0, (0, 0), |cr| {
        for panel in panels {
            let colour = panel.flat.or(panel.live.then_some([0.45, 0.5, 0.55, 1.0]));
            if let Some([r, g, b, a]) = colour {
                // The picture of the guest would lie on the lowest one.
                let g = if panel.part == crate::view::Part::Base { 0.35 } else { g };
                cr.set_source_rgba(r, g, b, a);
                cr.rectangle(panel.at.x, panel.at.y, panel.at.w, panel.at.h);
                let _ = cr.fill();
            }
            pen.draw(cr, &panel.items);
        }
    });
    let mut file = format!("P6 {} {} 255\n", size.0, size.1).into_bytes();
    file.extend(out.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
    std::fs::write(path, file).expect("the folder is there");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_picture_keeps_its_colours_in_a_grey_frame() {
        for (width, height, scale) in [(324, 184, 1.0), (576, 324, 1.5)] {
            let mut out = vec![0; (width * height * 4) as usize];
            let at = Rect::new(0.0, 0.0, f64::from(width) / scale, f64::from(height) / scale);
            onto(&mut out, (width, height), scale, (0, 0), |cr| {
                framed(cr, [20, 10, 200, 255].repeat(320 * 180), (320, 180), at);
            });
            let pixel = |x: i32, y: i32| &out[((y * width + x) * 4) as usize..][..4];
            assert_eq!(pixel(width / 2, height / 2), [20, 10, 200, 255]);
            assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
            assert_eq!(pixel(0, height / 2), [152, 151, 150, 255]);
        }
    }

    #[test]
    fn the_logo_is_read_whole_from_the_icon() {
        let (paths, circles) = drawing();
        assert_eq!((paths.count(), circles.count()), (2, 3));
        // What `logo` repeats of the drawing.
        for part in [
            r##"<rect x="21" y="21" width="66" height="66" rx="16" fill="#ff91af"/>"##,
            r#"transform="translate(55.8 52.5) scale(.819) translate(-56 -54)""#,
            r##"fill="#1c1b1f" stroke="#1c1b1f" stroke-width="4""##,
        ] {
            assert!(LOGO.contains(part), "{part}");
        }
    }

    #[test]
    fn a_small_picture_is_stretched_without_steps() {
        let mut out = vec![0; 64 * 8 * 4];
        let two: Vec<u8> = [[0, 0, 0, 255], [240, 240, 240, 255]].concat();
        onto(&mut out, (64, 8), 1.0, (0, 0), |cr| {
            cr.rectangle(0.0, 0.0, 64.0, 8.0);
            stretched(cr, two, (2, 1), Rect::new(0.0, 0.0, 64.0, 8.0));
        });
        let row: Vec<i32> = out[..64 * 4].chunks_exact(4).map(|p| i32::from(p[0])).collect();
        assert_eq!((row[0], row[63]), (0, 240));
        assert!(row.windows(2).all(|two| (0..=10).contains(&(two[1] - two[0]))), "{row:?}");
    }
}
