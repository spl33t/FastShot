use super::*;

const HINT: &str = "editor-hover-hint";

#[derive(Clone)]
struct Hint {
    text: String,
    desktop_pointer: Pos2,
    desktop_control: Option<Rect>,
}

pub(super) trait ResponseHint {
    fn hint(self, text: impl Into<String>) -> Self;
    fn disabled_hint(self, text: impl Into<String>) -> Self;
}

fn queue(response: &egui::Response, text: String, disabled: bool) {
    let tooltip = if disabled {
        egui::Tooltip::for_disabled(response)
    } else {
        egui::Tooltip::for_enabled(response)
    };
    if tooltip.popup.is_open()
        && let Some(pointer) = response.ctx.input(|input| input.pointer.hover_pos())
    {
        let origin = response.ctx.input(|input| {
            input
                .viewport()
                .outer_rect
                .map_or(Pos2::ZERO, |rect| rect.min)
        });
        let desktop_control = (response.ctx.viewport_id() != egui::ViewportId::ROOT)
            .then(|| response.ctx.input(|input| input.viewport().outer_rect))
            .flatten();
        response.ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(HINT),
                Hint {
                    text,
                    desktop_pointer: pointer + origin.to_vec2(),
                    desktop_control,
                },
            )
        });
    }
}

impl ResponseHint for egui::Response {
    fn hint(self, text: impl Into<String>) -> Self {
        queue(&self, text.into(), false);
        self
    }

    fn disabled_hint(self, text: impl Into<String>) -> Self {
        queue(&self, text.into(), true);
        self
    }
}

pub(super) fn begin(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<Hint>(egui::Id::new(HINT)));
}

/// Draw every editor hint on the desktop canvas, so its placement is not
/// constrained by the size of the native palette or the dimensions control.
pub(super) fn paint(ctx: &egui::Context, screen: Rect, monitors: &[Rect]) {
    let Some(hint) = ctx.data(|data| data.get_temp::<Hint>(egui::Id::new(HINT))) else {
        return;
    };
    let root_origin = ctx.input(|input| {
        input
            .viewport()
            .outer_rect
            .map_or(Pos2::ZERO, |rect| rect.min)
    });
    let pointer = hint.desktop_pointer - root_origin.to_vec2() + screen.min.to_vec2();
    let bounds = layout::palette_screen(
        Rect::from_center_size(pointer, Vec2::splat(1.0)),
        screen,
        monitors,
        None,
    );
    let color = ctx.style().visuals.text_color();
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout(
            hint.text,
            FontId::proportional(13.0),
            color,
            240.0_f32.min(bounds.width() - 16.0),
        )
    });
    let frame = egui::Frame::popup(&ctx.style());
    let size = galley.size() + frame.total_margin().sum();
    let desired = if let Some(control) = hint.desktop_control {
        let control = control.translate(screen.min - root_origin);
        [
            Pos2::new(control.left(), control.bottom() + 6.0),
            Pos2::new(control.left(), control.top() - size.y - 6.0),
            Pos2::new(control.right() + 6.0, control.top()),
            Pos2::new(control.left() - size.x - 6.0, control.top()),
        ]
        .into_iter()
        .find(|point| bounds.contains_rect(Rect::from_min_size(*point, size)))
        .unwrap_or(control.left_bottom() + Vec2::new(0.0, 6.0))
    } else {
        pointer + Vec2::new(12.0, 18.0)
    };
    let position = Pos2::new(
        desired.x.clamp(
            bounds.left() + 4.0,
            (bounds.right() - size.x - 4.0).max(bounds.left() + 4.0),
        ),
        desired.y.clamp(
            bounds.top() + 4.0,
            (bounds.bottom() - size.y - 4.0).max(bounds.top() + 4.0),
        ),
    );
    egui::Area::new(egui::Id::new(HINT))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .constrain(false)
        .fixed_pos(position)
        .default_size(size)
        .show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.label(galley);
            })
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_palette_hints_are_drawn_outside_the_palette_for_both_button_rows() {
        for row in [15.0, 40.0] {
            let ctx = egui::Context::default();
            let control = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(288.0, 137.0));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1040.0, 620.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::new(HINT),
                                Hint {
                                    text: "A shared native hint".to_owned(),
                                    desktop_pointer: Pos2::new(140.0, 100.0 + row),
                                    desktop_control: Some(control),
                                },
                            )
                        });
                        paint(ctx, ctx.content_rect(), &[]);
                    },
                ));
            }
            let output = output.unwrap();
            let text = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == "A shared native hint" => {
                        Some(text)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(text.pos.y >= control.bottom() + 6.0);
            assert!(text.pos.x >= control.left());
        }
    }
}
