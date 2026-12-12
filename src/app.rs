use crate::{
    brush_cursor::BrushCursor,
    capture_input::CaptureInput,
    document::{Alignment, Document, Fonts, Mark, MarkKind, TextNote},
    native::{Capture, NativeWindow},
    ocr,
    ocr_selection::TextSelection,
    overlay_layout as layout,
    overlay_window::Presentation,
    qr,
    settings::{self, Action, AutosaveWhen, Settings},
    stroke_preview, translation,
};
use ab_glyph::Font;
use eframe::egui::{
    self, Color32, ColorImage, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Sense,
    Stroke, TextureHandle, TextureOptions, Vec2,
};
use image::RgbaImage;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    sync::{Arc, mpsc},
    thread,
};

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Move,
    Pointer,
    Pen,
    Line,
    Arrow,
    Rectangle,
    Highlighter,
    Text,
}
#[derive(Clone, Copy, PartialEq)]
enum ColorTarget {
    Ink,
    Background,
}

fn color_swatch(ui: &mut egui::Ui, color: [u8; 4], help: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    egui::color_picker::show_color_at(
        ui.painter(),
        Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]),
        rect,
    );
    response.on_hover_text(help)
}

#[derive(Clone, Copy)]
enum Icon {
    Move,
    Pointer,
    Pen,
    Line,
    Arrow,
    Rectangle,
    Highlighter,
    Text,
    Ocr,
    Copy,
    Save,
    Undo,
    Redo,
    Close,
    Delete,
    Duplicate,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Detach,
    Attach,
    Translate,
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, help: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    paint_icon_button(
        ui.painter(),
        rect,
        response.hovered(),
        ui.is_enabled(),
        icon,
        active,
    );
    response.on_hover_text(help)
}

fn paint_icon_button(
    painter: &egui::Painter,
    rect: Rect,
    hovered: bool,
    enabled: bool,
    icon: Icon,
    active: bool,
) {
    if enabled && (active || hovered) {
        painter.rect_filled(
            rect,
            2.0,
            if active {
                Color32::from_rgb(208, 219, 238)
            } else {
                Color32::from_rgb(220, 225, 232)
            },
        );
    }
    let color = if enabled {
        Color32::from_rgb(62, 67, 76)
    } else {
        Color32::from_rgb(170, 175, 184)
    };
    let stroke = Stroke::new(1.45_f32, color);
    let p = |x: f32, y: f32| rect.min + Vec2::new(x, y);
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
    };
    match icon {
        Icon::Translate => {
            painter.text(
                p(7.5, 7.5),
                egui::Align2::CENTER_CENTER,
                "A",
                FontId::proportional(11.0),
                color,
            );
            painter.text(
                p(15.0, 15.0),
                egui::Align2::CENTER_CENTER,
                "Я",
                FontId::proportional(11.0),
                color,
            );
            line((3.0, 13.0), (3.0, 18.0));
            line((3.0, 18.0), (8.0, 18.0));
            line((14.0, 4.0), (19.0, 4.0));
            line((19.0, 4.0), (19.0, 9.0));
        }
        Icon::Detach | Icon::Attach => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.0, 9.0), p(13.0, 18.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            line((10.0, 12.0), (18.0, 4.0));
            if matches!(icon, Icon::Attach) {
                line((10.0, 6.0), (10.0, 12.0));
                line((10.0, 12.0), (16.0, 12.0));
            } else {
                line((12.0, 4.0), (18.0, 4.0));
                line((18.0, 4.0), (18.0, 10.0));
            }
        }
        Icon::Pointer => {
            painter.add(egui::Shape::closed_line(
                vec![
                    p(5.0, 3.0),
                    p(5.0, 17.0),
                    p(9.0, 13.0),
                    p(12.0, 20.0),
                    p(15.0, 18.5),
                    p(12.0, 12.0),
                    p(18.0, 12.0),
                ],
                stroke,
            ));
        }
        Icon::Move => {
            line((11.0, 3.0), (11.0, 19.0));
            line((3.0, 11.0), (19.0, 11.0));
            for (a, b) in [
                ((8.0, 6.0), (11.0, 3.0)),
                ((14.0, 6.0), (11.0, 3.0)),
                ((8.0, 16.0), (11.0, 19.0)),
                ((14.0, 16.0), (11.0, 19.0)),
                ((6.0, 8.0), (3.0, 11.0)),
                ((6.0, 14.0), (3.0, 11.0)),
                ((16.0, 8.0), (19.0, 11.0)),
                ((16.0, 14.0), (19.0, 11.0)),
            ] {
                line(a, b);
            }
        }
        Icon::Pen => {
            line((6.0, 15.0), (15.0, 5.0));
            line((9.0, 18.0), (18.0, 8.0));
            line((15.0, 5.0), (18.0, 8.0));
            line((6.0, 15.0), (5.0, 19.0));
            line((5.0, 19.0), (9.0, 18.0));
        }
        Icon::Line => line((5.0, 18.0), (18.0, 5.0)),
        Icon::Arrow => {
            line((4.0, 18.0), (18.0, 4.0));
            line((11.0, 4.0), (18.0, 4.0));
            line((18.0, 4.0), (18.0, 11.0));
        }
        Icon::Rectangle => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.0, 6.0), p(18.0, 17.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Highlighter => {
            painter.line_segment([p(7.0, 15.0), p(16.0, 6.0)], Stroke::new(5.0_f32, color));
            line((5.0, 19.0), (18.0, 19.0));
        }
        Icon::Text => {
            line((5.0, 5.0), (17.0, 5.0));
            line((11.0, 5.0), (11.0, 18.0));
            line((8.0, 18.0), (14.0, 18.0));
        }
        Icon::AlignLeft | Icon::AlignCenter | Icon::AlignRight => {
            for (row, width) in [14.0, 9.0, 14.0, 9.0].into_iter().enumerate() {
                let x = match icon {
                    Icon::AlignCenter => 11.0 - width * 0.5,
                    Icon::AlignRight => 18.0 - width,
                    _ => 4.0,
                };
                let y = 5.0 + row as f32 * 4.0;
                line((x, y), (x + width, y));
            }
        }
        Icon::Ocr => {
            for (a, b) in [
                ((4.0, 8.0), (4.0, 4.0)),
                ((4.0, 4.0), (8.0, 4.0)),
                ((14.0, 4.0), (18.0, 4.0)),
                ((18.0, 4.0), (18.0, 8.0)),
                ((4.0, 14.0), (4.0, 18.0)),
                ((4.0, 18.0), (8.0, 18.0)),
                ((14.0, 18.0), (18.0, 18.0)),
                ((18.0, 18.0), (18.0, 14.0)),
            ] {
                line(a, b);
            }
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "T",
                FontId::proportional(12.0),
                color,
            );
        }
        Icon::Copy | Icon::Duplicate => {
            painter.rect_stroke(
                Rect::from_min_max(p(8.0, 7.0), p(18.0, 18.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            line((5.0, 14.0), (4.0, 14.0));
            line((4.0, 14.0), (4.0, 3.0));
            line((4.0, 3.0), (14.0, 3.0));
        }
        Icon::Save => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.0, 3.0), p(18.0, 19.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(7.0, 3.0), p(14.0, 9.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(7.0, 13.0), p(15.0, 19.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Undo | Icon::Redo => {
            let flip = matches!(icon, Icon::Redo);
            let q = |x: f32, y: f32| p(if flip { 22.0 - x } else { x }, y);
            painter.add(egui::Shape::line(
                vec![q(18.0, 17.0), q(18.0, 11.0), q(15.0, 7.0), q(6.0, 7.0)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![q(10.0, 3.0), q(6.0, 7.0), q(10.0, 11.0)],
                stroke,
            ));
        }
        Icon::Close | Icon::Delete => {
            line((6.0, 6.0), (16.0, 16.0));
            line((16.0, 6.0), (6.0, 16.0));
        }
    }
}

fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(242, 244, 247))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(193, 198, 207)))
        .inner_margin(3.0)
}
fn color_image(image: &RgbaImage) -> ColorImage {
    crate::memory_profile::within(crate::memory_profile::Part::TextureCpu, || {
        ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        )
    })
}

fn primary_release_position(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        })
    })
}

struct NotePreview {
    note: TextNote,
    texture: TextureHandle,
    size: Vec2,
}

const OCR_PANEL_WIDTH: f32 = 252.0;
struct MarkPreview {
    mark: Mark,
    texture: TextureHandle,
    size: Vec2,
    origin: Vec2,
    raster: Option<stroke_preview::Raster>,
}
enum Drag {
    Select(Pos2, Option<Rect>),
    TextBox(Pos2, Rect),
    Resize(usize, Pos2, Rect),
    Region(Pos2, Rect),
    Note(usize, Pos2, [f32; 2]),
    Drawing(usize),
}

#[derive(Clone, Copy)]
enum TextFrameDrag {
    Move(usize, Pos2, Rect),
    Resize(usize, usize, Pos2, Rect),
}

enum RecognitionReply {
    Text(Result<ocr::Recognition, String>),
    Qr(Vec<qr::Code>),
    Translation(u64, Result<String, String>),
}

type OcrReply = (u64, RecognitionReply);

#[derive(Clone, Copy)]
struct OcrDrag {
    start: Pos2,
    offset: Vec2,
}

fn palette_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("palette")
}

pub struct ScreenText {
    document: Document,
    fonts: Fonts,
    background: TextureHandle,
    notes: Vec<NotePreview>,
    marks: Vec<MarkPreview>,
    selection: Option<Rect>,
    selection_before_detach: Option<Rect>,
    tool: Tool,
    drag: Option<Drag>,
    text_frame_drag: Option<TextFrameDrag>,
    selected_note: Option<usize>,
    template: TextNote,
    ink: [u8; 4],
    width: f32,
    highlighter_width: f32,
    brush_cursor: Option<BrushCursor>,
    settings: Settings,
    live: bool,
    mouse_passthrough: bool,
    escape_enabled: bool,
    start_live: bool,
    show_text_settings: bool,
    focus_editor: bool,
    languages: Vec<ocr::OcrLanguage>,
    language: usize,
    ocr_busy: bool,
    ocr_text: String,
    ocr_error: Option<String>,
    qr_codes: Vec<qr::Code>,
    qr_selected: Option<usize>,
    qr_busy: bool,
    show_ocr: bool,
    ocr_selection: TextSelection,
    ocr_origin: Pos2,
    ocr_drag: Option<OcrDrag>,
    ocr_edit: bool,
    translation: translation::State,
    translation_language: usize,
    translation_expanded: bool,
    ocr_request: u64,
    sender: mpsc::Sender<OcrReply>,
    receiver: mpsc::Receiver<OcrReply>,
    window: NativeWindow,
    capture_input: Option<CaptureInput>,
    finish_next_frame: bool,
    copy_notification: Option<bool>,
    error: Option<String>,
    demo: bool,
    presentation: Option<Presentation>,
    palette_size: Vec2,
    palette_rect: Option<Rect>,
    palette_position: Option<Pos2>,
    palette_selection: Option<Rect>,
    last_manual_palette_position: Option<Pos2>,
    capture_origin: Vec2,
    monitor_rects: Vec<[i32; 4]>,
    palette_dragging: bool,
    color_editor: Option<ColorTarget>,
    text_input_rect: Option<Rect>,
    #[cfg(test)]
    ocr_controls_rect: Option<Rect>,
    #[cfg(test)]
    palette_grip: Option<Rect>,
    #[cfg(test)]
    move_button: Option<Rect>,
    #[cfg(test)]
    pointer_button: Option<Rect>,
    #[cfg(test)]
    pen_button: Option<Rect>,
    #[cfg(test)]
    ink_button: Option<Rect>,
    #[cfg(test)]
    text_button: Option<Rect>,
    #[cfg(test)]
    undo_button: Option<(Rect, bool)>,
    #[cfg(test)]
    redo_button: Option<(Rect, bool)>,
    #[cfg(test)]
    text_controls_rect: Option<Rect>,
    #[cfg(test)]
    text_input_galley_size: Option<Vec2>,
    #[cfg(test)]
    qr_open_button: Option<Rect>,
    #[cfg(test)]
    detach_button: Option<Rect>,
    #[cfg(test)]
    translate_button: Option<(Rect, bool)>,
    #[cfg(test)]
    translation_toggle_button: Option<Rect>,
    #[cfg(test)]
    translation_copy_button: Option<Rect>,
}

impl ScreenText {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        capture: Capture,
        fonts: Fonts,
        languages: Vec<ocr::OcrLanguage>,
        demo: bool,
        capture_input: CaptureInput,
        owner: NativeWindow,
    ) -> anyhow::Result<Self> {
        let ctx = &cc.egui_ctx;
        let handle = match cc.window_handle().expect("Overlay window").as_raw() {
            RawWindowHandle::Win32(handle) => handle.hwnd.get(),
            _ => unreachable!(),
        };
        let window = NativeWindow(handle);
        let presentation = Presentation::prepare(owner, window, &capture)?;
        let mut app = Self::create(ctx, capture, fonts, languages, demo, window);
        app.settings = Settings::load()?;
        if !demo {
            app.monitor_rects = crate::native::monitor_rects();
        }
        app.start_live = std::env::args().any(|argument| argument == "--detach");
        capture_input.attach(ctx);
        app.capture_input = Some(capture_input);
        app.brush_cursor = Some(BrushCursor::new(window)?);
        app.presentation = Some(presentation);
        ctx.request_repaint();
        Ok(app)
    }

    fn create(
        ctx: &egui::Context,
        capture: Capture,
        fonts: Fonts,
        languages: Vec<ocr::OcrLanguage>,
        demo: bool,
        window: NativeWindow,
    ) -> Self {
        let definitions =
            crate::memory_profile::within(crate::memory_profile::Part::FontDefinitions, || {
                let mut definitions = FontDefinitions::default();
                for (index, face) in fonts.0.iter().enumerate() {
                    for (suffix, bytes) in [("", &face.bytes), ("-bold", &face.bold_bytes)] {
                        let key = format!("note-{index}{suffix}");
                        definitions
                            .font_data
                            .insert(key.clone(), FontData::from_owned(bytes.clone()).into());
                        definitions
                            .families
                            .insert(FontFamily::Name(key.clone().into()), vec![key]);
                    }
                }
                definitions
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "note-0".into());
                definitions
            });
        ctx.set_fonts(definitions);
        crate::memory_profile::mark("egui_font_definitions_ready");
        ctx.set_theme(egui::Theme::Light);
        ctx.style_mut(|style| {
            style.animation_time = 0.0;
            style.spacing.item_spacing = Vec2::splat(2.0);
            style.spacing.button_padding = Vec2::new(5.0, 3.0);
            style.spacing.interact_size = Vec2::splat(22.0);
        });
        let background = ctx.load_texture(
            "desktop",
            color_image(&capture.image),
            TextureOptions::NEAREST,
        );
        crate::memory_profile::mark("desktop_texture_queued");
        let language = languages
            .iter()
            .position(|l| l.tag.starts_with("ru"))
            .unwrap_or(0);
        let (sender, receiver) = mpsc::channel();
        let capture_origin = Vec2::new(capture.x as f32, capture.y as f32);
        Self {
            document: Document::new(capture.image),
            fonts,
            background,
            notes: Vec::new(),
            marks: Vec::new(),
            selection: None,
            selection_before_detach: None,
            tool: Tool::Move,
            drag: None,
            text_frame_drag: None,
            selected_note: None,
            template: TextNote {
                size: 24.0,
                color: [244, 37, 48, 255],
                background: None,
                ..Default::default()
            },
            ink: [244, 37, 48, 255],
            width: 3.0,
            highlighter_width: 18.0,
            brush_cursor: None,
            settings: Settings::default(),
            live: false,
            mouse_passthrough: false,
            escape_enabled: true,
            start_live: false,
            show_text_settings: false,
            focus_editor: false,
            languages,
            language,
            ocr_busy: false,
            ocr_text: String::new(),
            ocr_error: None,
            qr_codes: Vec::new(),
            qr_selected: None,
            qr_busy: false,
            show_ocr: false,
            ocr_selection: TextSelection::default(),
            ocr_origin: Pos2::ZERO,
            ocr_drag: None,
            ocr_edit: false,
            translation: translation::State::default(),
            translation_language: 0,
            translation_expanded: false,
            ocr_request: 0,
            sender,
            receiver,
            window,
            capture_input: None,
            finish_next_frame: false,
            copy_notification: None,
            error: None,
            demo,
            presentation: None,
            palette_size: Vec2::new(288.0, 54.0),
            palette_rect: None,
            palette_position: None,
            palette_selection: None,
            last_manual_palette_position: None,
            capture_origin,
            monitor_rects: Vec::new(),
            palette_dragging: false,
            color_editor: None,
            text_input_rect: None,
            #[cfg(test)]
            ocr_controls_rect: None,
            #[cfg(test)]
            palette_grip: None,
            #[cfg(test)]
            move_button: None,
            #[cfg(test)]
            pointer_button: None,
            #[cfg(test)]
            pen_button: None,
            #[cfg(test)]
            ink_button: None,
            #[cfg(test)]
            text_button: None,
            #[cfg(test)]
            undo_button: None,
            #[cfg(test)]
            redo_button: None,
            #[cfg(test)]
            text_controls_rect: None,
            #[cfg(test)]
            text_input_galley_size: None,
            #[cfg(test)]
            qr_open_button: None,
            #[cfg(test)]
            detach_button: None,
            #[cfg(test)]
            translate_button: None,
            #[cfg(test)]
            translation_toggle_button: None,
            #[cfg(test)]
            translation_copy_button: None,
        }
    }

    fn scale(&self, screen: Rect) -> f32 {
        screen.width() / self.document.base.width() as f32
    }
    fn image_point(&self, point: Pos2, screen: Rect) -> [f32; 2] {
        let p = (point - screen.min) / self.scale(screen);
        [p.x, p.y]
    }
    fn crop_bounds(&self, screen: Rect) -> Option<(u32, u32, u32, u32)> {
        let selection = self.selection?.intersect(screen);
        let scale = self.scale(screen);
        let x = ((selection.left() - screen.left()) / scale)
            .round()
            .clamp(0.0, self.document.base.width() as f32) as u32;
        let y = ((selection.top() - screen.top()) / scale)
            .round()
            .clamp(0.0, self.document.base.height() as f32) as u32;
        let right = ((selection.right() - screen.left()) / scale)
            .round()
            .clamp(x as f32, self.document.base.width() as f32) as u32;
        let bottom = ((selection.bottom() - screen.top()) / scale)
            .round()
            .clamp(y as f32, self.document.base.height() as f32) as u32;
        (right > x && bottom > y).then_some((x, y, right - x, bottom - y))
    }
    fn output(&self, screen: Rect) -> Option<RgbaImage> {
        let (x, y, w, h) = self.crop_bounds(screen)?;
        Some(image::imageops::crop_imm(&self.document.flatten(&self.fonts), x, y, w, h).to_image())
    }

    fn output_for_action(&mut self, ctx: &egui::Context, screen: Rect) -> Option<RgbaImage> {
        let full_screen = self.live;
        if !self.freeze_live(ctx) {
            return None;
        }
        if full_screen {
            Some(self.document.flatten(&self.fonts))
        } else {
            self.output(screen)
        }
    }

    fn toggle_detach(&mut self, ctx: &egui::Context, screen: Rect) {
        self.color_editor = None;
        // Keep the control the user just clicked under the pointer while the
        // canvas switches between a crop and the live desktop.
        if let Some(rect) = self.palette_rect {
            self.palette_position.get_or_insert(rect.min);
        }
        if self.live {
            self.freeze_live(ctx);
        } else if self.selection.is_some() {
            // Live drawing covers the desktop, independent of the crop that
            // was selected in the frozen editor before entering this mode.
            self.selection_before_detach = self.selection;
            self.selection = Some(screen);
            self.select_tool(Tool::Pointer);
            self.drag = None;
            self.text_frame_drag = None;
            self.focus_editor = false;
            ctx.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
            self.live = true;
            ctx.request_repaint();
        }
    }

    fn finish_live(&mut self, ctx: &egui::Context, image: RgbaImage) -> anyhow::Result<()> {
        if image.dimensions() != self.document.base.dimensions() {
            anyhow::bail!("Размер экрана изменился. Начните новый захват.");
        }
        if let Some(input) = &self.capture_input {
            input.set_escape_enabled(true)?;
        }
        self.escape_enabled = true;
        self.document.base = image;
        self.background
            .set(color_image(&self.document.base), TextureOptions::NEAREST);
        self.live = false;
        if self.tool == Tool::Pointer {
            self.select_tool(Tool::Move);
        }
        self.selection = self.selection_before_detach.take().or(self.selection);
        self.palette_selection = None;
        ctx.request_repaint();
        Ok(())
    }

    fn freeze_live(&mut self, ctx: &egui::Context) -> bool {
        if !self.live {
            return true;
        }
        let snapshot = match &self.presentation {
            Some(presentation) => presentation.snapshot(self.settings.include_cursor),
            None => Ok(self.document.base.clone()),
        };
        match snapshot.and_then(|image| self.finish_live(ctx, image)) {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(format!("Не удалось заморозить экран: {error:#}"));
                false
            }
        }
    }

    fn sync_live_input(&mut self, ctx: &egui::Context) {
        let passthrough = self.live && self.tool == Tool::Pointer;
        let escape_enabled = !passthrough || self.color_editor.is_some();
        if escape_enabled != self.escape_enabled {
            if let Some(input) = &self.capture_input
                && let Err(error) = input.set_escape_enabled(escape_enabled)
            {
                self.error = Some(format!("Не удалось переключить управление: {error:#}"));
                return;
            }
            self.escape_enabled = escape_enabled;
        }
        if passthrough == self.mouse_passthrough {
            return;
        }
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::MousePassthrough(passthrough),
        );
        if let Some(presentation) = &self.presentation {
            presentation.focus_drawing(!passthrough);
        }
        self.mouse_passthrough = passthrough;
        ctx.request_repaint();
    }
    fn copy(&mut self, ctx: &egui::Context, screen: Rect) {
        if let Some(image) = self.output_for_action(ctx, screen) {
            if self.settings.autosave
                && self.settings.autosave_when == AutosaveWhen::Copy
                && let Err(error) = settings::save_screenshot(&image, &self.settings.save_directory)
            {
                self.error = Some(format!(
                    "Не удалось автоматически сохранить снимок: {error:#}"
                ));
                return;
            }
            if self.window.0 == 0 {
                // Windowless egui clients collect platform commands themselves.
                ctx.copy_image(color_image(&image));
            } else if let Err(error) = crate::clipboard::copy_image(&image) {
                self.error = Some(format!("{error:#}"));
                return;
            } else if self.settings.notify_copy {
                self.copy_notification = Some(false);
            }
            self.finish_next_frame = true;
            ctx.request_repaint();
        }
    }
    fn close(&self, ctx: &egui::Context) {
        if let Some(presentation) = &self.presentation {
            presentation.hide();
        }
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        ctx.send_viewport_cmd_to(palette_id(), egui::ViewportCommand::Close);
    }
    fn save(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(image) = self.output_for_action(ctx, screen) else {
            return;
        };
        if self.settings.autosave {
            match settings::save_screenshot(&image, &self.settings.save_directory) {
                Ok(_) => self.close(ctx),
                Err(error) => self.error = Some(format!("Не удалось сохранить: {error:#}")),
            }
            return;
        }
        let suspended = match self
            .capture_input
            .as_ref()
            .map(CaptureInput::suspend)
            .transpose()
        {
            Ok(suspended) => suspended,
            Err(error) => {
                self.error = Some(format!("Не удалось передать ввод диалогу: {error}"));
                return;
            }
        };
        let path = rfd::FileDialog::new()
            .set_parent(&self.window)
            .add_filter("PNG", &["png"])
            .set_directory(&self.settings.save_directory)
            .set_file_name("screenshot.png")
            .save_file();
        drop(suspended);
        if let Some(path) = path {
            match image.save_with_format(path.with_extension("png"), image::ImageFormat::Png) {
                Ok(()) => self.close(ctx),
                Err(error) => self.error = Some(format!("Не удалось сохранить: {error}")),
            }
        }
    }
    fn recognize(&mut self, ctx: &egui::Context, screen: Rect) {
        if !self.freeze_live(ctx) {
            return;
        }
        let Some((x, y, w, h)) = self.crop_bounds(screen) else {
            return;
        };
        let language = self.languages.get(self.language).map(|l| l.tag.clone());
        self.select_tool(Tool::Move);
        self.drag = None;
        self.text_frame_drag = None;
        ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        self.ocr_request += 1;
        let request = self.ocr_request;
        self.ocr_busy = true;
        self.qr_busy = true;
        self.show_ocr = true;
        self.ocr_text.clear();
        self.ocr_error = None;
        self.ocr_selection = TextSelection::default();
        self.ocr_origin = Pos2::new(x as f32, y as f32);
        self.ocr_drag = None;
        self.ocr_edit = false;
        let image = image::imageops::crop_imm(&self.document.base, x, y, w, h).to_image();
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let codes = qr::recognize(&image);
            let _ = sender.send((request, RecognitionReply::Qr(codes)));
            ctx.request_repaint();
            let result = match language {
                Some(language) => ocr::recognize_words(&image, &language)
                    .map_err(|error| format!("{error:#}")),
                None => Err("Для распознавания текста установите компонент OCR нужного языка в параметрах Windows. QR-коды читаются без него.".into()),
            };
            let _ = sender.send((request, RecognitionReply::Text(result)));
            ctx.request_repaint();
        });
    }
    fn undo(&mut self, redo: bool) {
        if redo {
            self.document.redo();
        } else {
            self.document.undo();
        }
        self.selected_note = self
            .selected_note
            .filter(|index| *index < self.document.notes.len());
        self.show_text_settings &= self.selected_note.is_some();
        self.focus_editor = false;
    }
    fn select_tool(&mut self, tool: Tool) {
        self.color_editor = None;
        self.close_ocr();
        self.tool = tool;
        self.show_text_settings = tool == Tool::Text;
        if tool != Tool::Text {
            self.selected_note = None;
        }
    }

    fn close_ocr(&mut self) {
        self.translation_expanded = false;
        self.translation.sync(None);
        self.show_ocr = false;
        self.ocr_busy = false;
        self.qr_busy = false;
        self.qr_codes.clear();
        self.qr_selected = None;
        self.ocr_error = None;
        self.ocr_edit = false;
        self.ocr_drag = None;
        self.ocr_selection = TextSelection::default();
        self.ocr_request += 1; // Ignore a worker that finishes after leaving OCR.
    }

    fn copy_ocr_selection(&mut self, ctx: &egui::Context) {
        let text = self
            .qr_selected
            .and_then(|index| self.qr_codes.get(index))
            .map(|code| code.text.clone())
            .or_else(|| self.ocr_selection.selected_text());
        if let Some(text) = text {
            self.copy_text(ctx, &text);
        }
    }

    fn copy_text(&mut self, ctx: &egui::Context, text: &str) {
        if self.window.0 == 0 {
            ctx.copy_text(text.to_owned());
        } else if let Err(error) = crate::clipboard::copy_text(text) {
            self.error = Some(format!("{error:#}"));
            return;
        } else if self.settings.notify_copy {
            self.copy_notification = Some(true);
        }
        self.finish_next_frame = true;
        ctx.request_repaint();
    }

    fn translation_input(&self) -> Option<translation::Input> {
        if !self.show_ocr || self.qr_selected.is_some() || self.ocr_busy || self.ocr_error.is_some()
        {
            return None;
        }
        let text = if self.ocr_edit {
            self.ocr_text.clone()
        } else {
            self.ocr_selection
                .selected_text()
                .unwrap_or_else(|| self.ocr_text.clone())
        };
        (!text.trim().is_empty()).then(|| translation::Input {
            text,
            target: translation::LANGUAGES[self.translation_language].0,
        })
    }

    fn start_translation(&mut self, ctx: &egui::Context) {
        self.translation.sync(self.translation_input());
        let Some((job, input)) = self.translation.start() else {
            return;
        };
        let request = self.ocr_request;
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = translation::translate(&input).map_err(|error| format!("{error:#}"));
            let _ = sender.send((request, RecognitionReply::Translation(job, result)));
            ctx.request_repaint();
        });
    }

    fn translation_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.translation_expanded {
            return;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("На");
            egui::ComboBox::from_id_salt("translation-language")
                .width(100.0)
                .truncate()
                .selected_text(translation::LANGUAGES[self.translation_language].1)
                .show_ui(ui, |ui| {
                    for (index, (_, name)) in translation::LANGUAGES.iter().enumerate() {
                        ui.selectable_value(&mut self.translation_language, index, *name);
                    }
                });
            self.translation.sync(self.translation_input());
            let enabled = self.translation.input.is_some() && !self.translation.busy;
            let response = ui
                .add_enabled(enabled, egui::Button::new("Перевести"))
                .on_hover_text(if self.ocr_edit {
                    "Отправить исправленный текст в Google Translate"
                } else if self.ocr_selection.range().is_some() {
                    "Отправить выделенный текст в Google Translate"
                } else {
                    "Отправить весь распознанный текст в Google Translate"
                });
            #[cfg(test)]
            {
                self.translate_button = Some((response.rect, enabled));
            }
            if response.clicked() {
                self.start_translation(ctx);
            }
            let response = ui
                .add_enabled_ui(self.translation.result.is_some(), |ui| {
                    icon_button(ui, Icon::Copy, false, "Копировать перевод")
                })
                .inner;
            #[cfg(test)]
            {
                self.translation_copy_button =
                    self.translation.result.as_ref().map(|_| response.rect);
            }
            if response.clicked()
                && let Some(result) = &self.translation.result
            {
                let text = result.clone();
                self.copy_text(ctx, &text);
            }
        });
        if self.translation.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Переводим…");
            });
        } else if let Some(error) = &self.translation.error {
            ui.small(error);
            if ui.button("Открыть Google Translate").clicked()
                && let Some(input) = &self.translation.input
            {
                ctx.open_url(egui::OpenUrl::new_tab(translation::browser_url(input)));
                self.finish_next_frame = true;
                ctx.request_repaint();
            }
        } else if let Some(result) = &self.translation.result {
            let mut text = result.as_str();
            egui::ScrollArea::vertical()
                .id_salt("translation-result")
                .max_height(84.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .desired_width(OCR_PANEL_WIDTH)
                            .desired_rows(1),
                    );
                });
        }
    }

    fn select_qr(&mut self, index: usize) {
        if index < self.qr_codes.len() {
            self.translation_expanded = false;
            self.qr_selected = Some(index);
            self.ocr_selection.clear();
            self.ocr_drag = None;
            self.ocr_edit = false;
        }
    }

    fn qr_bounds(&self, code: &qr::Code) -> Rect {
        let [x, y, width, height] = code.bounds;
        Rect::from_min_size(self.ocr_origin + Vec2::new(x, y), Vec2::new(width, height))
    }

    fn qr_at(&self, point: Pos2) -> Option<usize> {
        self.qr_codes
            .iter()
            .position(|code| self.qr_bounds(code).contains(point))
    }
    fn checkpoint(&mut self) {
        self.document.checkpoint(self.document.snapshot());
    }
    fn add_note(&mut self, point: [f32; 2]) {
        let mut note = self.template.clone();
        note.x = point[0];
        note.y = point[1];
        note.text.clear();
        note.box_size = None;
        note.color = self.ink;
        self.document.notes.push(note);
        self.selected_note = Some(self.document.notes.len() - 1);
        self.show_text_settings = true;
        self.focus_editor = true;
    }

    fn discard_empty_notes(&mut self, ctx: &egui::Context) {
        // Keep only the field currently being edited. Settings and resize drags
        // are part of editing, even when the TextEdit itself does not have focus.
        let editing = self
            .selected_note
            .filter(|_| self.show_text_settings && self.selection.is_some());
        for index in (0..self.document.notes.len()).rev() {
            if !self.document.notes[index].is_empty() || editing == Some(index) {
                continue;
            }
            self.document.notes.remove(index);
            if index < self.notes.len() {
                self.notes.remove(index);
            }
            let remap = |selected: usize| {
                (selected != index).then_some(selected - usize::from(selected > index))
            };
            self.selected_note = self.selected_note.and_then(remap);
            if let Some(Drag::Note(selected, _, _)) = &mut self.drag {
                if let Some(mapped) = remap(*selected) {
                    *selected = mapped;
                } else {
                    self.drag = None;
                }
            }
            if let Some(drag) = &mut self.text_frame_drag {
                let selected = match drag {
                    TextFrameDrag::Move(selected, ..) | TextFrameDrag::Resize(selected, ..) => {
                        selected
                    }
                };
                if let Some(mapped) = remap(*selected) {
                    *selected = mapped;
                } else {
                    self.text_frame_drag = None;
                }
            }
            if self.selected_note.is_none() {
                self.show_text_settings = false;
                self.focus_editor = false;
                self.text_input_rect = None;
            }
            ctx.request_repaint();
        }
    }

    fn sync_previews(&mut self, ctx: &egui::Context) {
        let inline = self.inline_note();
        self.notes.truncate(self.document.notes.len());
        for (index, note) in self.document.notes.iter().enumerate() {
            // The active text field is already rendered by egui. Build its export
            // raster when it becomes a canvas annotation again, not on every keystroke.
            if inline == Some(index) && index < self.notes.len() {
                continue;
            }
            let mut style = note.clone();
            style.x = 0.0;
            style.y = 0.0;
            if self.notes.get(index).is_some_and(|p| p.note == style) {
                continue;
            }
            let image = style.rasterize(&self.fonts);
            let size = Vec2::new(image.width() as f32, image.height() as f32);
            if let Some(preview) = self.notes.get_mut(index) {
                preview
                    .texture
                    .set(color_image(&image), TextureOptions::LINEAR);
                preview.note = style;
                preview.size = size;
            } else {
                self.notes.push(NotePreview {
                    note: style,
                    size,
                    texture: ctx.load_texture(
                        format!("note-{index}"),
                        color_image(&image),
                        TextureOptions::LINEAR,
                    ),
                });
            }
        }
        self.marks.truncate(self.document.marks.len());
        for (index, mark) in self.document.marks.iter().enumerate() {
            let active = matches!(self.drag, Some(Drag::Drawing(drawing)) if drawing == index)
                && matches!(mark.kind, MarkKind::Pen | MarkKind::Highlighter);
            if self.marks.get(index).is_some_and(|p| p.mark == *mark) {
                if !active {
                    self.marks[index].raster = None;
                }
                continue;
            }
            let mut raster = self
                .marks
                .get_mut(index)
                .and_then(|preview| preview.raster.take());
            if active || raster.is_some() {
                let change = if let Some(raster) = &mut raster {
                    raster.update(&self.marks[index].mark, mark)
                } else {
                    raster = Some(stroke_preview::Raster::new(mark));
                    stroke_preview::Change::Full
                };
                let rendered = raster.as_ref().unwrap();
                let size = Vec2::new(
                    rendered.image.width() as f32,
                    rendered.image.height() as f32,
                );
                let origin = Vec2::from(rendered.origin);
                if let Some(preview) = self.marks.get_mut(index) {
                    match change {
                        stroke_preview::Change::Full => preview
                            .texture
                            .set(color_image(&rendered.image), TextureOptions::LINEAR),
                        stroke_preview::Change::Partial([x, y, width, height]) => {
                            let patch =
                                image::imageops::crop_imm(&rendered.image, x, y, width, height)
                                    .to_image();
                            preview.texture.set_partial(
                                [x as usize, y as usize],
                                color_image(&patch),
                                TextureOptions::LINEAR,
                            );
                        }
                    }
                    preview.mark = mark.clone();
                    preview.size = size;
                    preview.origin = origin;
                    preview.raster = if active { raster } else { None };
                } else {
                    self.marks.push(MarkPreview {
                        mark: mark.clone(),
                        size,
                        origin,
                        texture: ctx.load_texture(
                            format!("mark-{index}"),
                            color_image(&rendered.image),
                            TextureOptions::LINEAR,
                        ),
                        raster: if active { raster } else { None },
                    });
                }
                continue;
            }
            let (image, origin) = mark.rasterize();
            let size = Vec2::new(image.width() as f32, image.height() as f32);
            let origin = Vec2::from(origin);
            if let Some(preview) = self.marks.get_mut(index) {
                preview
                    .texture
                    .set(color_image(&image), TextureOptions::LINEAR);
                preview.mark = mark.clone();
                preview.size = size;
                preview.origin = origin;
            } else {
                self.marks.push(MarkPreview {
                    mark: mark.clone(),
                    size,
                    origin,
                    raster: None,
                    texture: ctx.load_texture(
                        format!("mark-{index}"),
                        color_image(&image),
                        TextureOptions::LINEAR,
                    ),
                });
            }
        }
    }

    fn note_at(&self, point: Pos2, screen: Rect) -> Option<usize> {
        let scale = self.scale(screen);
        self.document
            .notes
            .iter()
            .zip(&self.notes)
            .enumerate()
            .rev()
            .find_map(|(index, (note, preview))| {
                if note.is_empty() {
                    return None;
                }
                Rect::from_min_size(
                    screen.min + Vec2::new(note.x, note.y) * scale,
                    preview.size * scale,
                )
                .contains(point)
                .then_some(index)
            })
    }

    fn begin_drag(&mut self, point: Pos2, screen: Rect) {
        if self.tool == Tool::Pointer {
            return;
        }
        if let Some(selection) = self.selection {
            if self.tool == Tool::Move
                && !self.live
                && let Some(handle) = layout::resize_handle_at(selection, point)
            {
                self.drag = Some(Drag::Resize(handle, point, selection));
                return;
            }
            if matches!(self.tool, Tool::Move | Tool::Text)
                && let Some(index) = self.note_at(point, screen)
            {
                self.checkpoint();
                self.selected_note = Some(index);
                let note = &self.document.notes[index];
                self.ink = note.color;
                self.drag = Some(Drag::Note(index, point, [note.x, note.y]));
                return;
            }
            // Once a crop exists, annotation tools use the entire desktop.
            // Only the Move tool can move or replace the crop itself.
            if self.tool != Tool::Move || selection.contains(point) {
                match self.tool {
                    Tool::Move => {
                        self.selected_note = None;
                        self.show_text_settings = false;
                        if !self.live {
                            self.drag = Some(Drag::Region(point, selection));
                        }
                    }
                    Tool::Text => {
                        self.selected_note = None;
                        self.show_text_settings = false;
                        self.focus_editor = false;
                        self.drag = Some(Drag::TextBox(point, Rect::from_two_pos(point, point)));
                    }
                    tool => {
                        self.checkpoint();
                        let point = self.image_point(point, screen);
                        let kind = match tool {
                            Tool::Pen => MarkKind::Pen,
                            Tool::Line => MarkKind::Line,
                            Tool::Arrow => MarkKind::Arrow,
                            Tool::Rectangle => MarkKind::Rectangle,
                            Tool::Highlighter => MarkKind::Highlighter,
                            _ => unreachable!(),
                        };
                        let mut color = self.ink;
                        let width = if tool == Tool::Highlighter {
                            color[3] = 75;
                            self.highlighter_width
                        } else {
                            self.width
                        };
                        self.document.marks.push(Mark {
                            kind,
                            points: vec![point],
                            width,
                            color,
                        });
                        self.drag = Some(Drag::Drawing(self.document.marks.len() - 1));
                    }
                }
                return;
            }
        }
        // Detach has no crop to create, move or resize.
        if self.live {
            return;
        }
        let origin = self.selection;
        self.selection = Some(Rect::from_two_pos(point, point));
        self.selected_note = None;
        self.show_text_settings = false;
        self.show_ocr = false;
        self.drag = Some(Drag::Select(point, origin));
    }

    fn update_drag(&mut self, point: Pos2, screen: Rect) {
        let scale = self.scale(screen);
        let image_point = self.image_point(point, screen);
        match &self.drag {
            Some(Drag::Select(start, _)) => {
                self.selection = Some(Rect::from_two_pos(
                    *start,
                    point.clamp(screen.min, screen.max),
                ))
            }
            Some(Drag::TextBox(start, _)) => {
                self.drag = Some(Drag::TextBox(
                    *start,
                    Rect::from_two_pos(*start, point.clamp(screen.min, screen.max)),
                ));
            }
            Some(Drag::Resize(handle, start, origin)) => {
                self.selection = Some(layout::resize(*origin, *handle, point - *start, screen))
            }
            Some(Drag::Region(start, origin)) => {
                let delta = point - *start;
                let min = origin.min + delta;
                let min = Pos2::new(
                    min.x.clamp(screen.left(), screen.right() - origin.width()),
                    min.y.clamp(screen.top(), screen.bottom() - origin.height()),
                );
                self.selection = Some(Rect::from_min_size(min, origin.size()));
            }
            Some(Drag::Note(index, start, origin)) => {
                let delta = (point - *start) / scale;
                let note = &mut self.document.notes[*index];
                note.x = origin[0] + delta.x;
                note.y = origin[1] + delta.y;
            }
            Some(Drag::Drawing(index)) => {
                let mark = &mut self.document.marks[*index];
                if matches!(mark.kind, MarkKind::Pen | MarkKind::Highlighter) {
                    let last = mark.points.last().unwrap();
                    if (last[0] - image_point[0]).hypot(last[1] - image_point[1]) > 0.6 {
                        mark.points.push(image_point);
                    }
                } else if mark.points.len() == 1 {
                    mark.points.push(image_point);
                } else {
                    mark.points[1] = image_point;
                }
            }
            None => {}
        }
    }

    fn canvas_input(&mut self, ctx: &egui::Context, response: &egui::Response, screen: Rect) {
        let released_at = response
            .drag_stopped()
            .then(|| primary_release_position(ctx))
            .flatten();
        if let Some(point) = released_at.or_else(|| response.interact_pointer_pos()) {
            if response.drag_started() {
                let start = ctx
                    .input(|input| input.pointer.press_origin())
                    .unwrap_or(point);
                self.begin_drag(start, screen);
            }
            if response.dragged() || response.drag_stopped() {
                self.update_drag(point, screen);
            }
            if response.clicked() && self.selection.is_some() {
                if matches!(self.tool, Tool::Move | Tool::Text)
                    && let Some(index) = self.note_at(point, screen)
                {
                    self.selected_note = Some(index);
                    self.ink = self.document.notes[index].color;
                    if self.tool == Tool::Text || response.double_clicked() {
                        self.show_text_settings = true;
                        self.focus_editor = true;
                    }
                } else if matches!(self.tool, Tool::Pen | Tool::Highlighter) {
                    self.begin_drag(point, screen);
                    self.drag = None;
                    ctx.request_repaint();
                } else if self.tool == Tool::Text {
                    self.add_note(self.image_point(point, screen));
                } else {
                    self.selected_note = None;
                    self.show_text_settings = false;
                }
            }
        }
        if response.drag_stopped() {
            let selection_completed = matches!(self.drag, Some(Drag::Select(..)));
            if let Some(Drag::TextBox(_, bounds)) = self.drag.take() {
                self.add_note(self.image_point(bounds.min, screen));
                // A long press without stretching still behaves like a click.
                if bounds.width().max(bounds.height()) >= 4.0 {
                    let size = bounds.size().max(Vec2::new(48.0, 24.0)) / self.scale(screen);
                    self.document.notes[self.selected_note.unwrap()].box_size =
                        Some([size.x, size.y]);
                }
            }
            if self
                .selection
                .is_some_and(|r| r.width() < 2.0 || r.height() < 2.0)
            {
                self.selection = None;
            }
            if selection_completed
                && self.selection.is_some()
                && self.settings.autosave
                && self.settings.autosave_when == AutosaveWhen::Selection
                && let Some(image) = self.output(screen)
                && let Err(error) = settings::save_screenshot(&image, &self.settings.save_directory)
            {
                self.error = Some(format!(
                    "Не удалось автоматически сохранить снимок: {error:#}"
                ));
            }
        }
    }

    fn canvas(&mut self, ctx: &egui::Context, screen: Rect) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let immediate = self.selection.is_none()
                    || matches!(
                        self.tool,
                        Tool::Pen | Tool::Highlighter | Tool::Line | Tool::Arrow | Tool::Rectangle
                    );
                let sense = if immediate && !self.show_ocr {
                    Sense::drag()
                } else {
                    Sense::click_and_drag()
                };
                let (rect, response) = ui.allocate_exact_size(screen.size(), sense);
                if !self.show_ocr && !(self.live && self.tool == Tool::Pointer) {
                    self.canvas_input(ctx, &response, screen);
                }
                let crop_interaction = self.show_ocr && self.ocr_crop_input(ctx, &response, screen);
                // Render the state produced by this input, rather than last frame's state.
                self.sync_previews(ctx);
                let painter = ui.painter_at(rect);
                if !self.live {
                    painter.image(
                        self.background.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if self.live {
                    self.paint_annotations(&painter, screen);
                    if self.tool == Tool::Pointer {
                        return;
                    }
                } else if let Some(selection) = self.selection {
                    let shade = Color32::from_black_alpha(150);
                    for dim in [
                        Rect::from_min_max(screen.min, Pos2::new(screen.right(), selection.top())),
                        Rect::from_min_max(
                            Pos2::new(screen.left(), selection.bottom()),
                            screen.max,
                        ),
                        Rect::from_min_max(
                            Pos2::new(screen.left(), selection.top()),
                            Pos2::new(selection.left(), selection.bottom()),
                        ),
                        Rect::from_min_max(
                            Pos2::new(selection.right(), selection.top()),
                            Pos2::new(screen.right(), selection.bottom()),
                        ),
                    ] {
                        painter.rect_filled(dim, 0.0, shade);
                    }
                    self.paint_annotations(&painter, screen);
                    let corners = [
                        selection.left_top(),
                        selection.right_top(),
                        selection.right_bottom(),
                        selection.left_bottom(),
                        selection.left_top(),
                    ];
                    painter.add(egui::Shape::dashed_line(
                        &corners,
                        Stroke::new(1.0_f32, Color32::WHITE),
                        3.0,
                        3.0,
                    ));
                    for handle in layout::handles(selection) {
                        let bounds = Rect::from_center_size(handle, Vec2::splat(5.0));
                        painter.rect_filled(bounds, 0.0, Color32::from_rgb(45, 48, 53));
                        painter.rect_stroke(
                            bounds,
                            0.0,
                            Stroke::new(1.0_f32, Color32::WHITE),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if let Some((_, _, width, height)) = self.crop_bounds(screen) {
                        let text = format!("{width}×{height}");
                        let galley = painter.layout_no_wrap(
                            text,
                            FontId::proportional(11.0),
                            Color32::WHITE,
                        );
                        let size = galley.size() + Vec2::new(10.0, 5.0);
                        let position = layout::size_label_position(selection, size, screen);
                        let label = Rect::from_min_size(position, size);
                        painter.rect_filled(label, 3.0, Color32::from_black_alpha(220));
                        painter.galley(position + Vec2::new(5.0, 2.0), galley, Color32::WHITE);
                    }
                } else {
                    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                    self.paint_annotations(&painter, screen);
                }
                if self.show_ocr {
                    self.ocr_canvas(ctx, &response, &painter, screen, crop_interaction);
                    let point = ctx.input(|input| input.pointer.latest_pos());
                    if let Some(Drag::Resize(handle, start, origin)) = self.drag {
                        if let Some(point) = point {
                            ctx.set_cursor_icon(layout::resize_drag_cursor(
                                origin,
                                handle,
                                point - start,
                                screen,
                            ));
                        }
                    } else if matches!(self.drag, Some(Drag::Region(..))) {
                        ctx.set_cursor_icon(egui::CursorIcon::Move);
                    } else if matches!(self.drag, Some(Drag::Select(..))) {
                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                    } else if response.hovered()
                        && let Some(handle) =
                            point.and_then(|point| self.ocr_crop_handle_at(point, screen))
                    {
                        ctx.set_cursor_icon(layout::resize_cursor(handle));
                    } else if response.hovered()
                        && let Some(point) =
                            point.filter(|point| self.ocr_can_drag_crop_at(*point, screen))
                    {
                        ctx.set_cursor_icon(
                            if self.selection.is_some_and(|crop| crop.contains(point)) {
                                egui::CursorIcon::Move
                            } else {
                                egui::CursorIcon::Crosshair
                            },
                        );
                    }
                    return;
                }
                if let Some(Drag::TextBox(_, bounds)) = &self.drag {
                    let blue = Color32::from_rgb(80, 145, 240);
                    let corners = [
                        bounds.left_top(),
                        bounds.right_top(),
                        bounds.right_bottom(),
                        bounds.left_bottom(),
                        bounds.left_top(),
                    ];
                    painter.add(egui::Shape::dashed_line(
                        &corners,
                        Stroke::new(1.0_f32, blue),
                        3.0,
                        3.0,
                    ));
                    for point in layout::handles(*bounds) {
                        let marker = Rect::from_center_size(point, Vec2::splat(5.0));
                        painter.rect_filled(marker, 0.0, Color32::WHITE);
                        painter.rect_stroke(
                            marker,
                            0.0,
                            Stroke::new(1.0_f32, blue),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                } else if let Some(Drag::Resize(handle, start, origin)) = &self.drag
                    && let Some(point) = response
                        .interact_pointer_pos()
                        .or_else(|| ctx.input(|input| input.pointer.latest_pos()))
                {
                    ctx.set_cursor_icon(layout::resize_drag_cursor(
                        *origin,
                        *handle,
                        point - *start,
                        screen,
                    ));
                } else if response.hovered()
                    && let Some(point) = response.hover_pos()
                {
                    let handle = self
                        .selection
                        .filter(|_| self.tool == Tool::Move && !self.live)
                        .and_then(|selection| layout::resize_handle_at(selection, point));
                    let over_content = (!self.live
                        && self
                            .selection
                            .is_some_and(|selection| selection.contains(point)))
                        || self.note_at(point, screen).is_some();
                    let cursor = if let Some(handle) = handle {
                        layout::resize_cursor(handle)
                    } else if self.tool == Tool::Text && self.selection.is_some() {
                        egui::CursorIcon::Text
                    } else if self.tool == Tool::Move && over_content {
                        egui::CursorIcon::Move
                    } else if self.live && self.tool == Tool::Move {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::Crosshair
                    };
                    ctx.set_cursor_icon(cursor);
                }
            });
    }

    fn brush_radius(&self, screen: Rect) -> Option<f32> {
        if self.selection.is_none()
            || self.show_ocr
            || self.error.is_some()
            || !matches!(self.tool, Tool::Pen | Tool::Highlighter)
        {
            return None;
        }
        let width = match self.drag {
            Some(Drag::Drawing(index)) => self.document.marks[index].width,
            _ if self.tool == Tool::Highlighter => self.highlighter_width,
            _ => self.width,
        };
        Some(width * self.scale(screen) * 0.5)
    }

    fn sync_brush_cursor(&mut self, ctx: &egui::Context, screen: Rect) {
        let radius = self.brush_radius(screen);
        if let Some(cursor) = &mut self.brush_cursor {
            let layers = ctx.memory(|memory| memory.areas().visible_layer_ids());
            let excluded = layers
                .into_iter()
                .filter(|layer| layer.order != egui::Order::Background)
                .filter_map(|layer| {
                    egui::containers::AreaState::load(ctx, layer.id)
                        .filter(|area| area.interactable)
                        .map(|area| {
                            ctx.layer_transform_to_global(layer).unwrap_or_default() * area.rect()
                        })
                })
                .collect();
            cursor.update(radius, ctx.pixels_per_point(), excluded);
        }
    }

    fn consume_action(&self, input: &mut egui::InputState, action: Action) -> bool {
        self.settings
            .binding(action)
            .shortcut()
            .is_some_and(|shortcut| input.consume_shortcut(&shortcut))
    }

    fn action_help(&self, title: &str, action: Action) -> String {
        format!("{} ({})", title, self.settings.binding(action).label())
    }

    fn ocr_handles(&self, screen: Rect) -> Option<[Pos2; 2]> {
        let range = self.ocr_selection.range()?;
        let first = &self.ocr_selection.words[*range.start()];
        let last = &self.ocr_selection.words[*range.end()];
        let scale = self.scale(screen);
        Some([
            screen.min + first.bounds.left_bottom().to_vec2() * scale + Vec2::new(0.0, 7.0),
            screen.min + last.bounds.right_bottom().to_vec2() * scale + Vec2::new(0.0, 7.0),
        ])
    }

    fn ocr_handle_at(handles: Option<[Pos2; 2]>, point: Pos2) -> Option<usize> {
        handles.and_then(|handles| {
            handles
                .iter()
                .enumerate()
                .filter(|(_, handle)| {
                    handle.distance(point) <= 6.0
                        || Rect::from_min_max(
                            **handle - Vec2::new(3.0, 9.0),
                            **handle + Vec2::new(3.0, 1.0),
                        )
                        .contains(point)
                })
                .min_by(|(_, a), (_, b)| a.distance_sq(point).total_cmp(&b.distance_sq(point)))
                .map(|(index, _)| index)
        })
    }

    fn ocr_crop_handle_at(&self, point: Pos2, screen: Rect) -> Option<usize> {
        if self.live || Self::ocr_handle_at(self.ocr_handles(screen), point).is_some() {
            return None;
        }
        let selection = self.selection?;
        let handle = layout::resize_handle_at(selection, point)?;
        let marker = layout::handles(selection)[handle];
        let distance = point - marker;
        let over_marker = distance.x.abs() <= 6.0 && distance.y.abs() <= 6.0;
        let image_point = Pos2::ZERO + (point - screen.min) / self.scale(screen);
        if !over_marker
            && (self.ocr_selection.word_at(image_point).is_some()
                || self.qr_at(image_point).is_some())
        {
            return None;
        }
        Some(handle)
    }

    fn ocr_crop_input(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        screen: Rect,
    ) -> bool {
        let released = ctx.input(|input| input.pointer.primary_released());
        let point = primary_release_position(ctx)
            .or_else(|| response.interact_pointer_pos())
            .or_else(|| ctx.input(|input| input.pointer.latest_pos()));
        let pressed = response.is_pointer_button_down_on()
            && ctx.input(|input| input.pointer.primary_pressed());
        if (pressed || response.drag_started())
            && self.drag.is_none()
            && self.ocr_drag.is_none()
            && let Some(start) = ctx.input(|input| input.pointer.press_origin()).or(point)
            && let Some(origin) = self.selection
        {
            let drag = if let Some(handle) = self.ocr_crop_handle_at(start, screen) {
                Some(Drag::Resize(handle, start, origin))
            } else if response.drag_started() && self.ocr_can_drag_crop_at(start, screen) {
                Some(if origin.contains(start) {
                    Drag::Region(start, origin)
                } else {
                    Drag::Select(start, Some(origin))
                })
            } else {
                None
            };
            if let Some(drag) = drag {
                // Invalidate workers immediately, but recognize only once the gesture ends.
                self.close_ocr();
                self.show_ocr = true;
                self.ocr_busy = true;
                self.qr_busy = true;
                self.ocr_text.clear();
                self.drag = Some(drag);
            }
        }
        let origin = match self.drag {
            Some(
                Drag::Resize(_, _, origin)
                | Drag::Select(_, Some(origin))
                | Drag::Region(_, origin),
            ) => origin,
            _ => return false,
        };
        if let Some(point) = point {
            self.update_drag(point, screen);
        }
        if released || response.drag_stopped() {
            self.drag = None;
            if self
                .selection
                .is_none_or(|selection| selection.width() < 2.0 || selection.height() < 2.0)
            {
                self.selection = Some(origin);
            }
            self.recognize(ctx, screen);
        }
        true
    }

    fn ocr_can_drag_crop_at(&self, point: Pos2, screen: Rect) -> bool {
        let image_point = Pos2::ZERO + (point - screen.min) / self.scale(screen);
        !self.live
            && self.selection.is_some()
            && Self::ocr_handle_at(self.ocr_handles(screen), point).is_none()
            && self.ocr_selection.word_at(image_point).is_none()
            && self.qr_at(image_point).is_none()
    }

    fn ocr_canvas(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        painter: &egui::Painter,
        screen: Rect,
        crop_interaction: bool,
    ) {
        let scale = self.scale(screen);
        let released = ctx.input(|input| input.pointer.primary_released());
        let point = primary_release_position(ctx)
            .or_else(|| response.interact_pointer_pos())
            .or_else(|| response.hover_pos())
            .or_else(|| {
                self.ocr_drag
                    .is_some()
                    .then(|| ctx.input(|input| input.pointer.latest_pos()))
                    .flatten()
            });
        let handles = self.ocr_handles(screen);
        let handle_at = |point| Self::ocr_handle_at(handles, point);
        let image_point = |point: Pos2| Pos2::ZERO + (point - screen.min) / scale;
        let shift = ctx.input(|input| input.modifiers.shift);

        if !crop_interaction {
            let pressed = response.is_pointer_button_down_on()
                && ctx.input(|input| input.pointer.primary_pressed());
            if (pressed || response.drag_started()) && self.ocr_drag.is_none() {
                let start = ctx.input(|input| input.pointer.press_origin()).or(point);
                self.ocr_drag = None;
                if let Some(start) = start {
                    if let Some(handle) = handle_at(start)
                        && let Some(range) = self.ocr_selection.range()
                    {
                        let (moving, fixed) = if handle == 0 {
                            (*range.start(), *range.end())
                        } else {
                            (*range.end(), *range.start())
                        };
                        self.ocr_selection.select(fixed, false);
                        self.ocr_selection.select(moving, true);
                        let bounds = self.ocr_selection.words[moving].bounds;
                        let target = screen.min
                            + Vec2::new(
                                if handle == 0 {
                                    bounds.left()
                                } else {
                                    bounds.right()
                                },
                                bounds.center().y,
                            ) * scale;
                        self.ocr_drag = Some(OcrDrag {
                            start,
                            offset: start - target,
                        });
                    } else if let Some(index) = self.qr_at(image_point(start)) {
                        self.select_qr(index);
                    } else if let Some(word) = self.ocr_selection.word_at(image_point(start)) {
                        self.qr_selected = None;
                        self.ocr_selection.select(word, shift);
                        self.ocr_drag = Some(OcrDrag {
                            start,
                            offset: Vec2::ZERO,
                        });
                    } else {
                        self.qr_selected = None;
                        self.ocr_selection.clear();
                    }
                }
            }
            if let Some(drag) = self.ocr_drag
                && (ctx.input(|input| input.pointer.primary_down()) || released)
                && let Some(point) = point
                && point.distance(drag.start) > 1.0
                && let Some(word) = self
                    .ocr_selection
                    .nearest_word(image_point(point - drag.offset))
            {
                self.ocr_selection.select(word, true);
            }
            // A short word drag can still count as a click to egui. Pointer-down
            // already set its anchor; do not replace that range on release.
            if response.clicked()
                && self.ocr_drag.is_none()
                && let Some(point) = point
                && handle_at(point).is_none()
            {
                if let Some(index) = self.qr_at(image_point(point)) {
                    self.select_qr(index);
                } else if let Some(word) = self.ocr_selection.word_at(image_point(point)) {
                    self.qr_selected = None;
                    self.ocr_selection.select(word, shift);
                } else {
                    self.qr_selected = None;
                    self.ocr_selection.clear();
                }
            }
            if response.clicked() || response.drag_started() {
                // Clicking back on the screenshot leaves the optional text editor.
                ctx.memory_mut(|memory| {
                    if let Some(focused) = memory.focused() {
                        memory.surrender_focus(focused);
                    }
                });
            }
            if released {
                self.ocr_drag = None;
            }
        }

        let to_screen = |rect: Rect| {
            Rect::from_min_size(screen.min + rect.min.to_vec2() * scale, rect.size() * scale)
        };
        for (index, code) in self.qr_codes.iter().enumerate() {
            let rect = to_screen(self.qr_bounds(code));
            let selected = self.qr_selected == Some(index);
            let color = Color32::from_rgb(25, 155, 110);
            if selected {
                painter.rect_filled(rect, 2.0, Color32::from_rgba_unmultiplied(25, 155, 110, 30));
            }
            painter.rect_stroke(
                rect,
                2.0,
                Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, color),
                egui::StrokeKind::Outside,
            );
        }
        for word in &self.ocr_selection.words {
            painter.rect_filled(
                to_screen(word.bounds).expand(1.0),
                1.0,
                Color32::from_rgba_unmultiplied(70, 145, 245, 20),
            );
        }
        for highlight in self.ocr_selection.highlights() {
            painter.rect_filled(
                to_screen(highlight).expand(1.0),
                1.0,
                Color32::from_rgba_unmultiplied(55, 130, 245, 100),
            );
        }
        let blue = Color32::from_rgb(55, 130, 245);
        if let Some(handles) = self.ocr_handles(screen) {
            for handle in handles {
                painter.line_segment(
                    [handle - Vec2::new(0.0, 7.0), handle],
                    Stroke::new(1.5_f32, blue),
                );
                painter.circle_filled(handle, 4.0, blue);
                painter.circle_stroke(handle, 4.0, Stroke::new(1.0_f32, Color32::WHITE));
            }
        }
        if response.hovered() || self.ocr_drag.is_some() {
            let cursor = if self.qr_busy || (self.ocr_busy && self.qr_selected.is_none()) {
                egui::CursorIcon::Progress
            } else if self.ocr_drag.is_some() {
                egui::CursorIcon::Text
            } else if point.is_some_and(|point| handle_at(point).is_some()) {
                egui::CursorIcon::Grab
            } else if point.is_some_and(|point| self.qr_at(image_point(point)).is_some()) {
                egui::CursorIcon::PointingHand
            } else if point
                .is_some_and(|point| self.ocr_selection.word_at(image_point(point)).is_some())
            {
                egui::CursorIcon::Text
            } else {
                egui::CursorIcon::Default
            };
            ctx.set_cursor_icon(cursor);
        }
    }

    fn paint_annotations(&self, painter: &egui::Painter, screen: Rect) {
        // The selection defines the exported crop, not the editing surface.
        let scale = self.scale(screen);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        for mark in &self.marks {
            let bounds = Rect::from_min_size(screen.min + mark.origin * scale, mark.size * scale);
            painter.image(mark.texture.id(), bounds, uv, Color32::WHITE);
        }
        for (index, (note, preview)) in self.document.notes.iter().zip(&self.notes).enumerate() {
            if note.is_empty() || self.inline_note() == Some(index) {
                continue;
            }
            let bounds = Rect::from_min_size(
                screen.min + Vec2::new(note.x, note.y) * scale,
                preview.size * scale,
            );
            painter.image(preview.texture.id(), bounds, uv, Color32::WHITE);
            if self.selected_note == Some(index) {
                painter.rect_stroke(
                    bounds.expand(1.0),
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_rgb(80, 145, 240)),
                    egui::StrokeKind::Outside,
                );
            }
        }
    }

    fn tools_ui(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = Vec2::splat(1.0);
        let pointer = self.live.then(|| {
            let (_, button) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            let button = button.on_hover_text("Управление окнами: обычный курсор");
            if button.clicked() {
                self.select_tool(Tool::Pointer);
            }
            button
        });
        #[cfg(test)]
        {
            self.pointer_button = pointer.as_ref().map(|button| button.rect);
        }
        let buttons = [
            (
                Tool::Move,
                Icon::Move,
                "Выделение и перемещение",
                Action::Move,
            ),
            (Tool::Pen, Icon::Pen, "Карандаш", Action::Pen),
            (Tool::Line, Icon::Line, "Линия", Action::Line),
            (Tool::Arrow, Icon::Arrow, "Стрелка", Action::Arrow),
            (
                Tool::Rectangle,
                Icon::Rectangle,
                "Прямоугольник",
                Action::Rectangle,
            ),
            (
                Tool::Highlighter,
                Icon::Highlighter,
                "Маркер",
                Action::Highlighter,
            ),
            (Tool::Text, Icon::Text, "Текст", Action::Text),
        ]
        .map(|(tool, icon, help, action)| {
            let (_, button) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            let button = button.on_hover_text(self.action_help(help, action));
            #[cfg(test)]
            match tool {
                Tool::Text => self.text_button = Some(button.rect),
                Tool::Move => self.move_button = Some(button.rect),
                Tool::Pen => self.pen_button = Some(button.rect),
                _ => {}
            }
            if button.clicked() {
                self.select_tool(tool);
            }
            (tool, icon, button)
        });
        let ink = color_swatch(ui, self.ink, "Цвет штриха и текста");
        #[cfg(test)]
        {
            self.ink_button = Some(ink.rect);
        }
        if ink.clicked() {
            self.color_editor = if self.color_editor == Some(ColorTarget::Ink) {
                None
            } else {
                Some(ColorTarget::Ink)
            };
        }
        ui.add_sized(
            [22.0, 22.0],
            egui::DragValue::new(if self.tool == Tool::Highlighter {
                &mut self.highlighter_width
            } else {
                &mut self.width
            })
            .range(1.0..=80.0)
            .speed(0.2)
            .max_decimals(0),
        )
        .on_hover_text("Толщина штриха");
        // Process all tool clicks before painting their selected states.
        for (tool, icon, button) in buttons {
            paint_icon_button(
                ui.painter(),
                button.rect,
                button.hovered(),
                ui.is_enabled(),
                icon,
                self.tool == tool && !self.show_ocr,
            );
        }
        if let Some(button) = pointer {
            paint_icon_button(
                ui.painter(),
                button.rect,
                button.hovered(),
                ui.is_enabled(),
                Icon::Pointer,
                self.tool == Tool::Pointer,
            );
        }
    }

    fn actions_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, screen: Rect) {
        let detach = icon_button(
            ui,
            if self.live {
                Icon::Attach
            } else {
                Icon::Detach
            },
            self.live,
            if self.live {
                "Attach: заморозить экран и вернуться к выделенной области"
            } else {
                "Detach: рисовать на живом экране"
            },
        );
        #[cfg(test)]
        {
            self.detach_button = Some(detach.rect);
        }
        if detach.clicked() {
            self.toggle_detach(ctx, screen);
        }
        if icon_button(
            ui,
            Icon::Ocr,
            self.show_ocr,
            &self.action_help("Распознать текст и QR-коды", Action::Recognize),
        )
        .clicked()
        {
            if self.show_ocr {
                self.close_ocr();
            } else {
                self.recognize(ctx, screen);
            }
        }
        if icon_button(
            ui,
            Icon::Copy,
            false,
            &self.action_help("Копировать снимок", Action::Copy),
        )
        .clicked()
        {
            self.copy(ctx, screen);
        }
        if icon_button(
            ui,
            Icon::Save,
            false,
            &self.action_help("Сохранить PNG", Action::Save),
        )
        .clicked()
        {
            self.save(ctx, screen);
        }
        let undo = ui
            .add_enabled_ui(!self.document.undo.is_empty(), |ui| {
                icon_button(
                    ui,
                    Icon::Undo,
                    false,
                    &self.action_help("Отменить", Action::Undo),
                )
            })
            .inner;
        #[cfg(test)]
        {
            self.undo_button = Some((undo.rect, undo.enabled()));
        }
        if undo.clicked() {
            self.undo(false);
        }
        let redo = ui
            .add_enabled_ui(!self.document.redo.is_empty(), |ui| {
                icon_button(
                    ui,
                    Icon::Redo,
                    false,
                    &self.action_help("Повторить", Action::Redo),
                )
            })
            .inner;
        #[cfg(test)]
        {
            self.redo_button = Some((redo.rect, redo.enabled()));
        }
        if redo.clicked() {
            self.undo(true);
        }
        if icon_button(ui, Icon::Close, false, "Закрыть захват").clicked() {
            self.close(ctx);
        }
    }

    fn toolbars(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(selection) = self.selection else {
            self.palette_rect = None;
            return;
        };
        if selection.width() < 2.0 || selection.height() < 2.0 {
            return;
        }
        if self.show_text_settings {
            self.inline_text_editor(ctx, screen);
        }
        if !self.live && self.palette_selection != Some(selection) {
            self.palette_selection = Some(selection);
            self.palette_position = None;
        }
        let preferred = self.palette_position.or_else(|| {
            self.live
                .then(|| {
                    self.settings
                        .palette_position
                        .map(|[x, y]| screen.min + Vec2::new(x, y))
                })
                .flatten()
        });
        let scale = self.scale(screen);
        let monitors: Vec<_> = self
            .monitor_rects
            .iter()
            .map(|&[left, top, right, bottom]| {
                Rect::from_min_max(
                    screen.min + (Vec2::new(left as f32, top as f32) - self.capture_origin) * scale,
                    screen.min
                        + (Vec2::new(right as f32, bottom as f32) - self.capture_origin) * scale,
                )
            })
            .collect();
        let preferred_screen = layout::palette_screen(selection, screen, &monitors, preferred);
        let size = Vec2::new(
            288.0_f32.min(preferred_screen.width() - 8.0),
            self.palette_size.y.min(preferred_screen.height() - 8.0),
        );
        self.palette_size = size;
        let (position, panel_screen) = layout::palette_placement(
            selection,
            screen,
            &monitors,
            size,
            preferred,
            self.text_input_rect,
        );
        self.palette_rect = Some(Rect::from_min_size(position, size));
        let desktop_origin =
            ctx.input(|input| input.viewport().outer_rect.unwrap_or(screen).min - screen.min);
        let builder = egui::ViewportBuilder::default()
            .with_title("FastShot — Инструменты")
            .with_inner_size(size)
            .with_position(position + desktop_origin)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false);
        ctx.show_viewport_immediate(palette_id(), builder, |palette, class| {
            let embedded = class == egui::ViewportClass::Embedded;
            if !embedded {
                if let Some(presentation) = &self.presentation {
                    presentation.own_palette();
                }
                if palette.input(|input| input.viewport().close_requested()) {
                    self.close(ctx);
                }
                self.keyboard_shortcuts(palette, screen);
            }
            let mut contents = |ui: &mut egui::Ui| {
                ui.set_width(size.x - 8.0);
                ui.set_max_height(panel_screen.height() - 16.0);
                self.palette_ui(ui, ctx, screen, panel_screen.height(), embedded);
            };
            let measured = if embedded {
                egui::Area::new(egui::Id::new("palette"))
                    .order(egui::Order::Foreground)
                    .movable(false)
                    .constrain(false)
                    .fixed_pos(position)
                    .show(palette, |ui| panel_frame().show(ui, &mut contents))
                    .inner
                    .response
                    .rect
                    .size()
            } else {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(palette, |ui| panel_frame().show(ui, &mut contents))
                    .inner
                    .response
                    .rect
                    .size()
            };
            if !embedded && self.palette_dragging {
                if let Some(outer) = palette.input(|input| input.viewport().outer_rect) {
                    self.palette_position = Some(outer.min - desktop_origin);
                    self.last_manual_palette_position = self.palette_position;
                }
                if !palette.input(|input| input.pointer.primary_down()) {
                    self.palette_dragging = false;
                }
            }
            if (self.palette_size - measured).length() > 0.1 {
                self.palette_size = measured;
                if !embedded {
                    palette.send_viewport_cmd(egui::ViewportCommand::InnerSize(measured));
                }
                ctx.request_repaint();
            }
            self.palette_rect = Some(Rect::from_min_size(position, measured));
        });
    }

    fn palette_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
        available_height: f32,
        embedded: bool,
    ) {
        ui.spacing_mut().item_spacing = Vec2::splat(2.0);
        ui.horizontal_wrapped(|ui| {
            self.tools_ui(ui);
            let (rect, grip) = ui.allocate_exact_size(Vec2::new(20.0, 22.0), Sense::drag());
            let grip = grip
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Перетащить панель");
            for x in [-3.0, 3.0] {
                for y in [-5.0, 0.0, 5.0] {
                    ui.painter()
                        .circle_filled(rect.center() + Vec2::new(x, y), 1.0, Color32::GRAY);
                }
            }
            #[cfg(test)]
            {
                self.palette_grip = Some(rect);
            }
            if grip.dragged() && embedded {
                self.palette_position = self.palette_rect.map(|rect| rect.min + grip.drag_delta());
                self.last_manual_palette_position = self.palette_position;
                ctx.request_repaint();
            }
            if grip.drag_started() && !embedded {
                self.palette_position = self.palette_rect.map(|rect| rect.min);
                self.palette_dragging = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        });
        ui.horizontal_wrapped(|ui| {
            self.actions_ui(ui, ctx, screen);
            if self.live {
                ui.separator();
                ui.small(match self.tool {
                    Tool::Pointer => "Управление окнами",
                    Tool::Move => "Перемещение",
                    _ => "Рисование",
                });
            }
        });
        if self.show_text_settings {
            ui.separator();
            self.text_settings_ui(ui);
        }
        if self.color_editor.is_some() {
            ui.separator();
            self.color_editor_ui(ui, available_height);
        }
        if self.show_ocr {
            ui.separator();
            let height = (available_height - ui.min_rect().height() - 28.0).clamp(22.0, 220.0);
            self.ocr_ui(ui, ctx, screen, height);
        }
    }

    fn color_editor_ui(&mut self, ui: &mut egui::Ui, available_height: f32) {
        let Some(target) = self.color_editor else {
            return;
        };
        let before = self.selected_note.and_then(|index| {
            self.document
                .notes
                .get(index)
                .map(|note| (index, note.clone()))
        });
        let note = before.as_ref().map_or(&self.template, |(_, note)| note);
        let original = if target == ColorTarget::Ink {
            self.ink
        } else {
            note.background.unwrap_or([255, 255, 255, 0])
        };
        let mut color = egui::ecolor::Hsva::from_srgba_unmultiplied(original);
        ui.horizontal(|ui| {
            ui.label(if target == ColorTarget::Ink {
                "Цвет"
            } else {
                "Фон текста"
            });
            if icon_button(ui, Icon::Close, false, "Закрыть выбор цвета").clicked()
            {
                self.color_editor = None;
            }
        });
        let height = (available_height - ui.min_rect().height() - 20.0).clamp(60.0, 350.0);
        egui::ScrollArea::vertical()
            .id_salt("color-editor")
            .max_height(height)
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = ui.available_width().min(240.0);
                egui::color_picker::color_picker_hsva_2d(
                    ui,
                    &mut color,
                    egui::color_picker::Alpha::OnlyBlend,
                );
            });
        let color = color.to_srgba_unmultiplied();
        if color == original {
            return;
        }
        if target == ColorTarget::Ink {
            self.ink = color;
            self.template.color = color;
        } else {
            self.template.background = Some(color);
        }
        if let Some((index, before)) = before {
            if !before.is_empty() {
                self.document
                    .checkpoint(self.document.snapshot_with_note(index, &before));
            }
            let note = &mut self.document.notes[index];
            if target == ColorTarget::Ink {
                note.color = color;
            } else {
                note.background = Some(color);
            }
        }
    }

    fn inline_note(&self) -> Option<usize> {
        if self.show_text_settings && self.selection.is_some() && self.drag.is_none() {
            self.selected_note
                .filter(|index| *index < self.document.notes.len())
        } else {
            None
        }
    }

    fn update_text_frame_drag(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(drag) = self.text_frame_drag else {
            return;
        };
        let (point, released) =
            ctx.input(|input| (input.pointer.latest_pos(), !input.pointer.primary_down()));
        let Some(point) = point else {
            return;
        };
        let scale = self.scale(screen);
        let (index, bounds) = match drag {
            TextFrameDrag::Move(index, start, origin) => {
                let min = (origin.min + (point - start))
                    .clamp(screen.min, (screen.max - origin.size()).max(screen.min));
                ctx.set_cursor_icon(egui::CursorIcon::Move);
                (index, Rect::from_min_size(min, origin.size()))
            }
            TextFrameDrag::Resize(index, handle, start, origin) => {
                ctx.set_cursor_icon(layout::resize_drag_cursor(
                    origin,
                    handle,
                    point - start,
                    screen,
                ));
                let mut bounds = layout::resize(origin, handle, point - start, screen);
                bounds.max = bounds.min + bounds.size().max(Vec2::new(48.0, 24.0));
                (index, bounds)
            }
        };
        if let Some(note) = self.document.notes.get_mut(index) {
            note.x = (bounds.left() - screen.left()) / scale;
            note.y = (bounds.top() - screen.top()) / scale;
            if matches!(drag, TextFrameDrag::Resize(..)) {
                note.box_size = Some([bounds.width() / scale, bounds.height() / scale]);
            }
        }
        if released {
            self.text_frame_drag = None;
            self.focus_editor = true;
        }
        ctx.request_repaint();
    }

    fn inline_text_editor(&mut self, ctx: &egui::Context, screen: Rect) {
        self.text_input_rect = None;
        let Some(index) = self.inline_note() else {
            return;
        };
        let scale = self.scale(screen);
        let before = self.document.notes[index].clone();
        let note = &mut self.document.notes[index];
        let position = screen.min + Vec2::new(note.x, note.y) * scale;
        // egui sizes fonts in em units; the saved raster uses ascent-to-descent
        // pixel height. Match those scales so committing text preserves its size.
        let face = &self.fonts.0[note.font];
        let glyph_font = if note.bold { &face.bold } else { &face.regular };
        let em_scale = glyph_font
            .units_per_em()
            .unwrap_or(glyph_font.height_unscaled())
            / glyph_font.height_unscaled();
        let font = FontId::new(
            note.size * scale * em_scale,
            FontFamily::Name(
                format!("note-{}{}", note.font, if note.bold { "-bold" } else { "" }).into(),
            ),
        );
        let color = Color32::from_rgba_unmultiplied(
            note.color[0],
            note.color[1],
            note.color[2],
            note.color[3],
        );
        let align = match note.align {
            Alignment::Left => egui::Align::Min,
            Alignment::Center => egui::Align::Center,
            Alignment::Right => egui::Align::Max,
        };
        let padding = (note.size * 0.2).ceil().max(4.0) * scale;
        let box_size = note
            .box_size
            .map(|size| Vec2::new(size[0], size[1]) * scale);
        let inner_width = box_size.map(|size| (size.x - padding * 2.0).max(1.0));
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap_width: f32| {
            let job = egui::text::LayoutJob::simple(
                text.as_str().to_owned(),
                font.clone(),
                color,
                inner_width.unwrap_or(f32::INFINITY),
            );
            let mut galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            if align != egui::Align::Min {
                let width = inner_width.unwrap_or(galley.size().x);
                for row in &mut Arc::make_mut(&mut galley).rows {
                    row.pos.x = (width - row.size.x)
                        * if align == egui::Align::Center {
                            0.5
                        } else {
                            1.0
                        };
                }
            }
            galley
        };
        let fill = note
            .background
            .map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
            .unwrap_or(Color32::TRANSPARENT);
        let mut frame_drag = None;
        let mut input_rect = Rect::NOTHING;
        egui::Area::new(egui::Id::new(("inline-text", index)))
            .order(egui::Order::Foreground)
            .movable(false)
            .constrain(false)
            .fixed_pos(position - Vec2::splat(6.0))
            .show(ctx, |ui| {
                let field = egui::Frame::new()
                    .fill(fill)
                    .outer_margin(6.0)
                    .inner_margin(padding)
                    .show(ui, |ui| {
                        if let Some(width) = inner_width {
                            ui.set_width(width);
                        }
                        let output = egui::TextEdit::multiline(&mut note.text)
                            .id(egui::Id::new(("inline-note-input", index)))
                            .font(font.clone())
                            .text_color(color)
                            .frame(false)
                            .margin(0.0)
                            .char_limit(16_000)
                            .desired_width(inner_width.unwrap_or(80.0))
                            .min_size(Vec2::new(
                                0.0,
                                box_size
                                    .map(|size| (size.y - padding * 2.0).max(0.0))
                                    .unwrap_or(0.0),
                            ))
                            .desired_rows(1)
                            .clip_text(false)
                            .layouter(&mut layouter)
                            .hint_text("Текст")
                            .show(ui);
                        #[cfg(test)]
                        {
                            self.text_input_galley_size = Some(output.galley.size());
                        }
                        if self.focus_editor {
                            output.response.request_focus();
                            self.focus_editor = false;
                        }
                    });
                let bounds = field.response.rect.shrink(6.0);
                input_rect = bounds;
                let corners = [
                    bounds.left_top(),
                    bounds.right_top(),
                    bounds.right_bottom(),
                    bounds.left_bottom(),
                    bounds.left_top(),
                ];
                let blue = Color32::from_rgb(80, 145, 240);
                ui.painter().add(egui::Shape::dashed_line(
                    &corners,
                    Stroke::new(1.0_f32, blue),
                    3.0,
                    3.0,
                ));
                // Border segments move the field; the eight handles resize it.
                for (edge, a, b) in [
                    (0, bounds.left_top(), bounds.right_top()),
                    (1, bounds.right_top(), bounds.right_bottom()),
                    (2, bounds.left_bottom(), bounds.right_bottom()),
                    (3, bounds.left_top(), bounds.left_bottom()),
                ] {
                    let response = ui
                        .interact(
                            Rect::from_two_pos(a, b).expand(4.0),
                            ui.id().with(("text-border", edge)),
                            Sense::drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::Move);
                    if response.drag_started() {
                        let start = ctx.input(|input| input.pointer.press_origin()).unwrap_or(a);
                        frame_drag = Some(TextFrameDrag::Move(index, start, bounds));
                    }
                }
                for (handle, point) in layout::handles(bounds).into_iter().enumerate() {
                    let marker = Rect::from_center_size(point, Vec2::splat(5.0));
                    ui.painter().rect_filled(marker, 0.0, Color32::WHITE);
                    ui.painter().rect_stroke(
                        marker,
                        0.0,
                        Stroke::new(1.0_f32, blue),
                        egui::StrokeKind::Inside,
                    );
                    let response = ui
                        .interact(
                            Rect::from_center_size(point, Vec2::splat(12.0)),
                            ui.id().with(("text-handle", handle)),
                            Sense::drag(),
                        )
                        .on_hover_cursor(layout::resize_cursor(handle));
                    if response.drag_started() {
                        let start = ctx
                            .input(|input| input.pointer.press_origin())
                            .unwrap_or(point);
                        frame_drag = Some(TextFrameDrag::Resize(index, handle, start, bounds));
                    }
                }
            });
        self.text_input_rect = Some(input_rect);
        if let Some(drag) = frame_drag {
            if !self.document.notes[index].is_empty() {
                self.document
                    .checkpoint(self.document.snapshot_with_note(index, &before));
            }
            self.text_frame_drag = Some(drag);
            self.update_text_frame_drag(ctx, screen);
        } else if self.document.notes[index] != before
            && !(before.is_empty() && self.document.notes[index].is_empty())
        {
            self.document
                .checkpoint(self.document.snapshot_with_note(index, &before));
            self.template = self.document.notes[index].clone();
            self.ink = self.template.color;
        }
    }

    fn text_settings_ui(&mut self, ui: &mut egui::Ui) {
        let before = self.selected_note.and_then(|index| {
            self.document
                .notes
                .get(index)
                .map(|note| (index, note.clone()))
        });
        let mut remove = false;
        let mut duplicate = false;
        let response = ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
            let selected = self
                .selected_note
                .filter(|i| *i < self.document.notes.len());
            let note = if let Some(index) = selected {
                &mut self.document.notes[index]
            } else {
                &mut self.template
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("font")
                    .width(78.0)
                    .truncate()
                    .selected_text(self.fonts.0[note.font].name)
                    .show_ui(ui, |ui| {
                        for (index, font) in self.fonts.0.iter().enumerate() {
                            ui.selectable_value(&mut note.font, index, font.name);
                        }
                    });
                ui.add_sized(
                    [36.0, 22.0],
                    egui::DragValue::new(&mut note.size)
                        .range(8.0..=160.0)
                        .max_decimals(0),
                )
                .on_hover_text("Размер шрифта, пиксели");
                ui.toggle_value(&mut note.bold, egui::RichText::new("B").strong())
                    .on_hover_text("Жирный");
                if color_swatch(ui, note.color, "Цвет текста").clicked() {
                    self.color_editor = if self.color_editor == Some(ColorTarget::Ink) {
                        None
                    } else {
                        Some(ColorTarget::Ink)
                    };
                }
                if color_swatch(
                    ui,
                    note.background.unwrap_or([255, 255, 255, 0]),
                    "Цвет фона и прозрачность",
                )
                .clicked()
                {
                    self.color_editor = if self.color_editor == Some(ColorTarget::Background) {
                        None
                    } else {
                        Some(ColorTarget::Background)
                    };
                }
                let alignment_icon = match note.align {
                    Alignment::Left => Icon::AlignLeft,
                    Alignment::Center => Icon::AlignCenter,
                    Alignment::Right => Icon::AlignRight,
                };
                let alignment = icon_button(ui, alignment_icon, false, "Выравнивание текста");
                egui::Popup::menu(&alignment).show(|ui| {
                    for (value, label) in [
                        (Alignment::Left, "Слева"),
                        (Alignment::Center, "По центру"),
                        (Alignment::Right, "Справа"),
                    ] {
                        if ui.selectable_value(&mut note.align, value, label).clicked() {
                            ui.close();
                        }
                    }
                });
                if selected.is_some() {
                    duplicate = ui
                        .add_enabled_ui(!note.is_empty(), |ui| {
                            icon_button(ui, Icon::Duplicate, false, "Дублировать")
                        })
                        .inner
                        .clicked();
                    remove = icon_button(ui, Icon::Delete, false, "Удалить надпись").clicked();
                }
            });
        });
        #[cfg(test)]
        {
            self.text_controls_rect = Some(response.response.rect);
        }
        let _ = response;
        if let Some((index, before)) = before
            && self.document.notes[index] != before
            && !(before.is_empty() && self.document.notes[index].is_empty())
        {
            self.document
                .checkpoint(self.document.snapshot_with_note(index, &before));
        }
        if let Some(index) = self.selected_note {
            self.template = self.document.notes[index].clone();
            self.ink = self.template.color;
        }
        if self.selected_note.is_none() {
            self.ink = self.template.color;
        }
        if let Some(index) = self.selected_note {
            if duplicate {
                self.checkpoint();
                let mut note = self.document.notes[index].clone();
                note.x += 16.0;
                note.y += 16.0;
                self.document.notes.push(note);
                self.selected_note = Some(self.document.notes.len() - 1);
            }
            if remove {
                if !self.document.notes[index].is_empty() {
                    self.checkpoint();
                }
                self.document.notes.remove(index);
                self.selected_note = None;
                self.show_text_settings = false;
            }
        }
    }

    fn ocr_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
        content_height: f32,
    ) {
        self.translation.sync(self.translation_input());
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        let response = ui.scope(|ui| {
            egui::ScrollArea::vertical()
                .id_salt("ocr-panel")
                .max_height(content_height)
                .min_scrolled_height(22.0)
                .show(ui, |ui| {
                    if !self.qr_codes.is_empty() {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(self.qr_selected.is_none(), "Текст")
                                .clicked()
                            {
                                self.qr_selected = None;
                            }
                            if ui
                                .selectable_label(
                                    self.qr_selected.is_some(),
                                    format!("QR-коды ({})", self.qr_codes.len()),
                                )
                                .clicked()
                            {
                                self.select_qr(self.qr_selected.unwrap_or(0));
                            }
                        });
                    }
                    if let Some(index) = self.qr_selected {
                        ui.horizontal(|ui| {
                            let mut selected = index;
                            egui::ComboBox::from_id_salt("qr-code")
                                .width(70.0)
                                .selected_text(format!(
                                    "QR {} / {}",
                                    index + 1,
                                    self.qr_codes.len()
                                ))
                                .show_ui(ui, |ui| {
                                    for index in 0..self.qr_codes.len() {
                                        ui.selectable_value(
                                            &mut selected,
                                            index,
                                            format!("QR {}", index + 1),
                                        );
                                    }
                                });
                            if selected != index {
                                self.select_qr(selected);
                            }
                            if icon_button(
                                ui,
                                Icon::Copy,
                                false,
                                &self.action_help("Копировать содержимое QR-кода", Action::Copy),
                            )
                            .clicked()
                            {
                                self.copy_ocr_selection(ctx);
                            }
                            if let Some(url) = self.qr_codes[selected].web_url() {
                                let response = ui.button("Открыть").on_hover_text(&url);
                                #[cfg(test)]
                                {
                                    self.qr_open_button = Some(response.rect);
                                }
                                if response.clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(url));
                                    self.finish_next_frame = true;
                                    ctx.request_repaint();
                                }
                            }
                            if icon_button(ui, Icon::Close, false, "Выйти из распознавания (Esc)")
                                .clicked()
                            {
                                self.close_ocr();
                            }
                        });
                        if let Some(code) =
                            self.qr_selected.and_then(|index| self.qr_codes.get(index))
                        {
                            let mut text = code.text.as_str();
                            egui::ScrollArea::vertical()
                                .max_height(84.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut text)
                                            .desired_width(OCR_PANEL_WIDTH)
                                            .desired_rows(2),
                                    );
                                });
                        }
                        return;
                    }
                    ui.horizontal(|ui| {
                        if !self.languages.is_empty() {
                            let mut language = self.language;
                            egui::ComboBox::from_id_salt("ocr-language")
                                .width(90.0)
                                .truncate()
                                .selected_text(&self.languages[language].name)
                                .show_ui(ui, |ui| {
                                    for (index, item) in self.languages.iter().enumerate() {
                                        ui.selectable_value(&mut language, index, &item.name);
                                    }
                                });
                            if language != self.language {
                                self.language = language;
                                self.recognize(ctx, screen);
                            }
                        }
                        if ui
                            .add_enabled_ui(
                                !self.ocr_busy && self.ocr_selection.range().is_some(),
                                |ui| {
                                    icon_button(
                                        ui,
                                        Icon::Copy,
                                        false,
                                        &self.action_help(
                                            "Копировать выделенный текст",
                                            Action::Copy,
                                        ),
                                    )
                                },
                            )
                            .inner
                            .clicked()
                        {
                            self.copy_ocr_selection(ctx);
                        }
                        if ui
                            .add_enabled(
                                !self.ocr_busy && !self.ocr_text.is_empty(),
                                egui::Button::new("Всё"),
                            )
                            .on_hover_text("Скопировать весь распознанный текст")
                            .clicked()
                        {
                            let text = self.ocr_text.clone();
                            self.copy_text(ctx, &text);
                        }
                        if ui
                            .add_enabled_ui(!self.ocr_busy && !self.ocr_text.is_empty(), |ui| {
                                icon_button(
                                    ui,
                                    Icon::Pen,
                                    self.ocr_edit && !self.translation_expanded,
                                    "Править распознанный текст",
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.ocr_edit = self.translation_expanded || !self.ocr_edit;
                            self.translation_expanded = false;
                        }
                        let response = ui
                            .add_enabled_ui(self.translation_input().is_some(), |ui| {
                                icon_button(
                                    ui,
                                    Icon::Translate,
                                    self.translation_expanded,
                                    "Перевод · Google Translate (интернет)",
                                )
                            })
                            .inner;
                        #[cfg(test)]
                        {
                            self.translation_toggle_button = Some(response.rect);
                        }
                        if response.clicked() {
                            self.translation_expanded = !self.translation_expanded;
                            ctx.request_repaint();
                        }
                        if icon_button(ui, Icon::Close, false, "Выйти из распознавания (Esc)")
                            .clicked()
                        {
                            self.close_ocr();
                        }
                    });
                    if self.ocr_busy || self.qr_busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Распознаём…");
                        });
                    } else if let Some(error) = &self.ocr_error {
                        ui.small(error);
                    } else if self.ocr_edit && !self.translation_expanded {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.ocr_text)
                                .desired_rows(4)
                                .desired_width(OCR_PANEL_WIDTH)
                                .hint_text("Текст не найден"),
                        );
                    } else if self.ocr_text.is_empty() {
                        if self.qr_codes.is_empty() {
                            ui.small(
                                "Текст и QR-коды не найдены. Попробуйте изменить область или язык.",
                            );
                        } else {
                            ui.small("Текст не найден. QR-коды доступны в соседней вкладке.");
                        }
                    }
                    self.translation_ui(ui, ctx);
                })
        });
        #[cfg(test)]
        {
            self.ocr_controls_rect = Some(response.response.rect);
        }
        let _ = response;
    }
}

impl ScreenText {
    fn keyboard_shortcuts(&mut self, ctx: &egui::Context, screen: Rect) {
        let inline_has_focus = self.inline_note().is_some_and(|index| {
            ctx.memory(|memory| memory.has_focus(egui::Id::new(("inline-note-input", index))))
        });
        if (!ctx.wants_keyboard_input() || inline_has_focus)
            && !(self.live && self.tool == Tool::Pointer)
        {
            let (undo, redo) = ctx.input_mut(|input| {
                let redo = self.consume_action(input, Action::Redo)
                    || (self.settings.binding(Action::Redo) == Action::Redo.default_binding()
                        && input.consume_key(
                            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                            egui::Key::Z,
                        ));
                let undo = self.consume_action(input, Action::Undo);
                (undo, redo)
            });
            if redo {
                self.undo(true);
            } else if undo {
                self.undo(false);
            }
        }
        if !ctx.wants_keyboard_input() && !(self.live && self.tool == Tool::Pointer) {
            if self.show_ocr && self.qr_selected.is_none() {
                let select_all =
                    ctx.input_mut(|input| self.consume_action(input, Action::SelectAll));
                if select_all {
                    self.ocr_selection.select_all();
                }
            }
            let (copy, save, delete, recognize, tool) = ctx.input_mut(|i| {
                (
                    self.consume_action(i, Action::Copy)
                        || (self.settings.binding(Action::Copy) == Action::Copy.default_binding()
                            && i.events.iter().any(|e| matches!(e, egui::Event::Copy))),
                    self.consume_action(i, Action::Save),
                    self.consume_action(i, Action::Delete),
                    self.consume_action(i, Action::Recognize),
                    [
                        (Action::Move, Tool::Move),
                        (Action::Pen, Tool::Pen),
                        (Action::Line, Tool::Line),
                        (Action::Arrow, Tool::Arrow),
                        (Action::Rectangle, Tool::Rectangle),
                        (Action::Highlighter, Tool::Highlighter),
                        (Action::Text, Tool::Text),
                    ]
                    .iter()
                    .find_map(|(action, tool)| self.consume_action(i, *action).then_some(*tool)),
                )
            });
            if copy {
                if self.show_ocr {
                    self.copy_ocr_selection(ctx);
                } else {
                    self.copy(ctx, screen);
                }
            }
            if save {
                self.save(ctx, screen);
            }
            if recognize {
                self.recognize(ctx, screen);
            }
            if let Some(tool) = tool {
                self.select_tool(tool);
            }
            if delete && let Some(index) = self.selected_note {
                if !self.document.notes[index].is_empty() {
                    self.checkpoint();
                }
                self.document.notes.remove(index);
                self.selected_note = None;
                self.show_text_settings = false;
            }
        }
    }

    fn ui(&mut self, ctx: &egui::Context) {
        if self.finish_next_frame {
            self.close(ctx);
            if let Some(text) = self.copy_notification.take() {
                crate::native::notify_copy(text);
            }
            return;
        }
        let screen = ctx.content_rect();
        self.update_text_frame_drag(ctx, screen);
        self.text_input_rect = None;
        #[cfg(test)]
        {
            self.text_controls_rect = None;
            self.qr_open_button = None;
            self.translate_button = None;
            self.translation_toggle_button = None;
            self.translation_copy_button = None;
        }
        if self.demo {
            self.demo = false;
            let scale = self.scale(screen);
            self.selection = Some(Rect::from_min_max(
                screen.min + Vec2::new(90.0, 100.0) * scale,
                screen.min + Vec2::new(900.0, 535.0) * scale,
            ));
            self.document.notes.push(TextNote {
                x: 430.0,
                y: 360.0,
                text: "Эту надпись можно изменить".into(),
                size: 28.0,
                bold: true,
                color: [244, 37, 48, 255],
                background: None,
                ..Default::default()
            });
            self.selected_note = Some(0);
            self.tool = Tool::Text;
            self.show_text_settings = true;
            self.focus_editor = true;
        }
        if self.start_live {
            self.start_live = false;
            self.selection = Some(screen);
            self.toggle_detach(ctx, screen);
        }
        while let Ok((request, result)) = self.receiver.try_recv() {
            if request != self.ocr_request {
                continue;
            }
            match result {
                RecognitionReply::Qr(codes) => {
                    self.qr_busy = false;
                    self.qr_codes = codes;
                    if !self.qr_codes.is_empty() {
                        self.select_qr(0);
                    }
                }
                RecognitionReply::Text(Ok(recognition)) => {
                    self.ocr_busy = false;
                    self.ocr_text = recognition.text();
                    self.ocr_selection = TextSelection::new(&recognition, self.ocr_origin);
                }
                RecognitionReply::Text(Err(error)) => {
                    self.ocr_busy = false;
                    self.ocr_error = Some(error);
                }
                RecognitionReply::Translation(job, result) => self.translation.finish(job, result),
            }
        }
        let local_escapes = ctx.input_mut(|input| {
            let mut pressed = 0;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: down,
                    repeat,
                    ..
                } = event
                {
                    // Holding Escape must perform only one tool reset.
                    pressed += usize::from(*down && !*repeat);
                    false
                } else {
                    true
                }
            });
            pressed
        });
        // Native sessions have one authoritative source, independent of focus.
        // Ignore local copies so a physical press cannot reset and then close.
        let escapes = if let Some(input) = &self.capture_input {
            if let Some(error) = input.take_error() {
                self.error = Some(error);
            }
            input.take_escapes()
        } else {
            local_escapes
        };
        for _ in 0..escapes {
            if self.color_editor.take().is_some() {
                ctx.request_repaint();
                continue;
            }
            if self.live && self.tool == Tool::Pointer {
                break;
            }
            // Before the first crop is committed there is no editor to return to.
            if !self.live
                && (self.selection.is_none() || matches!(self.drag, Some(Drag::Select(_, None))))
            {
                self.close(ctx);
                return;
            }
            if !self.live
                && self.tool == Tool::Move
                && !self.show_ocr
                && !self.show_text_settings
                && self.drag.is_none()
                && self.text_frame_drag.is_none()
            {
                self.close(ctx);
                return;
            }
            let tool = if self.live && self.tool == Tool::Move {
                Tool::Pointer
            } else {
                Tool::Move
            };
            if let Some(Drag::Select(_, Some(origin))) = self.drag {
                self.selection = Some(origin);
            }
            self.select_tool(tool);
            self.drag = None;
            self.text_frame_drag = None;
            self.focus_editor = false;
            ctx.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
            egui::Popup::close_all(ctx);
            ctx.request_repaint();
        }
        self.keyboard_shortcuts(ctx, screen);
        self.discard_empty_notes(ctx);
        self.canvas(ctx, screen);
        self.discard_empty_notes(ctx);
        self.toolbars(ctx, screen);
        self.discard_empty_notes(ctx);
        // Keep the drag cursor even when the pointer leaves the moving field.
        if self.text_frame_drag.is_some() {
            self.update_text_frame_drag(ctx, screen);
        }
        if let Some(message) = self.error.clone() {
            egui::Window::new("FastShot")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(message);
                    if ui.button("Понятно").clicked() {
                        self.error = None;
                    }
                });
        }
        self.sync_brush_cursor(ctx, screen);
        self.sync_live_input(ctx);
        if let Some(presentation) = &self.presentation {
            presentation.paint(ctx);
        }
    }
}

impl eframe::App for ScreenText {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::memory_profile::within(crate::memory_profile::Part::FrameUi, || self.ui(ctx));
        crate::memory_profile::frame(
            ctx,
            frame,
            || serde_json::json!({"base_image_bytes":self.document.base.as_raw().capacity(),"marks":self.document.marks.len(),"notes":self.document.notes.len()}),
        );
    }

    fn on_exit(&mut self) {
        if let Some(position) = self.last_manual_palette_position {
            // Merge just the position so closing a capture cannot overwrite
            // preferences changed in the settings window during this session.
            if let Err(error) = Settings::load().and_then(|mut settings| {
                settings.palette_position = Some([position.x, position.y]);
                settings.save()
            }) {
                eprintln!("Не удалось запомнить положение панели: {error:#}");
            }
        }
        if let Some(presentation) = &self.presentation {
            presentation.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ocr_app() -> (egui::Context, ScreenText) {
        let ctx = egui::Context::default();
        let capture = Capture {
            image: RgbaImage::from_pixel(1040, 620, image::Rgba([255; 4])),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(
            &ctx,
            capture,
            Fonts::load().unwrap(),
            Vec::new(),
            false,
            NativeWindow(0),
        );
        app.selection = Some(Rect::from_min_max(
            Pos2::new(300.0, 200.0),
            Pos2::new(800.0, 450.0),
        ));
        app.show_ocr = true;
        let line = |text: &[&str], y| ocr::Line {
            text: text.join(" "),
            words: text
                .iter()
                .enumerate()
                .map(|(i, text)| ocr::Word {
                    text: (*text).into(),
                    bounds: [10.0 + i as f32 * 70.0, y, 55.0, 18.0],
                })
                .collect(),
        };
        let recognition = ocr::Recognition {
            lines: vec![
                line(&["Первый", "текст,"], 20.0),
                line(&["second", "line!"], 60.0),
            ],
        };
        app.ocr_text = recognition.text();
        app.ocr_selection = TextSelection::new(&recognition, Pos2::new(300.0, 200.0));
        (ctx, app)
    }

    #[test]
    fn ocr_and_text_controls_stay_inside_the_shared_palette_as_they_expand() {
        let (ctx, mut app) = ocr_app();
        app.selection = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)));
        let mut time = 0.0;
        for mode in 0..4 {
            app.translation_expanded = matches!(mode, 1 | 2);
            app.ocr_edit = mode == 3;
            if mode == 2 {
                app.translation.sync(app.translation_input());
                let (job, _) = app.translation.start().unwrap();
                app.translation
                    .finish(job, Ok("A long translated paragraph.\n".repeat(60)));
            }
            if mode == 3 {
                app.ocr_text = "An editable paragraph with many lines.\n".repeat(80);
            }
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let panel = app.palette_rect.unwrap();
            assert!(
                ctx.content_rect().contains_rect(panel),
                "Mode {mode}: {panel:?}"
            );
            assert!(
                panel.contains_rect(app.ocr_controls_rect.unwrap()),
                "OCR must stay inside the palette"
            );
            for old_panel in ["tools", "actions", "ocr-result"] {
                assert!(
                    egui::containers::AreaState::load(&ctx, egui::Id::new(old_panel)).is_none()
                );
            }
        }
        app.select_tool(Tool::Text);
        app.add_note([920.0, 540.0]);
        app.document.notes[app.selected_note.unwrap()].text = "Near the edge".into();
        for _ in 0..5 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let controls = app.text_controls_rect.unwrap();
        assert!(ctx.content_rect().contains_rect(controls));
        assert!(app.palette_rect.unwrap().contains_rect(controls));
        assert!(
            !app.palette_rect
                .unwrap()
                .intersects(app.text_input_rect.unwrap())
        );
    }

    #[test]
    fn manual_palette_position_survives_detach_and_returns_to_the_frame_after_freezing() {
        let (ctx, mut app) = ocr_app();
        app.settings.palette_position = Some([50.0, 50.0]);
        app.palette_position = Some(Pos2::new(50.0, 50.0));
        app.palette_selection = app.selection;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = app.palette_grip.unwrap().center();
        let before = app.palette_rect.unwrap().min;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        frame(&mut app, &ctx, &mut time, vec![button(start, true)]);
        for delta in [Vec2::new(20.0, 10.0), Vec2::new(80.0, 50.0)] {
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start + delta)],
            );
        }
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![button(start + Vec2::new(80.0, 50.0), false)],
        );
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let anchor = app.palette_rect.unwrap().min;
        assert!(anchor.distance(before) > 50.0);
        assert!(
            app.palette_rect
                .unwrap()
                .contains_rect(app.ocr_controls_rect.unwrap())
        );
        app.translation_expanded = true;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert_eq!(app.palette_rect.unwrap().min, anchor);
        app.toggle_detach(&ctx, ctx.content_rect());
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert_eq!(app.palette_rect.unwrap().min, anchor);
        assert!(app.live && !app.show_ocr);
        assert!(app.freeze_live(&ctx));
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.palette_position.is_none());
        assert_eq!(app.last_manual_palette_position, Some(anchor));
        assert!(!app.palette_rect.unwrap().intersects(app.selection.unwrap()));
    }

    #[test]
    fn switching_detach_keeps_an_automatically_placed_palette_under_the_pointer() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let anchor = app.palette_rect.unwrap().min;
        let detach = app.detach_button.unwrap().center();
        click(&mut app, &ctx, &mut time, detach);
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.live && app.mouse_passthrough);
        assert_eq!(app.palette_position, Some(anchor));
        assert!(app.detach_button.unwrap().center().distance(detach) < 1.0);
        click(&mut app, &ctx, &mut time, detach);
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(!app.live && !app.mouse_passthrough);
        assert!(app.palette_position.is_none());
        assert!(app.detach_button.unwrap().center().distance(detach) < 1.0);
    }

    #[test]
    fn frame_changes_reanchor_the_palette_on_each_of_three_monitors() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        app.document.base = RgbaImage::from_pixel(3000, 700, image::Rgba([255; 4]));
        app.monitor_rects = vec![
            [0, 0, 1000, 700],
            [1000, 0, 2000, 700],
            [2000, 0, 3000, 700],
        ];
        app.settings.palette_position = Some([20.0, 20.0]);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(3000.0, 700.0));
        for index in 0..3 {
            let x = index as f32 * 1000.0;
            app.selection = Some(Rect::from_min_max(
                Pos2::new(x + 100.0, 100.0),
                Pos2::new(x + 700.0, 350.0),
            ));
            for _ in 0..4 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| app.ui(ctx),
                );
            }
            let panel = app.palette_rect.unwrap();
            let monitor = Rect::from_min_size(Pos2::new(x, 0.0), Vec2::new(1000.0, 700.0));
            assert!(monitor.contains_rect(panel), "{index}: {panel:?}");
            assert!(!panel.intersects(app.selection.unwrap()));
            app.palette_position = Some(Pos2::new(30.0, 30.0));
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| app.ui(ctx),
                );
            }
            assert_eq!(app.palette_rect.unwrap().min, Pos2::new(30.0, 30.0));
        }
        app.selection.as_mut().unwrap().max.y += 100.0;
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| app.ui(ctx),
            );
        }
        assert!(app.palette_position.is_none());
        assert!(app.palette_rect.unwrap().left() >= 2000.0);
        assert!(!app.palette_rect.unwrap().intersects(app.selection.unwrap()));
    }

    #[test]
    fn the_color_picker_expands_inside_the_palette_without_a_clipped_popup() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let before = app.document.snapshot();
        let ink = app.ink;
        let swatch = app.ink_button.unwrap().center();
        click(&mut app, &ctx, &mut time, swatch);
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.color_editor == Some(ColorTarget::Ink));
        let panel = app.palette_rect.unwrap();
        assert!(
            panel.height() > 220.0 && ctx.content_rect().contains_rect(panel),
            "{panel:?}"
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(app.document.snapshot() == before);
        assert_eq!(app.ink, ink);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.color_editor.is_none() && !app.finish_next_frame);
        assert!(app.tool == Tool::Pen);
        assert!(app.document.snapshot() == before);
    }

    #[test]
    fn fixes_escape_closes_only_color_picker_in_ocr_and_text_modes() {
        for text_mode in [false, true] {
            let (ctx, mut app) = ocr_app();
            if text_mode {
                app.select_tool(Tool::Text);
                app.add_note([400.0, 300.0]);
                app.document.notes[app.selected_note.unwrap()].text = "Keep editing".into();
            } else {
                app.ocr_selection.select_all();
            }
            let tool = app.tool;
            let note = app.selected_note;
            let crop = app.selection;
            let text = app.ocr_selection.selected_text();
            let before = app.document.snapshot();
            app.color_editor = Some(if text_mode {
                ColorTarget::Background
            } else {
                ColorTarget::Ink
            });
            let mut time = 0.0;
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(app.color_editor.is_none());
            assert!(app.tool == tool);
            assert_eq!(app.selected_note, note);
            assert_eq!(app.selection, crop);
            assert_eq!(app.ocr_selection.selected_text(), text);
            assert_eq!(app.show_ocr, !text_mode);
            assert!(app.document.snapshot() == before);
            assert!(
                !output
                    .viewport_output
                    .values()
                    .any(|output| output.commands.contains(&egui::ViewportCommand::Close))
            );
        }
    }

    #[test]
    fn fixes_detach_pointer_captures_escape_only_while_color_picker_is_open() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pointer);
        app.live = true;
        app.capture_input = Some(CaptureInput::simulated());
        app.color_editor = Some(ColorTarget::Ink);
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.escape_enabled && app.mouse_passthrough);
        app.capture_input.as_ref().unwrap().press_escape();
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.color_editor.is_none() && app.live && app.tool == Tool::Pointer);
        assert!(!app.escape_enabled && app.mouse_passthrough);
    }

    #[test]
    fn fixes_ocr_crop_moves_from_empty_space_and_recognizes_once_after_release() {
        for (end, expected_min) in [
            (Pos2::new(650.0, 410.0), Pos2::new(400.0, 250.0)),
            (Pos2::new(450.0, 260.0), Pos2::new(200.0, 100.0)),
            (Pos2::new(-500.0, -500.0), Pos2::ZERO),
            (Pos2::new(2000.0, 1200.0), Pos2::new(540.0, 370.0)),
        ] {
            let (ctx, mut app) = ocr_app();
            let original = app.selection.unwrap();
            let document = app.document.snapshot();
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let start = Pos2::new(550.0, 360.0);
            let hover = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            assert_eq!(hover.platform_output.cursor_icon, egui::CursorIcon::Move);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let before_request = app.ocr_request;
            frame(&mut app, &ctx, &mut time, vec![button(start, true)]);
            assert_eq!(app.ocr_request, before_request);
            let moving = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start.lerp(end, 0.5))],
            );
            assert!(matches!(app.drag, Some(Drag::Region(_, crop)) if crop == original));
            assert_eq!(moving.platform_output.cursor_icon, egui::CursorIcon::Move);
            let moving_request = app.ocr_request;
            assert!(moving_request > before_request);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start.lerp(end, 0.75))],
            );
            assert_eq!(app.ocr_request, moving_request);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![
                    button(end, false),
                    egui::Event::PointerMoved(Pos2::new(400.0, 300.0)),
                ],
            );
            assert_eq!(
                app.selection,
                Some(Rect::from_min_size(expected_min, original.size()))
            );
            assert_eq!(app.ocr_origin, expected_min);
            assert!(app.show_ocr && app.drag.is_none());
            assert!(app.ocr_request > moving_request);
            let completed_request = app.ocr_request;
            frame(&mut app, &ctx, &mut time, Vec::new());
            assert_eq!(app.ocr_request, completed_request);
            assert!(app.document.snapshot() == document);
        }
    }

    #[test]
    fn fixes_ocr_crop_movement_preserves_word_and_qr_interactions() {
        let (ctx, mut app) = ocr_app();
        let original = app.selection;
        let request = app.ocr_request;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        click(&mut app, &ctx, &mut time, Pos2::new(550.0, 360.0));
        assert_eq!(app.selection, original);
        assert_eq!(app.ocr_request, request);
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[Pos2::new(320.0, 229.0), Pos2::new(425.0, 229.0)],
        );
        assert_eq!(app.ocr_selection.range(), Some(0..=1));
        assert_eq!(app.selection, original);
        app.ocr_origin = Pos2::new(300.0, 200.0);
        app.qr_codes = vec![qr::Code {
            text: "QR".into(),
            bounds: [350.0, 0.0, 45.0, 45.0],
        }];
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[Pos2::new(670.0, 220.0), Pos2::new(710.0, 280.0)],
        );
        assert_eq!(app.qr_selected, Some(0));
        assert_eq!(app.selection, original);
        assert_eq!(app.ocr_request, request);
    }

    #[test]
    fn fixes_ocr_crop_reselects_outside_in_all_directions_and_ignores_stale_results() {
        for (start, end) in [
            (Pos2::new(100.0, 100.0), Pos2::new(260.0, 180.0)),
            (Pos2::new(950.0, 100.0), Pos2::new(600.0, 300.0)),
            (Pos2::new(100.0, 550.0), Pos2::new(450.0, 350.0)),
            (Pos2::new(950.0, 550.0), Pos2::new(850.0, 480.0)),
        ] {
            let (ctx, mut app) = ocr_app();
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let original = app.selection;
            let before = app.document.snapshot();
            let old_request = app.ocr_request;
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start), button(start, true)],
            );
            assert_eq!(
                app.selection, original,
                "A press alone must keep the current crop"
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start.lerp(end, 0.5))],
            );
            assert!(matches!(app.drag, Some(Drag::Select(_, previous)) if previous == original));
            let dragging_request = app.ocr_request;
            assert!(dragging_request > old_request);
            app.sender
                .send((
                    old_request,
                    RecognitionReply::Text(Ok(ocr::Recognition {
                        lines: vec![ocr::Line {
                            text: "stale".into(),
                            words: Vec::new(),
                        }],
                    })),
                ))
                .unwrap();
            app.sender
                .send((
                    old_request,
                    RecognitionReply::Qr(vec![qr::Code {
                        text: "stale".into(),
                        bounds: [0.0, 0.0, 20.0, 20.0],
                    }]),
                ))
                .unwrap();
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start.lerp(end, 0.75))],
            );
            assert_eq!(
                output.platform_output.cursor_icon,
                egui::CursorIcon::Crosshair
            );
            assert_eq!(
                app.ocr_request, dragging_request,
                "Do not recognize during the gesture"
            );
            assert!(app.ocr_busy && app.qr_busy && app.ocr_text.is_empty());
            assert!(app.ocr_selection.words.is_empty() && app.qr_codes.is_empty());
            // The release position wins over a later hover event in the same frame.
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![
                    button(end, false),
                    egui::Event::PointerMoved(Pos2::new(500.0, 300.0)),
                ],
            );
            let expected = Rect::from_two_pos(start, end);
            assert_eq!(app.selection, Some(expected));
            assert_eq!(app.ocr_origin, expected.min);
            assert!(app.show_ocr && app.tool == Tool::Move && app.drag.is_none());
            assert!(app.ocr_request > dragging_request);
            let finished_request = app.ocr_request;
            frame(&mut app, &ctx, &mut time, Vec::new());
            assert_eq!(
                app.ocr_request, finished_request,
                "Recognize once on release"
            );
            assert!(app.document.snapshot() == before);
        }
    }

    #[test]
    fn fixes_ocr_crop_outside_click_preserves_region_and_empty_drag_restores_it() {
        let (ctx, mut app) = ocr_app();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let original = app.selection;
        let old_request = app.ocr_request;
        let start = Pos2::new(100.0, 100.0);
        click(&mut app, &ctx, &mut time, start);
        assert_eq!(app.selection, original);
        assert_eq!(app.ocr_request, old_request);
        assert!(app.show_ocr);
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[start, Pos2::new(100.0, 140.0), Pos2::new(100.0, 180.0)],
        );
        assert_eq!(app.selection, original);
        assert_eq!(app.ocr_origin, original.unwrap().min);
        assert!(app.show_ocr && app.drag.is_none());
    }

    #[test]
    fn fixes_ocr_crop_reselection_preserves_text_handles_outside_the_crop() {
        let (ctx, mut app) = ocr_app();
        for word in &mut app.ocr_selection.words[2..] {
            word.bounds = word.bounds.translate(Vec2::new(0.0, 175.0));
        }
        app.ocr_selection.select(2, false);
        let original = app.selection;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let screen = ctx.content_rect();
        let handle = app.ocr_handles(screen).unwrap()[1];
        assert!(!original.unwrap().contains(handle));
        assert!(!app.ocr_can_drag_crop_at(handle, screen));
        let old_request = app.ocr_request;
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[handle, Pos2::new(425.0, 460.0)],
        );
        assert_eq!(app.selection, original);
        assert_eq!(app.ocr_request, old_request);
        assert_eq!(app.ocr_selection.range(), Some(2..=3));
    }

    #[test]
    fn fixes_ocr_crop_resizes_from_all_handles_and_refreshes_once_on_release() {
        let cases = [
            (
                Pos2::new(300.0, 200.0),
                Pos2::new(270.0, 180.0),
                [270.0, 180.0, 800.0, 450.0],
            ),
            (
                Pos2::new(550.0, 200.0),
                Pos2::new(550.0, 180.0),
                [300.0, 180.0, 800.0, 450.0],
            ),
            (
                Pos2::new(800.0, 200.0),
                Pos2::new(830.0, 180.0),
                [300.0, 180.0, 830.0, 450.0],
            ),
            (
                Pos2::new(800.0, 325.0),
                Pos2::new(830.0, 325.0),
                [300.0, 200.0, 830.0, 450.0],
            ),
            (
                Pos2::new(800.0, 450.0),
                Pos2::new(830.0, 470.0),
                [300.0, 200.0, 830.0, 470.0],
            ),
            (
                Pos2::new(550.0, 450.0),
                Pos2::new(550.0, 470.0),
                [300.0, 200.0, 800.0, 470.0],
            ),
            (
                Pos2::new(300.0, 450.0),
                Pos2::new(270.0, 470.0),
                [270.0, 200.0, 800.0, 470.0],
            ),
            (
                Pos2::new(300.0, 325.0),
                Pos2::new(270.0, 325.0),
                [270.0, 200.0, 800.0, 450.0],
            ),
        ];
        for (start, end, [left, top, right, bottom]) in cases {
            let (ctx, mut app) = ocr_app();
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let before = app.document.snapshot();
            let old_request = app.ocr_request;
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert!(matches!(app.drag, Some(Drag::Resize(..))), "{start:?}");
            assert!(app.show_ocr && app.ocr_selection.words.is_empty());
            let resizing_request = app.ocr_request;
            assert!(resizing_request > old_request);
            app.sender
                .send((
                    old_request,
                    RecognitionReply::Qr(vec![qr::Code {
                        text: "stale".into(),
                        bounds: [0.0, 0.0, 20.0, 20.0],
                    }]),
                ))
                .unwrap();
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start.lerp(end, 0.5))],
            );
            assert_eq!(
                app.ocr_request, resizing_request,
                "Recognition restarted during the drag"
            );
            assert!(app.qr_codes.is_empty());
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![
                    egui::Event::PointerButton {
                        pos: end,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(Pos2::new(450.0, 300.0)),
                ],
            );
            assert_eq!(
                app.selection,
                Some(Rect::from_min_max(
                    Pos2::new(left, top),
                    Pos2::new(right, bottom)
                )),
                "{start:?}"
            );
            assert!(app.drag.is_none() && app.show_ocr && app.tool == Tool::Move);
            assert!(app.ocr_request > resizing_request);
            assert_eq!(app.ocr_origin, Pos2::new(left, top));
            assert!(app.document.snapshot() == before);
        }
    }

    #[test]
    fn fixes_ocr_resize_preserves_word_selection_at_the_crop_edge() {
        let (ctx, mut app) = ocr_app();
        app.ocr_selection.words[0].bounds = app.ocr_selection.words[0]
            .bounds
            .translate(Vec2::new(-9.0, 0.0));
        let crop = app.selection;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        click(&mut app, &ctx, &mut time, Pos2::new(303.0, 229.0));
        assert_eq!(app.ocr_selection.range(), Some(0..=0));
        assert_eq!(app.selection, crop);
        let handle = app.ocr_handles(ctx.content_rect()).unwrap()[0];
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[handle, handle + Vec2::new(70.0, 0.0)],
        );
        assert_eq!(app.ocr_selection.range(), Some(0..=1));
        assert_eq!(app.selection, crop);
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[Pos2::new(800.0, 325.0), Pos2::new(300.0, 325.0)],
        );
        assert_eq!(
            app.selection, crop,
            "An empty crop should restore the previous region"
        );
        assert!(app.show_ocr && app.drag.is_none());
    }

    #[test]
    fn a_tool_click_changes_its_highlight_in_the_clicked_frame() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let move_button = app.move_button.unwrap().center();
        let pen_button = app.pen_button.unwrap().center();
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(pen_button)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pen_button,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pen_button,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.tool == Tool::Pen);
        let highlighted = |point| {
            output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.rect.contains(point) && rect.fill == Color32::from_rgb(208, 219, 238)))
        };
        assert!(highlighted(pen_button));
        assert!(!highlighted(move_button));
    }

    #[test]
    fn drawing_and_crop_feedback_use_current_input_and_keep_the_brush_texture() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.select_tool(Tool::Pen);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = Pos2::new(650.0, 180.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            app.document.marks.len(),
            1,
            "The brush must start on press, before any drag threshold"
        );
        let texture = app.marks[0].texture.id();
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture)));
        for point in [Pos2::new(660.0, 185.0), Pos2::new(664.0, 186.0)] {
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(point)],
            );
            assert_eq!(app.marks[0].texture.id(), texture);
            assert_eq!(app.marks[0].mark.points.last(), Some(&[point.x, point.y]));
            if point.x == 664.0 {
                assert!(
                    output
                        .textures_delta
                        .set
                        .iter()
                        .any(|(id, delta)| *id == texture && delta.pos.is_some()),
                    "A small brush movement should upload only a patch"
                );
            }
        }
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: Pos2::new(664.0, 186.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            app.marks[0].raster.is_none(),
            "Release the CPU brush buffer after the gesture"
        );
        app.select_tool(Tool::Move);
        let corner = app.selection.unwrap().right_bottom();
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(corner)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: corner,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let current = Pos2::new(850.0, 480.0);
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(current)],
        );
        assert_eq!(app.selection.unwrap().right_bottom(), current);
        let dim = Rect::from_min_max(
            Pos2::new(current.x, app.selection.unwrap().top()),
            Pos2::new(ctx.content_rect().right(), current.y),
        );
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.rect == dim && rect.fill == Color32::from_black_alpha(150))),
            "The dimmed area must follow the current crop in the same frame");
    }

    #[test]
    fn translation_uses_selected_words_or_corrected_text_and_never_sends_qr_contents() {
        let (_, mut app) = ocr_app();
        assert_eq!(app.translation_input().unwrap().text, app.ocr_text);
        app.ocr_selection.select(2, false);
        app.ocr_selection.select(3, true);
        assert_eq!(app.translation_input().unwrap().text, "second line!");
        app.translation_language = 1;
        assert_eq!(app.translation_input().unwrap().target, "en");
        app.ocr_edit = true;
        app.ocr_text = "Исправленный текст".into();
        assert_eq!(app.translation_input().unwrap().text, app.ocr_text);
        app.ocr_busy = true;
        assert!(app.translation_input().is_none());
        app.ocr_busy = false;
        app.qr_selected = Some(0);
        assert!(app.translation_input().is_none());
        app.qr_selected = None;
        app.show_ocr = false;
        assert!(app.translation_input().is_none());
    }

    #[test]
    fn inline_translation_displays_and_copies_the_result_without_altering_the_screenshot() {
        let (ctx, mut app) = ocr_app();
        let mut time = 0.0;
        let before = app
            .output(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)))
            .unwrap();
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let panel = app.ocr_controls_rect.unwrap();
        assert!(
            panel.height() <= 30.0 && panel.width() <= 288.0,
            "Collapsed OCR panel is too large: {panel:?}"
        );
        assert!(app.translate_button.is_none());
        let toggle = app.translation_toggle_button.unwrap().center();
        click(&mut app, &ctx, &mut time, toggle);
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.translation_expanded);
        assert!(app.translate_button.unwrap().1);
        assert!(!app.translation.busy && app.translation.result.is_none());
        let (job, _) = app.translation.start().unwrap();
        app.sender
            .send((
                app.ocr_request,
                RecognitionReply::Translation(job, Ok("Translated text".into())),
            ))
            .unwrap();
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert_eq!(app.translation.result.as_deref(), Some("Translated text"));
        assert_eq!(app.output(ctx.content_rect()).unwrap(), before);
        assert!(!app.finish_next_frame);
        let button = app.translation_copy_button.unwrap();
        assert!(ctx.content_rect().contains_rect(button));
        let point = button.center();
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(point)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(output.platform_output.commands.iter().any(|command|
            matches!(command, egui::OutputCommand::CopyText(text) if text == "Translated text")),
            "Copy did not fire: {:?}, button {:?}, layer {:?}, current button {:?}", output.platform_output.commands, button, ctx.layer_id_at(point), app.translation_copy_button);
        assert!(app.finish_next_frame);
    }

    #[test]
    fn a_failed_translation_keeps_ocr_available_and_can_be_retried_without_opening_a_browser() {
        let (ctx, mut app) = ocr_app();
        app.translation_expanded = true;
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        let (job, _) = app.translation.start().unwrap();
        app.sender
            .send((
                app.ocr_request,
                RecognitionReply::Translation(job, Err("Нет соединения".into())),
            ))
            .unwrap();
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.show_ocr && !app.finish_next_frame);
        assert_eq!(app.translation.error.as_deref(), Some("Нет соединения"));
        assert!(app.translate_button.unwrap().1);
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .all(|command| !matches!(command, egui::OutputCommand::OpenUrl(_)))
        );
        let (retry, _) = app.translation.start().unwrap();
        let old_ocr = app.ocr_request;
        app.close_ocr();
        app.sender
            .send((
                old_ocr,
                RecognitionReply::Translation(retry, Ok("Late result".into())),
            ))
            .unwrap();
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(!app.translation.busy && app.translation.result.is_none());
    }

    #[test]
    fn ocr_with_translation_and_text_editing_fits_a_short_screen() {
        let (ctx, mut app) = ocr_app();
        app.ocr_edit = true;
        app.translation_expanded = true;
        app.selection = Some(Rect::from_min_max(
            Pos2::new(300.0, 150.0),
            Pos2::new(800.0, 300.0),
        ));
        app.translation.sync(app.translation_input());
        let (job, _) = app.translation.start().unwrap();
        app.translation
            .finish(job, Ok("Long translated paragraph.\n".repeat(30)));
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 390.0));
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| app.ui(ctx),
            );
        }
        let panel = app.ocr_controls_rect.unwrap();
        assert!(
            screen.contains_rect(app.palette_rect.unwrap()),
            "OCR panel exceeds the available screen: {panel:?}"
        );
    }

    #[test]
    fn screenshot_text_selection_drags_across_rows_adjusts_handles_and_copies_text_only() {
        let (ctx, mut app) = ocr_app();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let crop = app.selection;
        let before = app.document.snapshot();
        let word = |index: usize| {
            Pos2::new(
                337.0 + (index % 2) as f32 * 70.0,
                229.0 + (index / 2) as f32 * 40.0,
            )
        };
        let hovered = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(word(0))],
        );
        assert_eq!(hovered.platform_output.cursor_icon, egui::CursorIcon::Text);
        for (start, end) in [(0, 3), (3, 0)] {
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[word(start), word(1), word(end)],
            );
            assert_eq!(
                app.ocr_selection.selected_text().as_deref(),
                Some("Первый текст,\nsecond line!")
            );
        }
        let left = app.ocr_handles(ctx.content_rect()).unwrap()[0];
        drag_path(&mut app, &ctx, &mut time, &[left, word(1)]);
        assert_eq!(
            app.ocr_selection.selected_text().as_deref(),
            Some("текст,\nsecond line!")
        );
        let right = app.ocr_handles(ctx.content_rect()).unwrap()[1];
        drag_path(&mut app, &ctx, &mut time, &[right, word(2)]);
        assert_eq!(
            app.ocr_selection.selected_text().as_deref(),
            Some("текст,\nsecond")
        );
        assert_eq!(app.selection, crop);
        assert!(app.document.snapshot() == before);
        assert!(app.document.undo.is_empty());
        assert_eq!(
            app.output(ctx.content_rect()).unwrap(),
            RgbaImage::from_pixel(500, 250, image::Rgba([255; 4]))
        );

        click(&mut app, &ctx, &mut time, Pos2::new(600.0, 350.0));
        assert!(app.ocr_selection.range().is_none());
        let empty_copy = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(
            !empty_copy
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(
                    command,
                    egui::OutputCommand::CopyImage(_) | egui::OutputCommand::CopyText(_)
                ))
        );
        assert!(!app.finish_next_frame);

        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
        );
        assert_eq!(app.ocr_selection.range(), Some(0..=3));
        let copied = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(copied.platform_output.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "Первый текст,\nsecond line!")));
        assert!(
            !copied
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyImage(_)))
        );
        assert!(app.finish_next_frame);
    }

    #[test]
    fn ocr_drag_stays_on_the_clicked_row_with_overlapping_line_boxes_at_multiple_scales() {
        for image_scale in [1, 2] {
            let (ctx, mut app) = ocr_app();
            app.document.base =
                RgbaImage::from_pixel(1040 * image_scale, 620 * image_scale, image::Rgba([255; 4]));
            let scale = image_scale as f32;
            let word = |text: &str, bounds: [f32; 4]| ocr::Word {
                text: text.into(),
                bounds: bounds.map(|value| value * scale),
            };
            let recognition = ocr::Recognition {
                lines: vec![
                    ocr::Line {
                        text: "Верхняя строка".into(),
                        words: vec![word("Верхняя строка", [280.0, 0.0, 100.0, 70.0])],
                    },
                    ocr::Line {
                        text: "первая строка".into(),
                        words: vec![
                            word("первая", [10.0, 40.0, 50.0, 12.0]),
                            word("строка", [75.0, 40.0, 55.0, 12.0]),
                        ],
                    },
                ],
            };
            app.ocr_text = recognition.text();
            app.ocr_selection =
                TextSelection::new(&recognition, Pos2::new(300.0 * scale, 200.0 * scale));
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    Pos2::new(330.0, 246.0),
                    Pos2::new(360.0, 246.0),
                    Pos2::new(400.0, 246.0),
                ],
            );
            assert_eq!(
                app.ocr_selection.selected_text().as_deref(),
                Some("первая строка"),
                "image scale {image_scale}"
            );
            assert_eq!(app.ocr_selection.range(), Some(1..=2));
            let output = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
            assert!(output.platform_output.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "первая строка")));
        }
    }

    #[test]
    fn ocr_starting_on_a_word_near_the_previous_rows_handle_starts_a_new_selection() {
        let (ctx, mut app) = ocr_app();
        for word in &mut app.ocr_selection.words[2..] {
            word.bounds = word.bounds.translate(Vec2::new(0.0, -18.0));
        }
        app.ocr_selection.select(0, false);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = Pos2::new(318.0, 251.0);
        assert_eq!(app.ocr_selection.word_at(start), Some(2));
        assert_eq!(
            start.distance(app.ocr_handles(ctx.content_rect()).unwrap()[0]),
            10.0
        );
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[start, Pos2::new(360.0, 251.0), Pos2::new(402.0, 251.0)],
        );
        assert_eq!(
            app.ocr_selection.selected_text().as_deref(),
            Some("second line!")
        );
    }

    #[test]
    fn ocr_short_drag_keeps_both_tiny_words_when_the_gesture_is_still_a_click() {
        let (ctx, mut app) = ocr_app();
        let recognition = ocr::Recognition {
            lines: vec![ocr::Line {
                text: "I I".into(),
                words: vec![
                    ocr::Word {
                        text: "I".into(),
                        bounds: [10.0, 20.0, 2.0, 8.0],
                    },
                    ocr::Word {
                        text: "I".into(),
                        bounds: [13.0, 20.0, 2.0, 8.0],
                    },
                ],
            }],
        };
        app.ocr_selection = TextSelection::new(&recognition, Pos2::new(300.0, 200.0));
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[
                Pos2::new(311.0, 224.0),
                Pos2::new(312.5, 224.0),
                Pos2::new(314.0, 224.0),
            ],
        );
        assert_eq!(app.ocr_selection.selected_text().as_deref(), Some("I I"));
    }

    #[test]
    fn ocr_drag_ends_at_the_release_position_even_if_the_pointer_moves_up_in_the_same_frame() {
        let (ctx, mut app) = ocr_app();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = Pos2::new(335.0, 269.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(Pos2::new(365.0, 269.0))],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::PointerMoved(Pos2::new(405.0, 269.0)),
                egui::Event::PointerButton {
                    pos: Pos2::new(405.0, 269.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(Pos2::new(335.0, 229.0)),
            ],
        );
        assert_eq!(
            app.ocr_selection.selected_text().as_deref(),
            Some("second line!")
        );
    }

    #[test]
    fn text_selection_handles_keep_their_grab_offset_above_a_tightly_spaced_row() {
        let (ctx, mut app) = ocr_app();
        for word in &mut app.ocr_selection.words[2..] {
            word.bounds = word.bounds.translate(Vec2::new(0.0, -18.0));
        }
        app.ocr_selection.select_all();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let left = app.ocr_handles(ctx.content_rect()).unwrap()[0];
        assert_eq!(
            app.ocr_selection.word_at(left),
            Some(2),
            "The handle visually overlaps the next row"
        );
        click(&mut app, &ctx, &mut time, left);
        assert_eq!(
            app.ocr_selection.range(),
            Some(0..=3),
            "Pressing a handle must not select the word below it"
        );
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[left, left + Vec2::new(70.0, 0.0)],
        );
        assert_eq!(
            app.ocr_selection.range(),
            Some(1..=3),
            "Horizontal movement stays on the endpoint's text row"
        );
        let right = app.ocr_handles(ctx.content_rect()).unwrap()[1];
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[right, right - Vec2::new(70.0, 0.0)],
        );
        assert_eq!(app.ocr_selection.range(), Some(1..=2));
    }

    #[test]
    fn leaving_ocr_preserves_the_crop_and_ignores_an_old_worker_result() {
        let (ctx, mut app) = ocr_app();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let crop = app.selection;
        let request = app.ocr_request;
        let escaped = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.show_ocr && app.tool == Tool::Move);
        assert_eq!(app.selection, crop);
        assert!(
            !escaped
                .viewport_output
                .values()
                .any(|output| output.commands.contains(&egui::ViewportCommand::Close))
        );
        app.sender
            .send((
                request,
                RecognitionReply::Text(Ok(ocr::Recognition::default())),
            ))
            .unwrap();
        app.sender
            .send((
                request,
                RecognitionReply::Qr(vec![qr::Code {
                    text: "https://example.com/stale".into(),
                    bounds: [20.0, 20.0, 80.0, 80.0],
                }]),
            ))
            .unwrap();
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(!app.show_ocr);
        assert_eq!(app.ocr_text, "Первый текст,\nsecond line!");
        assert!(app.ocr_selection.words.is_empty());
        assert!(app.qr_codes.is_empty());
        app.show_ocr = true;
        app.select_tool(Tool::Pen);
        assert!(!app.show_ocr && app.tool == Tool::Pen);
    }

    fn qr_app() -> (egui::Context, ScreenText) {
        let (ctx, mut app) = ocr_app();
        app.ocr_origin = Pos2::new(300.0, 200.0);
        app.qr_codes = vec![
            qr::Code {
                text: "https://example.com/qr".into(),
                bounds: [250.0, 0.0, 45.0, 45.0],
            },
            qr::Code {
                text: "WIFI:T:WPA;S:Дом;P:password;;".into(),
                bounds: [350.0, 0.0, 45.0, 45.0],
            },
        ];
        app.select_qr(0);
        (ctx, app)
    }

    #[test]
    fn detach_omits_the_frozen_background_and_pointer_passes_input_to_other_windows() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.capture_input = Some(CaptureInput::simulated());
        let original = app.document.base.clone();
        let mut time = 0.0;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        app.toggle_detach(&ctx, ctx.content_rect());
        app.select_tool(Tool::Pointer);
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.live && app.mouse_passthrough && app.tool == Tool::Pointer);
        assert_eq!(app.selection, Some(ctx.content_rect()));
        assert_eq!(app.document.base, original);
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == app.background.id())));
        assert_eq!(
            eframe::App::clear_color(&app, &egui::Visuals::light()),
            [0.0; 4]
        );
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::MousePassthrough(true))
        );
        app.capture_input.as_ref().unwrap().press_escape();
        let output = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(!app.finish_next_frame);
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyImage(_)))
        );
        assert!(
            !output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
        app.select_tool(Tool::Move);
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.live && !app.mouse_passthrough);
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::MousePassthrough(false))
        );
    }

    #[test]
    fn detach_pointer_button_is_separate_from_move_and_returns_to_move_on_attach() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        let original = app.selection;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.pointer_button.is_none());
        let detach = app.detach_button.unwrap().center();
        click(&mut app, &ctx, &mut time, detach);
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.live && app.mouse_passthrough && app.tool == Tool::Pointer);
        let pointer = app.pointer_button.unwrap();
        assert!(app.palette_rect.unwrap().contains_rect(pointer));
        assert!(pointer.right() < app.move_button.unwrap().left());
        assert!(!pointer.intersects(app.palette_grip.unwrap()));
        click(&mut app, &ctx, &mut time, pointer.center());
        assert!(app.live && app.mouse_passthrough && app.tool == Tool::Pointer);
        let move_button = app.move_button.unwrap().center();
        click(&mut app, &ctx, &mut time, move_button);
        assert!(app.live && !app.mouse_passthrough && app.tool == Tool::Move);
        click(&mut app, &ctx, &mut time, pointer.center());
        click(&mut app, &ctx, &mut time, detach);
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(!app.live && !app.mouse_passthrough && app.tool == Tool::Move);
        assert!(app.pointer_button.is_none());
        assert_eq!(app.selection, original);
    }

    #[test]
    fn detach_move_drags_notes_and_keeps_editor_shortcuts_without_changing_the_crop() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        app.document.notes.push(TextNote {
            x: 350.0,
            y: 250.0,
            text: "Переместить".into(),
            ..app.template.clone()
        });
        let original = app.document.notes[0].clone();
        let crop = app.selection;
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        app.toggle_detach(&ctx, ctx.content_rect());
        app.select_tool(Tool::Move);
        frame(&mut app, &ctx, &mut time, Vec::new());
        let start = Pos2::new(360.0, 260.0);
        let end = Pos2::new(900.0, 150.0);
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[start, Pos2::new(600.0, 200.0), end],
        );
        assert_eq!(app.selected_note, Some(0));
        assert_eq!(
            (app.document.notes[0].x, app.document.notes[0].y),
            (890.0, 140.0)
        );
        assert_eq!(app.selection, Some(ctx.content_rect()));
        assert_eq!(app.selection_before_detach, crop);
        assert!(!app.mouse_passthrough && app.escape_enabled);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
        );
        assert_eq!(
            (app.document.notes[0].x, app.document.notes[0].y),
            (original.x, original.y)
        );
        assert!(!app.document.redo.is_empty());
        click(&mut app, &ctx, &mut time, start);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![key(egui::Key::Delete, egui::Modifiers::NONE)],
        );
        assert!(app.document.notes.is_empty());
        assert_eq!(app.selection_before_detach, crop);
    }

    #[test]
    fn detach_move_never_creates_moves_or_resizes_an_invisible_crop() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        let crop = app.selection;
        app.toggle_detach(&ctx, ctx.content_rect());
        app.select_tool(Tool::Move);
        frame(&mut app, &ctx, &mut time, Vec::new());
        for start in [
            Pos2::new(0.0, 0.0),
            Pos2::new(1040.0, 310.0),
            Pos2::new(520.0, 620.0),
            Pos2::new(400.0, 350.0),
            Pos2::new(300.0, 200.0),
        ] {
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            assert_eq!(
                output.platform_output.cursor_icon,
                egui::CursorIcon::Default
            );
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[start, Pos2::new(600.0, 350.0), Pos2::new(650.0, 380.0)],
            );
            assert!(app.drag.is_none());
            assert_eq!(app.selection, Some(ctx.content_rect()));
            assert_eq!(app.selection_before_detach, crop);
        }
        app.toggle_detach(&ctx, ctx.content_rect());
        assert_eq!(app.selection, crop);
    }

    #[test]
    fn freezing_a_live_screen_preserves_annotations_and_uses_the_current_pixels_once() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.document.marks.push(Mark {
            kind: MarkKind::Highlighter,
            points: vec![[350.0, 250.0], [500.0, 250.0]],
            width: 18.0,
            color: [244, 37, 48, 75],
        });
        let crop = app.selection;
        let mut time = 0.0;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        app.toggle_detach(&ctx, ctx.content_rect());
        let latest = RgbaImage::from_pixel(1040, 620, image::Rgba([25, 175, 95, 255]));
        app.finish_live(&ctx, latest.clone()).unwrap();
        assert!(!app.live);
        assert_eq!(app.document.base, latest);
        assert_eq!(app.document.marks.len(), 1);
        assert_eq!(app.selection, crop);
        assert!(app.selection_before_detach.is_none());
        let expected = app.document.flatten(&app.fonts);
        let output = app.output(ctx.content_rect()).unwrap();
        assert_eq!(*output.get_pixel(0, 0), image::Rgba([25, 175, 95, 255]));
        assert_eq!(
            output,
            image::imageops::crop_imm(&expected, 300, 200, 500, 250).to_image()
        );
        assert!(output.get_pixel(100, 50)[1] > 125); // A second pass of the marker would darken this further.
        let changed_crop = Rect::from_min_max(Pos2::new(50.0, 60.0), Pos2::new(240.0, 220.0));
        app.selection = Some(changed_crop);
        app.toggle_detach(&ctx, ctx.content_rect());
        assert_eq!(app.selection_before_detach, Some(changed_crop));
        assert!(app.finish_live(&ctx, RgbaImage::new(1, 1)).is_err());
        assert!(app.live);
        assert_eq!(app.selection_before_detach, Some(changed_crop));
        assert_eq!(app.document.base, latest);
        app.finish_live(&ctx, latest).unwrap();
        assert_eq!(app.selection, Some(changed_crop));
        assert!(app.selection_before_detach.is_none());
    }

    #[test]
    fn detach_from_a_small_crop_copies_and_autosaves_the_entire_screen_at_different_scales() {
        for scale in [1, 2] {
            let (ctx, mut app) = ocr_app();
            app.show_ocr = false;
            let (width, height) = (1040 * scale, 620 * scale);
            let background = image::Rgba([20, 110, 210, 255]);
            app.document.base = RgbaImage::from_pixel(width, height, background);
            app.document.marks.push(Mark {
                kind: MarkKind::Pen,
                points: vec![[950.0 * scale as f32, 550.0 * scale as f32]],
                width: 6.0,
                color: [244, 37, 48, 255],
            });
            app.settings.autosave = true;
            app.settings.autosave_when = AutosaveWhen::Copy;
            let directory = settings::tests::directory("detach-full-screen");
            app.settings.save_directory = directory.clone();
            let mut time = 0.0;
            for _ in 0..3 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            assert_ne!(app.selection, Some(ctx.content_rect()));
            let crop = app.selection;
            app.toggle_detach(&ctx, ctx.content_rect());
            assert_eq!(
                app.crop_bounds(ctx.content_rect()),
                Some((0, 0, width, height))
            );
            let expected = app.document.flatten(&app.fonts);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0))),
                    ..Default::default()
                },
                |ctx| app.copy(ctx, ctx.content_rect()),
            );
            let copied = output
                .platform_output
                .commands
                .iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyImage(image) => Some(image),
                    _ => None,
                })
                .expect("Copy must produce a full-screen image");
            assert_eq!(copied.size, [width as usize, height as usize]);
            assert_eq!(copied.pixels[0], Color32::from_rgb(20, 110, 210));
            let files: Vec<_> = std::fs::read_dir(&directory)
                .unwrap()
                .map(|file| file.unwrap().path())
                .collect();
            assert_eq!(files.len(), 1);
            let saved = image::open(&files[0]).unwrap().to_rgba8();
            assert_eq!(saved, expected);
            assert_eq!(*saved.get_pixel(width - 1, height - 1), background);
            assert_eq!(
                *saved.get_pixel(950 * scale, 550 * scale),
                image::Rgba([244, 37, 48, 255])
            );
            assert!(!app.live && app.finish_next_frame);
            assert_eq!(app.selection, crop);
            assert!(app.selection_before_detach.is_none());
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn direct_detach_starts_with_the_pointer_and_a_full_screen_area() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.start_live = true;
        let mut time = 0.0;
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.live && app.tool == Tool::Pointer && app.mouse_passthrough);
        assert_eq!(app.selection, Some(ctx.content_rect()));
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == app.background.id())));
        app.close(&ctx);
    }

    #[test]
    fn brush_cursor_matches_round_stamps_and_thickness_at_different_screen_scales() {
        for tool in [Tool::Pen, Tool::Highlighter] {
            for image_scale in [1, 2] {
                let (ctx, mut app) = ocr_app();
                app.show_ocr = false;
                app.document.base = RgbaImage::from_pixel(
                    1040 * image_scale,
                    620 * image_scale,
                    image::Rgba([255; 4]),
                );
                app.width = 30.0;
                app.highlighter_width = 44.0;
                app.select_tool(tool);
                let mut time = 0.0;
                for _ in 0..4 {
                    frame(&mut app, &ctx, &mut time, Vec::new());
                }
                let point = Pos2::new(450.0, 300.0);
                let before = app.output(ctx.content_rect()).unwrap();
                let output = frame_output(
                    &mut app,
                    &ctx,
                    &mut time,
                    vec![egui::Event::PointerMoved(point)],
                );
                let width = if tool == Tool::Highlighter {
                    44.0
                } else {
                    30.0
                };
                let radius = width / image_scale as f32 * 0.5;
                assert_eq!(
                    output.platform_output.cursor_icon,
                    egui::CursorIcon::Crosshair
                );
                assert_eq!(app.brush_radius(ctx.content_rect()), Some(radius));
                assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Circle(circle) if circle.center == point && circle.radius == radius && circle.stroke.color == Color32::BLACK)));
                assert_eq!(app.output(ctx.content_rect()).unwrap(), before);
                click(&mut app, &ctx, &mut time, point);
                assert_eq!(app.document.marks.len(), 1);
                assert_eq!(app.document.marks[0].width, width);
                let hover_button = app.move_button.unwrap().center();
                let output = frame_output(
                    &mut app,
                    &ctx,
                    &mut time,
                    vec![egui::Event::PointerMoved(hover_button)],
                );
                assert_ne!(output.platform_output.cursor_icon, egui::CursorIcon::None);
            }
        }
    }

    #[test]
    fn autosave_on_copy_includes_annotations_and_failure_keeps_the_editor_open() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.settings.autosave = true;
        let directory = settings::tests::directory("copy-with-annotations");
        app.settings.save_directory = directory.clone();
        app.document.notes.push(TextNote {
            x: 350.0,
            y: 240.0,
            text: "PNG annotation".into(),
            ..Default::default()
        });
        let mut time = 0.0;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let expected = app.output(ctx.content_rect()).unwrap();
        let output = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        let files: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        assert_eq!(image::open(&files[0]).unwrap().to_rgba8(), expected);
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyImage(_)))
        );
        assert!(app.finish_next_frame);
        app.finish_next_frame = false;
        let invalid = directory.join("file-instead-of-folder");
        std::fs::write(&invalid, "keep this file").unwrap();
        app.settings.save_directory = invalid;
        let output = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(app.error.is_some());
        assert!(!app.finish_next_frame);
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyImage(_)))
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn autosave_after_selection_saves_once_and_copy_does_not_duplicate_it() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.selection = None;
        app.settings.autosave = true;
        app.settings.autosave_when = AutosaveWhen::Selection;
        let directory = settings::tests::directory("after-selection");
        app.settings.save_directory = directory.clone();
        let mut time = 0.0;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(!directory.exists());
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[
                Pos2::new(250.0, 150.0),
                Pos2::new(480.0, 275.0),
                Pos2::new(700.0, 400.0),
            ],
        );
        assert!(
            directory.exists(),
            "selection={:?}, drag={}, error={:?}, autosave={}, when={:?}",
            app.selection,
            app.drag.is_some(),
            app.error,
            app.settings.autosave,
            app.settings.autosave_when
        );
        let files: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        assert_eq!(
            image::open(&files[0]).unwrap().to_rgba8(),
            app.output(ctx.content_rect()).unwrap()
        );
        assert!(!app.finish_next_frame);
        frame(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        assert!(app.finish_next_frame);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn configurable_editor_bindings_replace_the_old_tool_and_copy_shortcuts() {
        let (ctx, mut app) = ocr_app();
        app.show_ocr = false;
        app.settings.hotkeys.insert(
            Action::Pen,
            settings::Hotkey {
                key: b'K' as u16,
                control: true,
                alt: true,
                shift: false,
            },
        );
        app.settings.hotkeys.insert(
            Action::Copy,
            settings::Hotkey {
                key: b'C' as u16,
                control: true,
                alt: true,
                shift: false,
            },
        );
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut time = 0.0;
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![key(egui::Key::P, egui::Modifiers::NONE)],
        );
        assert!(app.tool == Tool::Move);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![key(
                egui::Key::K,
                egui::Modifiers::CTRL | egui::Modifiers::ALT,
            )],
        );
        assert!(app.tool == Tool::Pen);
        frame(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(!app.finish_next_frame);
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![key(
                egui::Key::C,
                egui::Modifiers::CTRL | egui::Modifiers::ALT,
            )],
        );
        assert!(app.finish_next_frame);
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyImage(_)))
        );
    }

    #[test]
    fn qr_canvas_selects_codes_and_words_and_copies_the_payload_without_changing_the_image() {
        let (ctx, mut app) = qr_app();
        let mut time = 0.0;
        let crop = app.selection;
        let before = app
            .output(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)))
            .unwrap();
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        click(&mut app, &ctx, &mut time, Pos2::new(337.0, 229.0));
        assert_eq!(app.qr_selected, None);
        assert_eq!(app.ocr_selection.selected_text().as_deref(), Some("Первый"));
        click(&mut app, &ctx, &mut time, Pos2::new(670.0, 220.0));
        assert_eq!(app.qr_selected, Some(1));
        assert!(app.ocr_selection.range().is_none());
        assert!(app.qr_open_button.is_none());
        assert_eq!(app.selection, crop);
        assert_eq!(app.output(ctx.content_rect()).unwrap(), before);
        let output = frame_output(&mut app, &ctx, &mut time, vec![egui::Event::Copy]);
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(text) if text == "WIFI:T:WPA;S:Дом;P:password;;")
        }));
        assert!(!output.platform_output.commands.iter().any(|command| {
            matches!(
                command,
                egui::OutputCommand::CopyImage(_) | egui::OutputCommand::OpenUrl(_)
            )
        }));
        assert!(app.finish_next_frame);
    }

    #[test]
    fn a_qr_link_opens_only_after_clicking_the_explicit_browser_button() {
        let (ctx, mut app) = qr_app();
        let mut time = 0.0;
        for _ in 0..4 {
            let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
            assert!(
                !output
                    .platform_output
                    .commands
                    .iter()
                    .any(|command| { matches!(command, egui::OutputCommand::OpenUrl(_)) })
            );
        }
        let position = app.qr_open_button.unwrap().center();
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(position)],
        );
        let mut opened = Vec::new();
        for pressed in [true, false] {
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            for command in output.platform_output.commands {
                if let egui::OutputCommand::OpenUrl(url) = command {
                    opened.push(url.url);
                }
            }
        }
        assert_eq!(opened, ["https://example.com/qr"]);
        assert!(app.finish_next_frame);
    }

    #[test]
    fn the_recognition_worker_reads_original_qr_pixels_without_windows_ocr_languages() {
        let (ctx, mut app) = ocr_app();
        let qr = qr::tests::sample("Привет из QR!", 4);
        image::imageops::overlay(&mut app.document.base, &qr, 340, 230);
        // An annotation covering the code must not be sent to either recognizer.
        app.document.notes.push(TextNote {
            x: 340.0,
            y: 230.0,
            text: "Аннотация поверх QR".into(),
            background: Some([255; 4]),
            ..Default::default()
        });
        let crop = app.selection;
        let mut time = 0.0;
        app.recognize(
            &ctx,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.ocr_busy || app.qr_busy {
            assert!(
                std::time::Instant::now() < deadline,
                "Recognition worker did not finish"
            );
            frame(&mut app, &ctx, &mut time, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.show_ocr);
        assert!(app.error.is_none());
        assert!(app.ocr_error.is_some());
        assert_eq!(app.qr_codes.len(), 1);
        assert_eq!(app.qr_codes[0].text, "Привет из QR!");
        assert_eq!(app.qr_selected, Some(0));
        assert_eq!(app.ocr_origin, Pos2::new(300.0, 200.0));
        assert!(
            app.qr_bounds(&app.qr_codes[0])
                .contains(Pos2::new(400.0, 290.0))
        );
        assert_eq!(app.selection, crop);
        app.close_ocr();
        assert!(app.qr_codes.is_empty() && app.qr_selected.is_none());
    }

    fn frame(app: &mut ScreenText, ctx: &egui::Context, time: &mut f64, events: Vec<egui::Event>) {
        let _ = frame_output(app, ctx, time, events);
    }

    fn frame_output(
        app: &mut ScreenText,
        ctx: &egui::Context,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        *time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0))),
            time: Some(*time),
            events,
            focused: true,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.ui(ctx))
    }

    fn click(app: &mut ScreenText, ctx: &egui::Context, time: &mut f64, position: Pos2) {
        frame(app, ctx, time, vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                time,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    }

    fn drag_path(app: &mut ScreenText, ctx: &egui::Context, time: &mut f64, path: &[Pos2]) {
        let start = path[0];
        let end = *path.last().unwrap();
        frame(app, ctx, time, vec![egui::Event::PointerMoved(start)]);
        frame(
            app,
            ctx,
            time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        for point in &path[1..path.len() - 1] {
            frame(app, ctx, time, vec![egui::Event::PointerMoved(*point)]);
        }
        frame(
            app,
            ctx,
            time,
            vec![
                egui::Event::PointerMoved(end),
                egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(app, ctx, time, Vec::new());
    }

    #[test]
    fn drawing_tools_can_start_outside_or_on_the_crop_and_export_only_the_crop() {
        let selection = Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(700.0, 450.0));
        for (tool, kind) in [
            (Tool::Pen, MarkKind::Pen),
            (Tool::Line, MarkKind::Line),
            (Tool::Arrow, MarkKind::Arrow),
            (Tool::Rectangle, MarkKind::Rectangle),
            (Tool::Highlighter, MarkKind::Highlighter),
        ] {
            let ctx = egui::Context::default();
            let fonts = Fonts::load().unwrap();
            let capture = Capture {
                image: RgbaImage::from_pixel(1040, 620, image::Rgba([255; 4])),
                x: 0,
                y: 0,
            };
            let mut app =
                ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
            app.selection = Some(selection);
            app.select_tool(tool);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            for start in [
                Pos2::new(100.0, 250.0),
                selection.left_center(),
                selection.left_top(),
            ] {
                let cursor = frame_output(
                    &mut app,
                    &ctx,
                    &mut time,
                    vec![egui::Event::PointerMoved(start)],
                );
                assert_eq!(
                    cursor.platform_output.cursor_icon,
                    egui::CursorIcon::Crosshair,
                    "Crop edges must not steal the drawing tool"
                );
                let end = Pos2::new(850.0, 350.0);
                drag_path(
                    &mut app,
                    &ctx,
                    &mut time,
                    &[start, Pos2::new(475.0, 300.0), end],
                );
                assert_eq!(
                    app.selection,
                    Some(selection),
                    "Drawing outside must not create or resize a crop"
                );
                assert_eq!(app.document.marks.len(), 1);
                let mark = &app.document.marks[0];
                assert!(mark.kind == kind);
                assert_eq!(mark.points.first(), Some(&[start.x, start.y]));
                assert_eq!(mark.points.last(), Some(&[end.x, end.y]));
                let snapshot = app.document.snapshot();
                let output = app.output(ctx.content_rect()).unwrap();
                assert_eq!(output.dimensions(), (400, 250));
                assert_ne!(
                    output,
                    RgbaImage::from_pixel(400, 250, image::Rgba([255; 4])),
                    "The part crossing the crop must be exported"
                );
                app.selection = Some(Rect::from_min_max(
                    Pos2::new(100.0, 100.0),
                    Pos2::new(950.0, 550.0),
                ));
                let expanded = app.output(ctx.content_rect()).unwrap();
                assert_eq!(expanded.dimensions(), (850, 450));
                assert_ne!(
                    *expanded.get_pixel((start.x - 100.0) as u32, (start.y - 100.0) as u32),
                    image::Rgba([255; 4]),
                    "Expanding the crop must reveal the retained stroke outside it"
                );
                assert!(app.document.snapshot() == snapshot);
                app.selection = Some(selection);
                assert_eq!(app.document.undo.len(), 1);
                app.undo(false);
                assert!(app.document.marks.is_empty());
                app.undo(true);
                assert!(app.document.snapshot() == snapshot);
                app.undo(false);
            }
        }
    }

    #[test]
    fn text_boxes_can_be_stretched_before_typing_without_changing_the_capture_crop() {
        for (start, end) in [
            (Pos2::new(100.0, 150.0), Pos2::new(280.0, 270.0)),
            (Pos2::new(280.0, 270.0), Pos2::new(100.0, 150.0)),
        ] {
            let ctx = egui::Context::default();
            let fonts = Fonts::load().unwrap();
            let capture = Capture {
                image: RgbaImage::new(1040, 620),
                x: 0,
                y: 0,
            };
            let mut app =
                ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
            let crop = Rect::from_min_max(Pos2::new(400.0, 250.0), Pos2::new(800.0, 500.0));
            app.selection = Some(crop);
            app.select_tool(Tool::Text);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let button = |point, pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            frame(&mut app, &ctx, &mut time, vec![button(start, true)]);
            let middle = start + (end - start) * 0.4;
            let preview = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(middle)],
            );
            assert!(
                matches!(app.drag,Some(Drag::TextBox(_,bounds)) if bounds==Rect::from_two_pos(start,middle))
            );
            assert_eq!(
                preview.platform_output.cursor_icon,
                egui::CursorIcon::Crosshair
            );
            assert!(
                app.document.notes.is_empty(),
                "Stretching the preview must not create a layer"
            );
            assert!(app.document.undo.is_empty());
            assert_eq!(app.selection, Some(crop));
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(end), button(end, false)],
            );
            for _ in 0..2 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let bounds = Rect::from_two_pos(start, end);
            let note = &app.document.notes[0];
            assert_eq!((note.x, note.y), (bounds.left(), bounds.top()));
            assert_eq!(
                note.box_size,
                Some([180.0, 120.0]),
                "The final release position sets the size in either direction"
            );
            assert!(app.text_input_rect.unwrap().min.distance(bounds.min) < 1.0);
            assert!((app.text_input_rect.unwrap().size() - bounds.size()).length() < 1.0);
            assert!(
                app.palette_rect
                    .unwrap()
                    .contains_rect(app.text_controls_rect.unwrap())
            );
            assert!(
                ctx.memory(|memory| memory.has_focus(egui::Id::new(("inline-note-input", 0usize))))
            );
            assert!(
                app.document.undo.is_empty(),
                "The empty sized field is still a draft"
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Text(
                    "Несколько слов, которые должны перенестись на следующую строку.".into(),
                )],
            );
            assert!(
                app.text_input_galley_size.unwrap().y > app.document.notes[0].size * 1.5,
                "Text must wrap at the width specified by dragging"
            );
            assert_eq!(app.document.undo.len(), 1);
            let typed = app.document.snapshot();
            app.undo(false);
            assert!(app.document.notes.is_empty());
            app.undo(true);
            assert!(
                app.document.snapshot() == typed,
                "Redo must restore the text and the dragged dimensions"
            );
            app.undo(false);
            frame(&mut app, &ctx, &mut time, Vec::new());
            click(&mut app, &ctx, &mut time, Pos2::new(500.0, 180.0));
            assert_eq!(
                app.document.notes[0].box_size, None,
                "A plain click must retain automatic sizing"
            );
            let escape = || egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut app, &ctx, &mut time, vec![escape()]);
            assert!(app.document.notes.is_empty());
            app.select_tool(Tool::Text);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            frame(&mut app, &ctx, &mut time, vec![button(start, true)]);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(middle)],
            );
            frame(&mut app, &ctx, &mut time, vec![escape()]);
            frame(&mut app, &ctx, &mut time, vec![button(middle, false)]);
            assert!(app.drag.is_none());
            assert!(app.tool == Tool::Move);
            assert!(
                app.document.notes.is_empty(),
                "Escape during stretching must cancel the new field"
            );
            assert_eq!(app.selection, Some(crop));
        }
    }

    #[test]
    fn text_can_be_created_and_moved_outside_the_crop_and_created_on_its_border() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::from_pixel(1040, 620, image::Rgba([255; 4])),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        let selection = Rect::from_min_max(Pos2::new(400.0, 250.0), Pos2::new(800.0, 500.0));
        app.selection = Some(selection);
        app.select_tool(Tool::Text);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let outside = Pos2::new(100.0, 150.0);
        let cursor = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(outside)],
        );
        assert_eq!(cursor.platform_output.cursor_icon, egui::CursorIcon::Text);
        click(&mut app, &ctx, &mut time, outside);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Text("Снаружи".into())],
        );
        assert_eq!(app.document.notes[0].text, "Снаружи");
        assert_eq!(
            (app.document.notes[0].x, app.document.notes[0].y),
            (100.0, 150.0)
        );
        assert_eq!(app.selection, Some(selection));
        assert_eq!(
            app.output(ctx.content_rect()).unwrap(),
            RgbaImage::from_pixel(400, 250, image::Rgba([255; 4]))
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.tool == Tool::Move);
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[
                outside + Vec2::splat(15.0),
                outside + Vec2::new(60.0, 30.0),
                outside + Vec2::new(115.0, 55.0),
            ],
        );
        assert_eq!(
            (app.document.notes[0].x, app.document.notes[0].y),
            (200.0, 190.0)
        );
        assert_eq!(app.selection, Some(selection));
        app.select_tool(Tool::Text);
        frame(&mut app, &ctx, &mut time, Vec::new());
        let border = selection.left_center();
        let cursor = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(border)],
        );
        assert_eq!(cursor.platform_output.cursor_icon, egui::CursorIcon::Text);
        click(&mut app, &ctx, &mut time, border);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Text("На границе".into())],
        );
        assert_eq!(app.document.notes.len(), 2);
        assert_eq!(app.document.notes[1].text, "На границе");
        assert_eq!(app.selection, Some(selection));
        assert_ne!(
            app.output(ctx.content_rect()).unwrap(),
            RgbaImage::from_pixel(400, 250, image::Rgba([255; 4]))
        );
    }

    #[test]
    fn text_toolbar_click_creates_an_editable_note_without_changing_the_capture_region() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: crate::document::demo_image(&fonts),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), true, NativeWindow(0));
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let selection = app.selection.unwrap();
        let text_button = app.text_button.unwrap().center();
        click(&mut app, &ctx, &mut time, text_button);
        assert!(
            app.tool == Tool::Text,
            "The text button must receive its own click"
        );
        assert_eq!(
            app.selection,
            Some(selection),
            "Toolbar clicks must not start a new region"
        );
        click(
            &mut app,
            &ctx,
            &mut time,
            selection.min + Vec2::new(60.0, 80.0),
        );
        let index = app.selected_note.expect("Text click must create a note");
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Text("Новая надпись".into())],
        );
        assert_eq!(app.document.notes[index].text, "Новая надпись");
        assert!(app.show_text_settings);
        for _ in 0..2 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let input = app
            .text_input_rect
            .expect("Text must be edited on the canvas");
        let controls = app
            .text_controls_rect
            .expect("Text controls must be visible");
        assert!(input.min.distance(selection.min + Vec2::new(60.0, 80.0)) < 1.0);
        assert!(
            app.palette_rect.unwrap().contains_rect(controls) && !controls.intersects(input),
            "Text controls must stay in the palette and leave the input visible"
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text("Вторая строка".into()),
            ],
        );
        assert_eq!(
            app.document.notes[index].text,
            "Новая надпись\nВторая строка"
        );
        assert!(ctx.wants_keyboard_input());
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
        );
        assert_eq!(app.document.notes[index].text, "Новая надпись");
        assert!(
            app.redo_button.unwrap().1,
            "Text undo must also enable the toolbar redo button"
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Y,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
        );
        assert_eq!(
            app.document.notes[index].text,
            "Новая надпись\nВторая строка"
        );
        assert!(!app.redo_button.unwrap().1);
        let note = &app.document.notes[index];
        let raster_width =
            note.rasterize(&app.fonts).width() as f32 - 2.0 * (note.size * 0.2).ceil().max(4.0);
        assert!(
            (app.text_input_galley_size.unwrap().x - raster_width).abs() < 3.0,
            "Inline text must match the saved text size"
        );
        assert_eq!(
            app.output(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)))
                .unwrap()
                .dimensions(),
            (810, 435)
        );
    }

    #[test]
    fn highlighter_follows_the_mouse_path_with_uniform_transparency() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::from_pixel(1040, 620, image::Rgba([255; 4])),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        app.selection = Some(Rect::from_min_max(
            Pos2::new(100.0, 100.0),
            Pos2::new(800.0, 500.0),
        ));
        app.select_tool(Tool::Highlighter);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let path = [
            Pos2::new(150.0, 200.0),
            Pos2::new(250.0, 200.0),
            Pos2::new(250.0, 300.0),
            Pos2::new(350.0, 300.0),
        ];
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(path[0])],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: path[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        for point in &path[1..3] {
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(*point)],
            );
        }
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::PointerMoved(path[3]),
                egui::Event::PointerButton {
                    pos: path[3],
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.document.marks.len(), 1);
        let mark = &app.document.marks[0];
        assert_eq!(mark.points, path.map(|p| [p.x, p.y]));
        assert!(mark.kind == MarkKind::Highlighter);
        let (raster, origin) = mark.rasterize();
        let alpha =
            |x: f32, y: f32| raster.get_pixel((x - origin[0]) as u32, (y - origin[1]) as u32)[3];
        assert_eq!(
            alpha(200.0, 200.0),
            75,
            "A straight section must remain translucent"
        );
        assert_eq!(
            alpha(250.0, 200.0),
            75,
            "Segment joins must retain the same opacity"
        );
        assert_eq!(alpha(250.0, 250.0), 75);
        assert_eq!(alpha(250.0, 300.0), 75);
        assert_eq!(
            alpha(200.0, 225.0),
            0,
            "The marker must not draw the straight chord between its endpoints"
        );
        let output = app.output(ctx.content_rect()).unwrap();
        assert_ne!(
            *output.get_pixel(150, 100),
            image::Rgba([255; 4]),
            "Export must contain the bend in the stroke"
        );
        assert_eq!(*output.get_pixel(100, 125), image::Rgba([255; 4]));
        assert_eq!(
            app.document.undo.len(),
            1,
            "The whole gesture must be a single undo step"
        );
        app.undo(false);
        assert!(app.document.marks.is_empty());
        app.undo(true);
        assert_eq!(app.document.marks[0].points, path.map(|p| [p.x, p.y]));
    }

    #[test]
    fn escape_closes_waiting_capture_and_an_unfinished_initial_selection_immediately() {
        for tool in [
            Tool::Move,
            Tool::Pen,
            Tool::Line,
            Tool::Arrow,
            Tool::Rectangle,
            Tool::Highlighter,
            Tool::Text,
        ] {
            let ctx = egui::Context::default();
            let fonts = Fonts::load().unwrap();
            let capture = Capture {
                image: RgbaImage::new(1040, 620),
                x: 0,
                y: 0,
            };
            let mut app =
                ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
            app.select_tool(tool);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            assert!(app.selection.is_none());
            let escape = || egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let closes = |output: &egui::FullOutput| {
                output.viewport_output.values().any(|viewport| {
                    viewport
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::Close))
                })
            };
            let output = frame_output(&mut app, &ctx, &mut time, vec![escape()]);
            assert!(
                closes(&output),
                "One Escape before choosing a crop must close capture for every tool"
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let start = Pos2::new(100.0, 120.0);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(Pos2::new(400.0, 300.0))],
            );
            assert!(matches!(app.drag, Some(Drag::Select(..))));
            assert!(app.selection.is_some());
            let output = frame_output(&mut app, &ctx, &mut time, vec![escape()]);
            assert!(
                closes(&output),
                "One Escape while drawing the initial crop must also close capture"
            );
            assert!(app.document.notes.is_empty() && app.document.marks.is_empty());
        }
    }

    #[test]
    fn native_escape_is_focus_independent_and_local_events_cannot_double_trigger_it() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        let input = CaptureInput::simulated();
        input.attach(&ctx);
        app.capture_input = Some(input);
        let run = |app: &mut ScreenText, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0))),
                    focused: false,
                    events,
                    ..Default::default()
                },
                |ctx| app.ui(ctx),
            )
        };
        let closes = |output: &egui::FullOutput| {
            output
                .viewport_output
                .values()
                .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
        };
        app.capture_input.as_ref().unwrap().press_escape();
        let output = run(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.tool == Tool::Move);
        assert!(
            !closes(&output),
            "Native and local copies of one key must perform one action"
        );
        let output = run(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!closes(&output));
        app.capture_input.as_ref().unwrap().press_escape();
        assert!(
            closes(&run(&mut app, Vec::new())),
            "Native Escape must close the frame editor when Move is already selected"
        );
        assert!(app.tool == Tool::Move);
    }

    #[test]
    fn queued_native_escapes_are_not_lost_before_the_first_ui_frame() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        app.live = true;
        let input = CaptureInput::simulated();
        input.press_escape();
        input.press_escape();
        input.attach(&ctx);
        app.capture_input = Some(input);
        let mut time = 0.0;
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.tool == Tool::Pointer && app.mouse_passthrough);
        assert!(
            !output
                .viewport_output
                .values()
                .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
        );
    }

    #[test]
    fn escape_resets_frame_tools_and_text_editing_then_closes_from_move() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::new(1040, 620),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), true, NativeWindow(0));
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let selection = app.selection;
        let before = app.document.snapshot();
        let undo_count = app.document.undo.len();
        let escape = |pressed, repeat| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        let closes = |output: &egui::FullOutput| {
            output.viewport_output.values().any(|viewport| {
                viewport
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::Close))
            })
        };
        for tool in [
            Tool::Pen,
            Tool::Line,
            Tool::Arrow,
            Tool::Rectangle,
            Tool::Highlighter,
            Tool::Text,
            Tool::Move,
        ] {
            app.select_tool(tool);
            if matches!(tool, Tool::Text | Tool::Move) {
                // Text may also be opened with a double click in the Move tool.
                app.selected_note = Some(0);
                app.show_text_settings = true;
                app.focus_editor = true;
            }
            frame(&mut app, &ctx, &mut time, Vec::new());
            let output = frame_output(&mut app, &ctx, &mut time, vec![escape(true, false)]);
            assert!(
                !closes(&output),
                "Resetting a tool must keep the capture open"
            );
            assert!(app.tool == Tool::Move);
            assert!(app.selected_note.is_none());
            assert!(!app.show_text_settings && !app.focus_editor);
            assert!(app.text_input_rect.is_none());
            assert!(!ctx.memory(|memory| memory.has_focus(egui::Id::new(("inline-note-input",0usize)))));
            assert!(app.document.snapshot() == before);
            assert_eq!(app.document.undo.len(), undo_count);
            assert_eq!(app.selection, selection);
            let held = frame_output(&mut app, &ctx, &mut time, vec![escape(true, true)]);
            assert!(!closes(&held), "Holding Escape must not close the capture");
            frame(&mut app, &ctx, &mut time, vec![escape(false, false)]);
        }
        app.add_note([180.0, 180.0]);
        frame(&mut app, &ctx, &mut time, Vec::new());
        let output = frame_output(&mut app, &ctx, &mut time, vec![escape(true, false)]);
        assert!(!closes(&output));
        assert_eq!(
            app.document.notes.len(),
            1,
            "Escape must discard the empty draft"
        );
        assert!(app.document.snapshot() == before);
        frame(&mut app, &ctx, &mut time, vec![escape(false, false)]);
        let output = frame_output(&mut app, &ctx, &mut time, vec![escape(true, false)]);
        assert!(
            closes(&output),
            "A fresh Escape in the Move tool closes the capture"
        );
    }

    #[test]
    fn detach_escape_routes_every_tool_through_move_to_pointer_without_closing() {
        let (ctx, mut app) = ocr_app();
        app.document.notes.push(TextNote {
            x: 350.0,
            y: 250.0,
            text: "Сохранить надпись".into(),
            ..app.template.clone()
        });
        let before = app.document.snapshot();
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        app.toggle_detach(&ctx, ctx.content_rect());
        app.capture_input = Some(CaptureInput::simulated());
        for tool in [
            Tool::Pointer,
            Tool::Move,
            Tool::Pen,
            Tool::Line,
            Tool::Arrow,
            Tool::Rectangle,
            Tool::Highlighter,
            Tool::Text,
        ] {
            app.select_tool(tool);
            if matches!(tool, Tool::Move | Tool::Text) {
                app.selected_note = Some(0);
                app.show_text_settings = true;
                app.focus_editor = true;
            }
            frame(&mut app, &ctx, &mut time, Vec::new());
            let expected = if matches!(tool, Tool::Move | Tool::Pointer) {
                Tool::Pointer
            } else {
                Tool::Move
            };
            app.capture_input.as_ref().unwrap().press_escape();
            let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
            assert!(app.live && app.tool == expected);
            assert!(app.selected_note.is_none() && !app.show_text_settings && !app.focus_editor);
            assert!(app.drag.is_none() && app.text_frame_drag.is_none());
            assert_eq!(app.mouse_passthrough, expected == Tool::Pointer);
            assert_eq!(app.escape_enabled, expected != Tool::Pointer);
            assert!(
                !output
                    .viewport_output
                    .values()
                    .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
            );
            assert!(app.document.snapshot() == before);
            app.capture_input.as_ref().unwrap().press_escape();
            frame(&mut app, &ctx, &mut time, Vec::new());
            assert!(app.live && app.tool == Tool::Pointer && app.mouse_passthrough);
        }
    }

    #[test]
    fn escape_cancels_replacing_an_existing_crop_and_returns_to_move() {
        for ocr in [false, true] {
            let (ctx, mut app) = ocr_app();
            app.show_ocr = ocr;
            let original = app.selection;
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let start = Pos2::new(100.0, 100.0);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(Pos2::new(200.0, 150.0))],
            );
            assert!(matches!(app.drag, Some(Drag::Select(_, Some(_)))));
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(app.selection, original);
            assert!(app.tool == Tool::Move && app.drag.is_none() && !app.show_ocr);
            assert!(
                !output
                    .viewport_output
                    .values()
                    .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
            );
        }
    }

    #[test]
    fn empty_text_drafts_leave_no_layer_export_or_history_entry() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::from_pixel(1040, 620, image::Rgba([240, 240, 240, 255])),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        let selection = Rect::from_min_max(Pos2::new(90.0, 100.0), Pos2::new(900.0, 535.0));
        app.selection = Some(selection);
        app.select_tool(Tool::Text);
        app.template.background = Some([10, 20, 30, 255]);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let screen = ctx.content_rect();
        let source = app.output(screen).unwrap();
        click(&mut app, &ctx, &mut time, Pos2::new(150.0, 180.0));
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Text(" \n\t\u{00a0}".into())],
        );
        assert!(app.document.notes[0].is_empty());
        assert!(app.document.snapshot().notes.is_empty());
        assert!(app.document.undo.is_empty());
        assert_eq!(
            app.output(screen).unwrap(),
            source,
            "A blank field with a background must not affect export"
        );

        click(&mut app, &ctx, &mut time, Pos2::new(400.0, 200.0));
        assert_eq!(
            app.document.notes.len(),
            1,
            "The previous blank field must be discarded"
        );
        assert_eq!(
            app.selected_note,
            Some(0),
            "Removing a draft must remap the active field"
        );
        assert_eq!(app.document.notes[0].x, 400.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::Text("Надпись".into())],
        );
        assert_eq!(app.document.notes[0].text, "Надпись");
        assert_eq!(
            app.document.undo.len(),
            1,
            "The first real text creates the layer"
        );

        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                key(
                    egui::Key::A,
                    egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
                ),
                key(egui::Key::Backspace, egui::Modifiers::NONE),
            ],
        );
        assert!(app.document.notes[0].is_empty());
        app.select_tool(Tool::Move);
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(
            app.document.notes.is_empty(),
            "Clearing a real annotation and leaving must remove its layer"
        );
        assert!(
            app.notes.is_empty(),
            "Discarded layers must not retain preview textures"
        );
        assert!(app.text_input_rect.is_none());
        assert_eq!(app.selection, Some(selection));
        app.undo(false);
        assert_eq!(
            app.document.notes[0].text, "Надпись",
            "Removing the text must be undoable"
        );
        app.undo(false);
        assert!(
            app.document.notes.is_empty(),
            "Undoing the first text must not restore a blank draft"
        );
        let redo_count = app.document.redo.len();
        app.select_tool(Tool::Text);
        frame(&mut app, &ctx, &mut time, Vec::new());
        click(&mut app, &ctx, &mut time, Pos2::new(300.0, 300.0));
        assert!(app.document.undo.is_empty());
        assert_eq!(
            app.document.redo.len(),
            redo_count,
            "Opening an empty field must preserve redo"
        );
        app.select_tool(Tool::Move);
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.document.notes.is_empty());
        app.undo(true);
        assert_eq!(app.document.notes[0].text, "Надпись");
        assert!(
            app.document
                .undo
                .iter()
                .chain(&app.document.redo)
                .all(|snapshot| snapshot.notes.iter().all(|note| !note.is_empty()))
        );
    }

    #[test]
    fn text_frame_moves_resizes_wraps_and_keeps_one_undo_step_per_gesture() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::new(1040, 620),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        app.selection = Some(Rect::from_min_max(
            Pos2::new(90.0, 100.0),
            Pos2::new(900.0, 535.0),
        ));
        app.document.notes.push(TextNote {
            x: 250.0,
            y: 250.0,
            size: 28.0,
            text: "Первая длинная строка для переноса текста".into(),
            background: None,
            ..Default::default()
        });
        app.selected_note = Some(0);
        app.show_text_settings = true;
        app.focus_editor = true;
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let selection = app.selection;
        let original = app.document.snapshot();
        let bounds = app.text_input_rect.unwrap();
        for (handle, point) in layout::handles(bounds).into_iter().enumerate() {
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(point)],
            );
            assert_eq!(
                output.platform_output.cursor_icon,
                layout::resize_cursor(handle),
                "Text handle {handle}"
            );
        }
        let inside = bounds.min + Vec2::new(20.0, 15.0);
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(inside)],
        );
        assert_eq!(output.platform_output.cursor_icon, egui::CursorIcon::Text);

        let mut drag = |app: &mut ScreenText, start: Pos2, end: Pos2| {
            frame(app, &ctx, &mut time, vec![egui::Event::PointerMoved(start)]);
            frame(
                app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(start + (end - start) * 0.4)],
            );
            frame(
                app,
                &ctx,
                &mut time,
                vec![
                    egui::Event::PointerMoved(end),
                    egui::Event::PointerButton {
                        pos: end,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            frame(app, &ctx, &mut time, Vec::new());
        };
        let border = Pos2::new(bounds.left() + bounds.width() * 0.25, bounds.bottom());
        drag(&mut app, border, border + Vec2::new(40.0, 30.0));
        assert_eq!(app.document.notes[0].x, 290.0);
        assert_eq!(app.document.notes[0].y, 280.0);
        assert_eq!(app.document.undo.len(), 1);
        assert!(app.text_frame_drag.is_none());
        assert!(
            !app.text_controls_rect
                .unwrap()
                .intersects(app.text_input_rect.unwrap())
        );
        let moved = app.document.snapshot();
        let moved_bounds = app.text_input_rect.unwrap();
        drag(
            &mut app,
            moved_bounds.right_center(),
            Pos2::new(moved_bounds.left() + 180.0, moved_bounds.center().y),
        );
        let resized = app.document.snapshot();
        let resized_bounds = app.text_input_rect.unwrap();
        assert!(
            (resized_bounds.width() - 180.0).abs() < 2.0,
            "{resized_bounds:?}"
        );
        assert!(
            resized_bounds.height() > bounds.height() * 1.5,
            "Narrowing must wrap the text"
        );
        assert_eq!(app.document.notes[0].size, 28.0);
        assert_eq!(app.document.notes[0].text, original.notes[0].text);
        assert_eq!(app.document.undo.len(), 2);
        assert_eq!(app.selection, selection);
        let raster = app.document.notes[0].rasterize(&app.fonts);
        assert_eq!(raster.width(), 180);
        assert!(
            (raster.height() as f32 - resized_bounds.height()).abs() < 4.0,
            "Saved and inline text must wrap alike: raster {}, input {}",
            raster.height(),
            resized_bounds.height()
        );
        app.undo(false);
        assert!(app.document.snapshot() == moved);
        app.undo(false);
        assert!(app.document.snapshot() == original);
        app.undo(true);
        app.undo(true);
        assert!(app.document.snapshot() == resized);
    }

    #[test]
    fn region_drag_uses_the_mouse_press_origin_and_the_final_release_position() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::new(1040, 620),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = Pos2::new(100.0, 120.0);
        let end = Pos2::new(400.0, 300.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(Pos2::new(190.0, 190.0))],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::PointerMoved(end),
                egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.selection, Some(Rect::from_min_max(start, end)));
        assert_eq!(
            app.crop_bounds(ctx.content_rect()),
            Some((100, 120, 300, 180))
        );
    }

    #[test]
    fn overflowing_annotations_are_visible_and_editable_while_export_stays_cropped() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0));
        let capture = Capture {
            image: RgbaImage::from_pixel(1040, 620, image::Rgba([255; 4])),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        let selection = Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(300.0, 250.0));
        app.selection = Some(selection);
        app.document.notes.push(TextNote {
            x: 270.0,
            y: 150.0,
            text: "Visible overflow".into(),
            size: 28.0,
            background: None,
            ..Default::default()
        });
        app.document.marks.push(Mark {
            kind: MarkKind::Arrow,
            points: vec![[150.0, 160.0], [450.0, 160.0]],
            width: 3.0,
            color: [255, 0, 0, 255],
        });
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        time += 0.02;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                focused: true,
                ..Default::default()
            },
            |ctx| app.ui(ctx),
        );
        let outside = Pos2::new(360.0, 160.0);
        for texture in [app.notes[0].texture.id(), app.marks[0].texture.id()] {
            let drawing = output.shapes.iter().find(|drawing| matches!(&drawing.shape,egui::Shape::Mesh(mesh) if mesh.texture_id == texture)).expect("Annotation must be rendered");
            assert!(
                drawing.clip_rect.contains(outside),
                "Annotations must remain visible beyond the selection"
            );
        }
        click(&mut app, &ctx, &mut time, outside);
        assert_eq!(app.selected_note, Some(0));
        assert_eq!(app.selection, Some(selection));
        let image = app.output(screen).unwrap();
        assert_eq!(image.dimensions(), (200, 150));
        assert_eq!(*image.get_pixel(195, 60), image::Rgba([255, 0, 0, 255]));
        let end = outside + Vec2::new(40.0, 20.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::PointerMoved(outside),
                egui::Event::PointerButton {
                    pos: outside,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(end)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.selection, Some(selection));
        assert_eq!(
            (app.document.notes[0].x, app.document.notes[0].y),
            (310.0, 170.0)
        );
    }

    #[test]
    fn undo_and_redo_buttons_stay_in_place_and_disable_when_unavailable() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::new(1040, 620),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        app.selection = Some(Rect::from_min_max(
            Pos2::new(100.0, 100.0),
            Pos2::new(800.0, 500.0),
        ));
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let (undo_rect, undo_enabled) = app.undo_button.expect("Undo must always be rendered");
        let (redo_rect, redo_enabled) = app.redo_button.expect("Redo must always be rendered");
        assert!(!undo_enabled && !redo_enabled);
        click(&mut app, &ctx, &mut time, undo_rect.center());
        assert!(app.document.undo.is_empty() && app.document.redo.is_empty());
        app.checkpoint();
        app.document.marks.push(Mark {
            kind: MarkKind::Line,
            points: vec![[150.0, 150.0], [250.0, 200.0]],
            width: 3.0,
            color: [255, 0, 0, 255],
        });
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert_eq!(app.undo_button, Some((undo_rect, true)));
        assert_eq!(app.redo_button, Some((redo_rect, false)));
        click(&mut app, &ctx, &mut time, undo_rect.center());
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.document.marks.is_empty());
        assert_eq!(app.undo_button, Some((undo_rect, false)));
        assert_eq!(app.redo_button, Some((redo_rect, true)));
        click(&mut app, &ctx, &mut time, redo_rect.center());
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert_eq!(app.document.marks.len(), 1);
        assert_eq!(app.undo_button, Some((undo_rect, true)));
        assert_eq!(app.redo_button, Some((redo_rect, false)));
        click(&mut app, &ctx, &mut time, redo_rect.center());
        assert_eq!(app.document.marks.len(), 1);
        assert!(app.document.redo.is_empty());
    }

    #[test]
    fn resize_cursors_match_corners_sides_and_the_active_drag() {
        let ctx = egui::Context::default();
        let fonts = Fonts::load().unwrap();
        let capture = Capture {
            image: RgbaImage::new(1040, 620),
            x: 0,
            y: 0,
        };
        let mut app = ScreenText::create(&ctx, capture, fonts, Vec::new(), false, NativeWindow(0));
        let selection = Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(800.0, 500.0));
        app.selection = Some(selection);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        for (point, cursor) in [
            (Pos2::new(100.0, 100.0), egui::CursorIcon::ResizeNwSe),
            (Pos2::new(800.0, 100.0), egui::CursorIcon::ResizeNeSw),
            (Pos2::new(800.0, 500.0), egui::CursorIcon::ResizeNwSe),
            (Pos2::new(100.0, 500.0), egui::CursorIcon::ResizeNeSw),
            (Pos2::new(240.0, 100.0), egui::CursorIcon::ResizeVertical),
            (Pos2::new(240.0, 500.0), egui::CursorIcon::ResizeVertical),
            (Pos2::new(100.0, 330.0), egui::CursorIcon::ResizeHorizontal),
            (Pos2::new(804.0, 330.0), egui::CursorIcon::ResizeHorizontal),
            (Pos2::new(92.0, 100.0), egui::CursorIcon::Crosshair),
        ] {
            let output = frame_output(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::PointerMoved(point)],
            );
            assert_eq!(
                output.platform_output.cursor_icon, cursor,
                "Wrong cursor at {point:?}"
            );
        }
        let start = Pos2::new(240.0, 100.0);
        let end = Pos2::new(50.0, 140.0);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(end)],
        );
        assert_eq!(
            output.platform_output.cursor_icon,
            egui::CursorIcon::ResizeVertical
        );
        assert_eq!(
            app.selection,
            Some(Rect::from_min_max(Pos2::new(100.0, 140.0), selection.max))
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        app.selection = Some(selection);
        let start = selection.left_top();
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(start)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let output = frame_output(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(Pos2::new(850.0, 120.0))],
        );
        assert_eq!(
            output.platform_output.cursor_icon,
            egui::CursorIcon::ResizeNeSw
        );
    }
}
