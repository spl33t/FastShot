use super::*;
use egui::ecolor::{Hsva, HsvaGamma};

#[derive(Default)]
pub(super) struct State {
    source: Option<(ColorTarget, [u8; 4])>,
    hsv: HsvaGamma,
    hex: String,
    #[cfg(test)]
    pub hex_rect: Option<Rect>,
    #[cfg(test)]
    pub saturation_rect: Option<Rect>,
    #[cfg(test)]
    pub hue_rect: Option<Rect>,
    #[cfg(test)]
    pub preset_rects: Vec<Rect>,
}

fn hex_color(text: &str, alpha: u8) -> Option<[u8; 4]> {
    let text = text.trim().trim_start_matches('#');
    if !matches!(text.len(), 6 | 8) || !text.is_ascii() {
        return None;
    }
    let mut color = [0, 0, 0, alpha];
    for (index, channel) in color.iter_mut().take(text.len() / 2).enumerate() {
        *channel = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(color)
}

fn hex_text(color: [u8; 4]) -> String {
    let [r, g, b, a] = color;
    if a == 255 {
        format!("{r:02X}{g:02X}{b:02X}")
    } else {
        format!("{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

fn quad(mesh: &mut egui::Mesh, rect: Rect, colors: [Color32; 4]) {
    let base = mesh.vertices.len() as u32;
    for (position, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(position, color);
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

fn interaction_position(response: &egui::Response) -> Option<Pos2> {
    if response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped() {
        (response.clicked() || response.drag_stopped())
            .then(|| primary_release_position(&response.ctx))
            .flatten()
            .or_else(|| response.interact_pointer_pos())
    } else {
        None
    }
}

impl State {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        target: ColorTarget,
        original: [u8; 4],
        height: f32,
    ) -> [u8; 4] {
        if self.source != Some((target, original)) {
            self.hsv = HsvaGamma::from(Hsva::from_srgba_unmultiplied(original));
            self.hex = hex_text(original);
        }
        let previous = self.hsv;
        #[cfg(test)]
        {
            self.preset_rects.clear();
        }
        let gradient_height = (height - 52.0).clamp(48.0, 104.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let width = (ui.available_width() - 22.0).max(40.0);
            let (square, response) =
                ui.allocate_exact_size(Vec2::new(width, gradient_height), Sense::click_and_drag());
            #[cfg(test)]
            {
                self.saturation_rect = Some(square);
            }
            let response = response.on_hover_cursor(egui::CursorIcon::Crosshair);
            if let Some(point) = interaction_position(&response) {
                self.hsv.s = ((point.x - square.left()) / square.width()).clamp(0.0, 1.0);
                self.hsv.v = (1.0 - (point.y - square.top()) / square.height()).clamp(0.0, 1.0);
            }
            let mut mesh = egui::Mesh::default();
            for x in 0..12 {
                for y in 0..8 {
                    let s0 = x as f32 / 12.0;
                    let s1 = (x + 1) as f32 / 12.0;
                    let v0 = 1.0 - y as f32 / 8.0;
                    let v1 = 1.0 - (y + 1) as f32 / 8.0;
                    let color = |s, v| {
                        Color32::from(HsvaGamma {
                            h: self.hsv.h,
                            s,
                            v,
                            a: 1.0,
                        })
                    };
                    quad(
                        &mut mesh,
                        Rect::from_min_max(
                            Pos2::new(
                                square.left() + s0 * square.width(),
                                square.top() + (1.0 - v0) * square.height(),
                            ),
                            Pos2::new(
                                square.left() + s1 * square.width(),
                                square.top() + (1.0 - v1) * square.height(),
                            ),
                        ),
                        [color(s0, v0), color(s1, v0), color(s1, v1), color(s0, v1)],
                    );
                }
            }
            ui.painter().add(egui::Shape::mesh(mesh));
            let point = Pos2::new(
                square.left() + self.hsv.s * square.width(),
                square.top() + (1.0 - self.hsv.v) * square.height(),
            );
            ui.painter()
                .circle_stroke(point, 4.0, Stroke::new(3.0_f32, Color32::BLACK));
            ui.painter()
                .circle_stroke(point, 4.0, Stroke::new(1.5_f32, Color32::WHITE));
            let (hue, response) =
                ui.allocate_exact_size(Vec2::new(16.0, gradient_height), Sense::click_and_drag());
            #[cfg(test)]
            {
                self.hue_rect = Some(hue);
            }
            let response = response
                .hint("Тон")
                .on_hover_cursor(egui::CursorIcon::Crosshair);
            if let Some(point) = interaction_position(&response) {
                self.hsv.h = ((point.y - hue.top()) / hue.height()).clamp(0.0, 1.0);
            }
            let mut mesh = egui::Mesh::default();
            for index in 0..6 {
                let h0 = index as f32 / 6.0;
                let h1 = (index + 1) as f32 / 6.0;
                let color = |h| {
                    Color32::from(HsvaGamma {
                        h,
                        s: 1.0,
                        v: 1.0,
                        a: 1.0,
                    })
                };
                quad(
                    &mut mesh,
                    Rect::from_min_max(
                        Pos2::new(hue.left(), hue.top() + h0 * hue.height()),
                        Pos2::new(hue.right(), hue.top() + h1 * hue.height()),
                    ),
                    [color(h0), color(h0), color(h1), color(h1)],
                );
            }
            ui.painter().add(egui::Shape::mesh(mesh));
            let y = hue.top() + self.hsv.h * hue.height();
            let line = [
                Pos2::new(hue.left() - 1.0, y),
                Pos2::new(hue.right() + 1.0, y),
            ];
            ui.painter()
                .line_segment(line, Stroke::new(3.0_f32, Color32::BLACK));
            ui.painter()
                .line_segment(line, Stroke::new(1.5_f32, Color32::WHITE));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for color in [
                [244, 37, 48, 255],
                [255, 136, 32, 255],
                [255, 214, 45, 255],
                [44, 181, 97, 255],
                [28, 189, 205, 255],
                [58, 120, 235, 255],
                [144, 84, 218, 255],
                [231, 79, 156, 255],
                [255, 255, 255, 255],
                [24, 28, 35, 255],
                [0, 0, 0, 0],
            ] {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                #[cfg(test)]
                {
                    self.preset_rects.push(rect);
                }
                egui::color_picker::show_color_at(
                    ui.painter(),
                    Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]),
                    rect.shrink(1.0),
                );
                let response = response.hint(if color[3] == 0 {
                    "Прозрачный".to_owned()
                } else {
                    format!("#{}", hex_text(color))
                });
                if response.clicked() {
                    self.hsv = HsvaGamma::from(Hsva::from_srgba_unmultiplied(color));
                }
            }
        });
        let mut hex_focused = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label("#");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.hex)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(80.0)
                        .char_limit(9),
                )
                .hint("HEX: RRGGBB или RRGGBBAA");
            #[cfg(test)]
            {
                self.hex_rect = Some(field.rect);
            }
            hex_focused = field.has_focus();
            if field.changed()
                && let Some(color) = hex_color(&self.hex, (self.hsv.a * 255.0).round() as u8)
            {
                self.hsv = HsvaGamma::from(Hsva::from_srgba_unmultiplied(color));
            }
            ui.label("Непр.");
            ui.spacing_mut().slider_width = 76.0;
            let mut alpha = self.hsv.a * 100.0;
            if ui
                .add(
                    egui::Slider::new(&mut alpha, 0.0..=100.0)
                        .integer()
                        .suffix("%"),
                )
                .hint("Непрозрачность")
                .changed()
            {
                self.hsv.a = alpha / 100.0;
            }
        });
        let color = Hsva::from(self.hsv).to_srgba_unmultiplied();
        if !hex_focused {
            self.hex = hex_text(color);
        }
        self.source = Some((target, color));
        if self.hsv != previous {
            ui.ctx().request_repaint();
        }
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{click, frame, ocr_app};

    #[test]
    fn hex_editing_and_presets_change_the_color_without_creating_annotations() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        app.color_editor = Some(ColorTarget::Ink);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        println!(
            "COLOR_PICKER_LAYOUT hex={:?} preset={:?}",
            app.color_picker.hex_rect.unwrap().center() - app.palette_rect.unwrap().min,
            app.color_picker.preset_rects[0].center() - app.palette_rect.unwrap().min
        );
        let field = app.color_picker.hex_rect.unwrap().center();
        click(&mut app, &ctx, &mut time, field);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
                },
                egui::Event::Text("33AA88".to_owned()),
            ],
        );
        assert_eq!(app.ink, [0x33, 0xaa, 0x88, 255]);
        let transparent = app.color_picker.preset_rects.last().unwrap().center();
        click(&mut app, &ctx, &mut time, transparent);
        assert_eq!(app.ink[3], 0);
        assert!(app.document.marks.is_empty() && app.document.notes.is_empty());
    }

    #[test]
    fn choosing_a_hue_for_white_is_preserved_until_saturation_is_changed() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Pen);
        app.ink = [255; 4];
        app.color_editor = Some(ColorTarget::Ink);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let hue = app.color_picker.hue_rect.unwrap();
        click(
            &mut app,
            &ctx,
            &mut time,
            Pos2::new(hue.center().x, hue.top() + hue.height() * 0.66),
        );
        assert_eq!(app.ink, [255; 4]);
        let sv = app.color_picker.saturation_rect.unwrap();
        click(
            &mut app,
            &ctx,
            &mut time,
            sv.right_top() + Vec2::new(-1.0, 1.0),
        );
        assert!(app.ink[2] > 200 && app.ink[0] < 30, "{:?}", app.ink);
    }

    #[test]
    fn hex_accepts_alpha_and_rejects_partial_or_invalid_values() {
        assert_eq!(hex_color("#11223380", 255), Some([0x11, 0x22, 0x33, 0x80]));
        assert_eq!(hex_color("aabbcc", 75), Some([0xaa, 0xbb, 0xcc, 75]));
        for invalid in ["", "123", "12QQ34", "фффффф", "1122334455"] {
            assert_eq!(hex_color(invalid, 255), None);
        }
    }
}
