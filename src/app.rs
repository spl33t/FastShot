use crate::{
    capture_input::CaptureInput,
    document::{Alignment, Document, Fonts, Mark, MarkKind, TextNote},
    native::{self, Capture, NativeWindow},
    ocr,
    ocr_selection::TextSelection,
    overlay_layout as layout,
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
    Pen,
    Line,
    Arrow,
    Rectangle,
    Highlighter,
    Text,
}
#[derive(Clone, Copy)]
enum Icon {
    Move,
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
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, help: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let painter = ui.painter();
    if ui.is_enabled() && (active || response.hovered()) {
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
    let color = if ui.is_enabled() {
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
    response.on_hover_text(help)
}

fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(242, 244, 247))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(193, 198, 207)))
        .corner_radius(4.0)
        .inner_margin(3.0)
}
fn color_image(image: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

struct NotePreview {
    note: TextNote,
    texture: TextureHandle,
    size: Vec2,
}
struct MarkPreview {
    mark: Mark,
    texture: TextureHandle,
    size: Vec2,
    origin: Vec2,
}
enum Drag {
    Select(Pos2),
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

type OcrReply = (u64, Result<ocr::Recognition, String>);

#[derive(Clone, Copy)]
struct OcrDrag {
    start: Pos2,
    offset: Vec2,
}

pub struct ScreenText {
    document: Document,
    fonts: Fonts,
    background: TextureHandle,
    notes: Vec<NotePreview>,
    marks: Vec<MarkPreview>,
    selection: Option<Rect>,
    tool: Tool,
    drag: Option<Drag>,
    text_frame_drag: Option<TextFrameDrag>,
    selected_note: Option<usize>,
    template: TextNote,
    ink: [u8; 4],
    width: f32,
    show_text_settings: bool,
    focus_editor: bool,
    languages: Vec<ocr::OcrLanguage>,
    language: usize,
    ocr_busy: bool,
    ocr_text: String,
    show_ocr: bool,
    ocr_selection: TextSelection,
    ocr_origin: Pos2,
    ocr_drag: Option<OcrDrag>,
    ocr_edit: bool,
    ocr_request: u64,
    sender: mpsc::Sender<OcrReply>,
    receiver: mpsc::Receiver<OcrReply>,
    window: NativeWindow,
    capture_input: Option<CaptureInput>,
    finish_next_frame: bool,
    error: Option<String>,
    demo: bool,
    startup_frames: u8,
    side_size: Vec2,
    action_size: Vec2,
    text_input_rect: Option<Rect>,
    text_controls_size: Vec2,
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
}

impl ScreenText {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        capture: Capture,
        fonts: Fonts,
        languages: Vec<ocr::OcrLanguage>,
        demo: bool,
        capture_input: CaptureInput,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        let handle = match cc.window_handle().expect("Overlay window").as_raw() {
            RawWindowHandle::Win32(handle) => handle.hwnd.get(),
            _ => unreachable!(),
        };
        let window = NativeWindow(handle);
        let geometry = (
            capture.x,
            capture.y,
            capture.image.width() as i32,
            capture.image.height() as i32,
        );
        let mut app = Self::create(ctx, capture, fonts, languages, demo, window);
        capture_input.attach(ctx);
        app.capture_input = Some(capture_input);
        native::configure_overlay(window, geometry.0, geometry.1, geometry.2, geometry.3);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        app
    }

    fn create(
        ctx: &egui::Context,
        capture: Capture,
        fonts: Fonts,
        languages: Vec<ocr::OcrLanguage>,
        demo: bool,
        window: NativeWindow,
    ) -> Self {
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
        ctx.set_fonts(definitions);
        ctx.set_theme(egui::Theme::Light);
        ctx.style_mut(|style| {
            style.spacing.item_spacing = Vec2::splat(2.0);
            style.spacing.button_padding = Vec2::new(5.0, 3.0);
            style.spacing.interact_size = Vec2::splat(22.0);
        });
        let background = ctx.load_texture(
            "desktop",
            color_image(&capture.image),
            TextureOptions::NEAREST,
        );
        let language = languages
            .iter()
            .position(|l| l.tag.starts_with("ru"))
            .unwrap_or(0);
        let (sender, receiver) = mpsc::channel();
        Self {
            document: Document::new(capture.image),
            fonts,
            background,
            notes: Vec::new(),
            marks: Vec::new(),
            selection: None,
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
            show_text_settings: false,
            focus_editor: false,
            languages,
            language,
            ocr_busy: false,
            ocr_text: String::new(),
            show_ocr: false,
            ocr_selection: TextSelection::default(),
            ocr_origin: Pos2::ZERO,
            ocr_drag: None,
            ocr_edit: false,
            ocr_request: 0,
            sender,
            receiver,
            window,
            capture_input: None,
            finish_next_frame: false,
            error: None,
            demo,
            startup_frames: 0,
            side_size: Vec2::new(30.0, 214.0),
            action_size: Vec2::new(126.0, 30.0),
            text_input_rect: None,
            text_controls_size: Vec2::new(268.0, 30.0),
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
    fn copy(&mut self, ctx: &egui::Context, screen: Rect) {
        if let Some(image) = self.output(screen) {
            ctx.copy_image(color_image(&image));
            self.finish_next_frame = true;
            ctx.request_repaint();
        }
    }
    fn save(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(image) = self.output(screen) else {
            return;
        };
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
            .set_file_name("screenshot.png")
            .save_file();
        drop(suspended);
        if let Some(path) = path {
            match image.save_with_format(path.with_extension("png"), image::ImageFormat::Png) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(error) => self.error = Some(format!("Не удалось сохранить: {error}")),
            }
        }
    }
    fn recognize(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some((x, y, w, h)) = self.crop_bounds(screen) else {
            return;
        };
        let Some(language) = self.languages.get(self.language) else {
            self.error =
                Some("Установите компонент OCR нужного языка в параметрах языка Windows.".into());
            return;
        };
        let language = language.tag.clone();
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
        self.show_ocr = true;
        self.ocr_text.clear();
        self.ocr_selection = TextSelection::default();
        self.ocr_origin = Pos2::new(x as f32, y as f32);
        self.ocr_drag = None;
        self.ocr_edit = false;
        let image = image::imageops::crop_imm(&self.document.base, x, y, w, h).to_image();
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result =
                ocr::recognize_words(&image, &language).map_err(|error| format!("{error:#}"));
            let _ = sender.send((request, result));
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
        self.close_ocr();
        self.tool = tool;
        self.show_text_settings = tool == Tool::Text;
        if tool != Tool::Text {
            self.selected_note = None;
        }
    }

    fn close_ocr(&mut self) {
        self.show_ocr = false;
        self.ocr_busy = false;
        self.ocr_edit = false;
        self.ocr_drag = None;
        self.ocr_selection = TextSelection::default();
        self.ocr_request += 1; // Ignore a worker that finishes after leaving OCR.
    }

    fn copy_ocr_selection(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.ocr_selection.selected_text() {
            ctx.copy_text(text);
            self.finish_next_frame = true;
            ctx.request_repaint();
        }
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
        self.notes.truncate(self.document.notes.len());
        for (index, note) in self.document.notes.iter().enumerate() {
            let mut style = note.clone();
            style.x = 0.0;
            style.y = 0.0;
            if self.notes.get(index).is_some_and(|p| p.note == style) {
                continue;
            }
            let image = style.rasterize(&self.fonts);
            let preview = NotePreview {
                note: style,
                size: Vec2::new(image.width() as f32, image.height() as f32),
                texture: ctx.load_texture(
                    format!("note-{index}"),
                    color_image(&image),
                    TextureOptions::LINEAR,
                ),
            };
            if index < self.notes.len() {
                self.notes[index] = preview;
            } else {
                self.notes.push(preview);
            }
        }
        self.marks.truncate(self.document.marks.len());
        for (index, mark) in self.document.marks.iter().enumerate() {
            if self.marks.get(index).is_some_and(|p| p.mark == *mark) {
                continue;
            }
            let (image, origin) = mark.rasterize();
            let preview = MarkPreview {
                mark: mark.clone(),
                size: Vec2::new(image.width() as f32, image.height() as f32),
                origin: Vec2::new(origin[0], origin[1]),
                texture: ctx.load_texture(
                    format!("mark-{index}"),
                    color_image(&image),
                    TextureOptions::LINEAR,
                ),
            };
            if index < self.marks.len() {
                self.marks[index] = preview;
            } else {
                self.marks.push(preview);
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
        if let Some(selection) = self.selection {
            if self.tool == Tool::Move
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
                        self.drag = Some(Drag::Region(point, selection));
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
                            18.0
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
        self.selection = Some(Rect::from_two_pos(point, point));
        self.selected_note = None;
        self.show_text_settings = false;
        self.show_ocr = false;
        self.drag = Some(Drag::Select(point));
    }

    fn update_drag(&mut self, point: Pos2, screen: Rect) {
        let scale = self.scale(screen);
        let image_point = self.image_point(point, screen);
        match &self.drag {
            Some(Drag::Select(start)) => {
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

    fn canvas(&mut self, ctx: &egui::Context, screen: Rect) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                painter.image(
                    self.background.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                if let Some(selection) = self.selection {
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
                    for handle in layout::handles(selection)
                        .into_iter()
                        .filter(|_| !self.show_ocr)
                    {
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
                        let position = Pos2::new(
                            selection.left(),
                            (selection.top() - 22.0).max(screen.top() + 3.0),
                        );
                        let galley = painter.layout_no_wrap(
                            text,
                            FontId::proportional(11.0),
                            Color32::WHITE,
                        );
                        let label =
                            Rect::from_min_size(position, galley.size() + Vec2::new(10.0, 5.0));
                        painter.rect_filled(label, 3.0, Color32::from_black_alpha(220));
                        painter.galley(position + Vec2::new(5.0, 2.0), galley, Color32::WHITE);
                    }
                } else {
                    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                    self.paint_annotations(&painter, screen);
                }
                if self.show_ocr {
                    self.ocr_canvas(ctx, &response, &painter, screen);
                    return;
                }
                if let Some(point) = response.interact_pointer_pos() {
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
                        } else if self.tool == Tool::Text {
                            self.add_note(self.image_point(point, screen));
                        } else {
                            self.selected_note = None;
                            self.show_text_settings = false;
                        }
                    }
                }
                if response.drag_stopped() {
                    if let Some(Drag::TextBox(_, bounds)) = self.drag.take() {
                        self.add_note(self.image_point(bounds.min, screen));
                        // A long press without stretching still behaves like a click.
                        if bounds.width().max(bounds.height()) >= 4.0 {
                            let size =
                                bounds.size().max(Vec2::new(48.0, 24.0)) / self.scale(screen);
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
                        .filter(|_| self.tool == Tool::Move)
                        .and_then(|selection| layout::resize_handle_at(selection, point));
                    let over_content = self
                        .selection
                        .is_some_and(|selection| selection.contains(point))
                        || self.note_at(point, screen).is_some();
                    let cursor = if let Some(handle) = handle {
                        layout::resize_cursor(handle)
                    } else if self.tool == Tool::Text && self.selection.is_some() {
                        egui::CursorIcon::Text
                    } else if self.tool == Tool::Move && over_content {
                        egui::CursorIcon::Move
                    } else {
                        egui::CursorIcon::Crosshair
                    };
                    ctx.set_cursor_icon(cursor);
                }
            });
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

    fn ocr_canvas(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        painter: &egui::Painter,
        screen: Rect,
    ) {
        let scale = self.scale(screen);
        let point = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .or_else(|| {
                self.ocr_drag
                    .is_some()
                    .then(|| ctx.input(|input| input.pointer.latest_pos()))
                    .flatten()
            });
        let handles = self.ocr_handles(screen);
        let handle_at = |point: Pos2| {
            handles.and_then(|handles| {
                handles
                    .iter()
                    .enumerate()
                    .filter(|(_, handle)| handle.distance(point) <= 10.0)
                    .min_by(|(_, a), (_, b)| a.distance_sq(point).total_cmp(&b.distance_sq(point)))
                    .map(|(index, _)| index)
            })
        };
        let image_point = |point: Pos2| Pos2::ZERO + (point - screen.min) / scale;
        let shift = ctx.input(|input| input.modifiers.shift);

        let pressed = response.is_pointer_button_down_on()
            && ctx.input(|input| input.pointer.primary_pressed());
        let released = ctx.input(|input| input.pointer.primary_released());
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
                } else if let Some(word) = self.ocr_selection.word_at(image_point(start)) {
                    self.ocr_selection.select(word, shift);
                    self.ocr_drag = Some(OcrDrag {
                        start,
                        offset: Vec2::ZERO,
                    });
                } else {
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
        if response.clicked()
            && let Some(point) = point
            && handle_at(point).is_none()
        {
            if let Some(word) = self.ocr_selection.word_at(image_point(point)) {
                self.ocr_selection.select(word, shift);
            } else {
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

        let to_screen = |rect: Rect| {
            Rect::from_min_size(screen.min + rect.min.to_vec2() * scale, rect.size() * scale)
        };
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
            let cursor = if self.ocr_busy {
                egui::CursorIcon::Progress
            } else if self.ocr_drag.is_some() {
                egui::CursorIcon::Text
            } else if point.is_some_and(|point| handle_at(point).is_some()) {
                egui::CursorIcon::Grab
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

    fn toolbars(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(selection) = self.selection else {
            return;
        };
        if selection.width() < 2.0 || selection.height() < 2.0 || self.drag.is_some() {
            return;
        }
        let (side, actions) =
            layout::toolbar_positions(selection, screen, self.side_size, self.action_size);
        let side_response = egui::Area::new(egui::Id::new("tools"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(side)
            .show(ctx, |ui| {
                panel_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(1.0);
                    for (tool, icon, help) in [
                        (Tool::Move, Icon::Move, "Выделение и перемещение (V)"),
                        (Tool::Pen, Icon::Pen, "Карандаш (P)"),
                        (Tool::Line, Icon::Line, "Линия (L)"),
                        (Tool::Arrow, Icon::Arrow, "Стрелка (A)"),
                        (Tool::Rectangle, Icon::Rectangle, "Прямоугольник (R)"),
                        (Tool::Highlighter, Icon::Highlighter, "Маркер (H)"),
                        (Tool::Text, Icon::Text, "Текст (T)"),
                    ] {
                        let button =
                            icon_button(ui, icon, self.tool == tool && !self.show_ocr, help);
                        #[cfg(test)]
                        if tool == Tool::Text {
                            self.text_button = Some(button.rect);
                        }
                        if button.clicked() {
                            self.select_tool(tool);
                        }
                    }
                    let before = self.ink;
                    ui.color_edit_button_srgba_unmultiplied(&mut self.ink);
                    if self.ink != before {
                        self.template.color = self.ink;
                        if let Some(index) = self.selected_note {
                            if !self.document.notes[index].is_empty() {
                                self.checkpoint();
                            }
                            self.document.notes[index].color = self.ink;
                        }
                    }
                    ui.add_sized(
                        [22.0, 22.0],
                        egui::DragValue::new(&mut self.width)
                            .range(1.0..=12.0)
                            .speed(0.2)
                            .max_decimals(0),
                    )
                    .on_hover_text("Толщина пера");
                });
            });
        let action_response = egui::Area::new(egui::Id::new("actions"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(actions)
            .show(ctx, |ui| {
                panel_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if icon_button(ui, Icon::Ocr, self.show_ocr, "Выделить текст на снимке")
                            .clicked()
                        {
                            if self.show_ocr {
                                self.close_ocr();
                            } else {
                                self.recognize(ctx, screen);
                            }
                        }
                        if icon_button(ui, Icon::Copy, false, "Копировать снимок (Ctrl+C)")
                            .clicked()
                        {
                            self.copy(ctx, screen);
                        }
                        if icon_button(ui, Icon::Save, false, "Сохранить PNG (Ctrl+S)").clicked()
                        {
                            self.save(ctx, screen);
                        }
                        let undo = ui
                            .add_enabled_ui(!self.document.undo.is_empty(), |ui| {
                                icon_button(ui, Icon::Undo, false, "Отменить (Ctrl+Z)")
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
                                icon_button(ui, Icon::Redo, false, "Повторить (Ctrl+Y)")
                            })
                            .inner;
                        #[cfg(test)]
                        {
                            self.redo_button = Some((redo.rect, redo.enabled()));
                        }
                        if redo.clicked() {
                            self.undo(true);
                        }
                        if icon_button(ui, Icon::Close, false, "Закрыть захват").clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
        let side_size = side_response.response.rect.size();
        let action_size = action_response.response.rect.size();
        if self.side_size != side_size || self.action_size != action_size {
            self.side_size = side_size;
            self.action_size = action_size;
            ctx.request_repaint();
        }
        if self.show_text_settings {
            self.inline_text_editor(ctx, screen);
            self.text_settings(ctx, screen);
        }
        if self.show_ocr {
            self.ocr_popup(ctx, screen, actions);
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
        let before = self.document.snapshot();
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
                self.document.checkpoint(before);
            }
            self.text_frame_drag = Some(drag);
            self.update_text_frame_drag(ctx, screen);
        } else if self.document.snapshot() != before {
            self.document.checkpoint(before);
            self.template = self.document.notes[index].clone();
            self.ink = self.template.color;
        }
    }

    fn text_settings(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(input) = self.text_input_rect else {
            return;
        };
        let above = input.top() - self.text_controls_size.y - 8.0;
        let y = if above >= screen.top() + 4.0 {
            above
        } else {
            input.bottom() + 8.0
        };
        let position =
            layout::fit_popup(Pos2::new(input.left(), y), self.text_controls_size, screen);
        let before = self.document.snapshot();
        let mut remove = false;
        let mut duplicate = false;
        let response = egui::Area::new(egui::Id::new("text-settings"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(position)
            .show(ctx, |ui| {
                panel_frame().show(ui, |ui| {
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
                        ui.color_edit_button_srgba_unmultiplied(&mut note.color)
                            .on_hover_text("Цвет текста");
                        let mut background = note.background.unwrap_or([255, 255, 255, 0]);
                        if ui
                            .color_edit_button_srgba_unmultiplied(&mut background)
                            .on_hover_text("Цвет фона и прозрачность")
                            .changed()
                        {
                            note.background = Some(background);
                        }
                        let alignment_icon = match note.align {
                            Alignment::Left => Icon::AlignLeft,
                            Alignment::Center => Icon::AlignCenter,
                            Alignment::Right => Icon::AlignRight,
                        };
                        let alignment =
                            icon_button(ui, alignment_icon, false, "Выравнивание текста");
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
                            remove =
                                icon_button(ui, Icon::Delete, false, "Удалить надпись").clicked();
                        }
                    });
                });
            });
        if self.text_controls_size != response.response.rect.size() {
            self.text_controls_size = response.response.rect.size();
            ctx.request_repaint();
        }
        #[cfg(test)]
        {
            self.text_controls_rect = Some(response.response.rect);
        }
        if self.document.snapshot() != before {
            self.document.checkpoint(before);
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

    fn ocr_popup(&mut self, ctx: &egui::Context, screen: Rect, actions: Pos2) {
        let size = Vec2::new(340.0, if self.ocr_edit { 245.0 } else { 62.0 });
        let x = self
            .selection
            .map_or(actions.x, |selection| selection.right() - size.x);
        let below = Pos2::new(x, actions.y + self.action_size.y + 6.0);
        let above = Pos2::new(
            x,
            self.selection
                .map_or(actions.y, |selection| selection.top())
                - size.y
                - 6.0,
        );
        let position = layout::fit_popup(
            if below.y + size.y <= screen.bottom() {
                below
            } else if above.y >= screen.top() + 4.0 {
                above
            } else {
                Pos2::new(x, actions.y - size.y - 6.0)
            },
            size,
            screen,
        );
        egui::Area::new(egui::Id::new("ocr-result"))
            .order(egui::Order::Foreground)
            .fixed_pos(position)
            .show(ctx, |ui| {
                panel_frame().inner_margin(5.0).show(ui, |ui| {
                    ui.set_width(330.0);
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    ui.horizontal(|ui| {
                        if !self.languages.is_empty() {
                            let mut language = self.language;
                            egui::ComboBox::from_id_salt("ocr-language")
                                .width(100.0)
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
                                        "Копировать выделенный текст (Ctrl+C)",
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
                                egui::Button::new("Весь текст"),
                            )
                            .on_hover_text("Скопировать весь распознанный текст")
                            .clicked()
                        {
                            ctx.copy_text(self.ocr_text.clone());
                            self.finish_next_frame = true;
                            ctx.request_repaint();
                        }
                        if ui
                            .add_enabled_ui(!self.ocr_busy && !self.ocr_text.is_empty(), |ui| {
                                icon_button(
                                    ui,
                                    Icon::Pen,
                                    self.ocr_edit,
                                    "Править распознанный текст",
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.ocr_edit = !self.ocr_edit;
                        }
                        if icon_button(ui, Icon::Close, false, "Выйти из выделения текста (Esc)")
                            .clicked()
                        {
                            self.close_ocr();
                        }
                    });
                    if self.ocr_busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Распознаём…");
                        });
                    } else if self.ocr_edit {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.ocr_text)
                                .desired_rows(6)
                                .desired_width(330.0)
                                .hint_text("Текст не найден"),
                        );
                        if ui.button("Копировать исправленный текст").clicked()
                        {
                            ctx.copy_text(self.ocr_text.clone());
                            self.finish_next_frame = true;
                            ctx.request_repaint();
                        }
                    } else if self.ocr_text.is_empty() {
                        ui.small("Текст не найден. Попробуйте выбрать другой язык.");
                    } else {
                        ui.small("Выделите слова на снимке · Ctrl+C · Ctrl+A — всё");
                    }
                });
            });
    }
}

impl ScreenText {
    fn ui(&mut self, ctx: &egui::Context) {
        if (self.window.0 != 0 && native::enforce_overlay_style(self.window))
            || self.startup_frames < 3
        {
            self.startup_frames = self.startup_frames.saturating_add(1);
            ctx.request_repaint();
        }
        if self.finish_next_frame {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let screen = ctx.content_rect();
        self.update_text_frame_drag(ctx, screen);
        self.text_input_rect = None;
        #[cfg(test)]
        {
            self.text_controls_rect = None;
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
        while let Ok((request, result)) = self.receiver.try_recv() {
            if request != self.ocr_request {
                continue;
            }
            self.ocr_busy = false;
            match result {
                Ok(recognition) => {
                    self.ocr_text = recognition.text();
                    self.ocr_selection = TextSelection::new(&recognition, self.ocr_origin);
                }
                Err(error) => {
                    self.error = Some(error);
                    self.close_ocr();
                }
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
                    // Holding Escape must not close the capture after resetting a tool.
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
            // Before the crop is committed there is no editor to return to.
            // Cancel capture immediately, including an unfinished selection drag.
            if self.selection.is_none() || matches!(self.drag, Some(Drag::Select(_))) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if self.tool != Tool::Move
                || self.show_ocr
                || self.show_text_settings
                || self.drag.is_some()
                || self.text_frame_drag.is_some()
            {
                self.select_tool(Tool::Move);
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
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        let inline_has_focus = self.inline_note().is_some_and(|index| {
            ctx.memory(|memory| memory.has_focus(egui::Id::new(("inline-note-input", index))))
        });
        if !ctx.wants_keyboard_input() || inline_has_focus {
            let (undo, redo) = ctx.input_mut(|input| {
                let redo = input
                    .consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z)
                    || input.consume_key(egui::Modifiers::CTRL, egui::Key::Y);
                let undo = input.consume_key(egui::Modifiers::CTRL, egui::Key::Z);
                (undo, redo)
            });
            if redo {
                self.undo(true);
            } else if undo {
                self.undo(false);
            }
        }
        if !ctx.wants_keyboard_input() {
            if self.show_ocr {
                let select_all =
                    ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::A));
                if select_all {
                    self.ocr_selection.select_all();
                }
            }
            let (copy, save, delete, tool) = ctx.input(|i| {
                (
                    i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::S),
                    i.key_pressed(egui::Key::Delete),
                    if i.modifiers.ctrl || i.modifiers.alt {
                        None
                    } else {
                        [
                            (egui::Key::V, Tool::Move),
                            (egui::Key::P, Tool::Pen),
                            (egui::Key::L, Tool::Line),
                            (egui::Key::A, Tool::Arrow),
                            (egui::Key::R, Tool::Rectangle),
                            (egui::Key::H, Tool::Highlighter),
                            (egui::Key::T, Tool::Text),
                        ]
                        .iter()
                        .find_map(|(key, tool)| i.key_pressed(*key).then_some(*tool))
                    },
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
        self.discard_empty_notes(ctx);
        self.sync_previews(ctx);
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
    }
}

impl eframe::App for ScreenText {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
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
            .send((request, Ok(ocr::Recognition::default())))
            .unwrap();
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(!app.show_ocr);
        assert_eq!(app.ocr_text, "Первый текст,\nsecond line!");
        assert!(app.ocr_selection.words.is_empty());
        app.show_ocr = true;
        app.select_tool(Tool::Pen);
        assert!(!app.show_ocr && app.tool == Tool::Pen);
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
            assert!(app.text_controls_rect.unwrap().bottom() < bounds.top());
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
            controls.bottom() < input.top(),
            "Text controls must be above the input"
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
            assert!(matches!(app.drag, Some(Drag::Select(_))));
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
            "Native Escape must close capture without any focused-window event"
        );
    }

    #[test]
    fn queued_native_escapes_are_not_lost_before_the_first_ui_frame() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        let input = CaptureInput::simulated();
        input.press_escape();
        input.press_escape();
        input.attach(&ctx);
        app.capture_input = Some(input);
        let mut time = 0.0;
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.tool == Tool::Move);
        assert!(
            output
                .viewport_output
                .values()
                .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
        );
    }

    #[test]
    fn escape_resets_tools_and_text_editing_before_a_fresh_press_closes_capture() {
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
        assert!(app.text_controls_rect.unwrap().bottom() < app.text_input_rect.unwrap().top());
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
