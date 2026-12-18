use super::*;

impl ScreenText {
    pub(super) fn local_monitors(&self, screen: Rect) -> Vec<Rect> {
        let scale = self.scale(screen);
        self.monitor_rects
            .iter()
            .map(|&[left, top, right, bottom]| {
                Rect::from_min_max(
                    screen.min + (Vec2::new(left as f32, top as f32) - self.capture_origin) * scale,
                    screen.min
                        + (Vec2::new(right as f32, bottom as f32) - self.capture_origin) * scale,
                )
            })
            .collect()
    }

    pub(super) fn fullscreen_selection(&mut self, ctx: &egui::Context, screen: Rect) {
        if self.live || self.video.active() {
            return;
        }
        if let Some(selection) = self.selection {
            let monitor =
                layout::palette_screen(selection, screen, &self.local_monitors(screen), None);
            self.selection = Some(monitor);
            self.drag = None;
            self.text_frame_drag = None;
            ctx.request_repaint();
        }
    }

    pub(super) fn paint_capture_frame(&self, painter: &egui::Painter, selection: Rect) {
        let color = if matches!(self.video.phase, super::video_ui::Phase::Recording) {
            Color32::from_rgb(244, 76, 76)
        } else {
            Color32::WHITE
        };
        let outline = selection.shrink(0.5);
        let corners = [
            outline.left_top(),
            outline.right_top(),
            outline.right_bottom(),
            outline.left_bottom(),
            outline.left_top(),
        ];
        painter.add(egui::Shape::dashed_line(
            &corners,
            Stroke::new(1.0_f32, color),
            3.0,
            3.0,
        ));
        if !self.video.active() {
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
        }
    }

    pub(super) fn capture_size_bar(&mut self, ctx: &egui::Context, screen: Rect) {
        if self.live {
            return;
        }
        let Some(selection) = self
            .selection
            .filter(|rect| rect.width() >= 2.0 && rect.height() >= 2.0)
        else {
            return;
        };
        let Some((_, _, width, height)) = self.crop_bounds(screen) else {
            return;
        };
        let text = format!("{width}×{height}");
        let font = FontId::proportional(11.0);
        let text_size = ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.clone(), font.clone(), Color32::WHITE)
                .size()
        });
        let size = Vec2::new(text_size.x + 44.0, 26.0);
        let monitor = layout::palette_screen(selection, screen, &self.local_monitors(screen), None);
        let avoid: Vec<_> = self
            .palette_rect
            .into_iter()
            .chain(self.text_input_rect)
            .collect();
        let Some(position) = layout::size_label_placement(selection, size, monitor, &avoid) else {
            return;
        };
        let origin =
            ctx.input(|input| input.viewport().outer_rect.unwrap_or(screen).min - screen.min);
        let builder = egui::ViewportBuilder::default()
            .with_title("FastShot — Размер")
            .with_inner_size(size)
            .with_position(position + origin)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false);
        let enabled = !self.video.active();
        let mut fullscreen = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("capture-size"),
            builder,
            |bar, class| {
                let embedded = class == egui::ViewportClass::Embedded;
                if !embedded && let Some(presentation) = &self.presentation {
                    presentation.own_size_bar();
                }
                let mut contents = |ui: &mut egui::Ui| {
                    ui.set_width(size.x - 4.0);
                    ui.set_height(22.0);
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&text)
                                .font(font.clone())
                                .color(Color32::WHITE),
                        );
                        ui.separator();
                        let button = ui
                            .add_enabled_ui(enabled, |ui| {
                                let (rect, response) =
                                    ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                let stroke = Stroke::new(
                                    1.5_f32,
                                    if ui.is_enabled() {
                                        Color32::WHITE
                                    } else {
                                        Color32::GRAY
                                    },
                                );
                                if response.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        2.0,
                                        Color32::from_white_alpha(28),
                                    );
                                }
                                let bounds = rect.shrink(5.0);
                                for corner in [
                                    bounds.left_top(),
                                    bounds.right_top(),
                                    bounds.right_bottom(),
                                    bounds.left_bottom(),
                                ] {
                                    let dx = if corner.x < bounds.center().x {
                                        4.0
                                    } else {
                                        -4.0
                                    };
                                    let dy = if corner.y < bounds.center().y {
                                        4.0
                                    } else {
                                        -4.0
                                    };
                                    ui.painter().line_segment(
                                        [corner + Vec2::new(dx, 0.0), corner],
                                        stroke,
                                    );
                                    ui.painter().line_segment(
                                        [corner, corner + Vec2::new(0.0, dy)],
                                        stroke,
                                    );
                                }
                                response.hint("На весь монитор")
                            })
                            .inner;
                        #[cfg(test)]
                        {
                            self.fullscreen_button = Some(button.rect);
                        }
                        fullscreen = button.clicked();
                    });
                };
                let frame = egui::Frame::new()
                    .fill(Color32::from_rgb(35, 38, 44))
                    .inner_margin(2.0);
                if embedded {
                    egui::Area::new(egui::Id::new("capture-size"))
                        .default_size(size)
                        .order(egui::Order::Foreground)
                        .movable(false)
                        .constrain(false)
                        .fixed_pos(position)
                        .show(bar, |ui| frame.show(ui, &mut contents));
                } else {
                    egui::CentralPanel::default()
                        .frame(frame)
                        .show(bar, &mut contents);
                }
            },
        );
        if fullscreen {
            self.fullscreen_selection(ctx, screen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{click, drag_path, frame, frame_output, ocr_app};
    use crate::app::video_ui::Phase;
    use std::time::Duration;

    fn has_frozen_frame(app: &ScreenText, output: &egui::FullOutput) -> bool {
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == app.background.id())
        })
    }

    #[test]
    fn moving_a_recording_keeps_its_physical_size_at_fractional_scale_and_desktop_edges() {
        for scale in [0.5, 0.8, 1.0, 1.25] {
            let (_, mut app) = ocr_app();
            app.select_tool(Tool::Move);
            app.video.mode = true;
            app.video.phase = Phase::Recording;
            let screen =
                Rect::from_min_size(Pos2::new(-100.0, -50.0), Vec2::new(1040.0, 620.0) * scale);
            let region = crate::recording::Region {
                x: 100,
                y: 80,
                width: 101,
                height: 51,
            };
            app.video.region = Some(region);
            let origin = Rect::from_min_size(
                screen.min + Vec2::new(100.0, 80.0) * scale,
                Vec2::new(101.0, 51.0) * scale,
            );
            for delta in [
                Vec2::new(15.25, 27.7),
                Vec2::splat(-2000.0),
                Vec2::splat(2000.0),
            ] {
                app.selection = Some(origin);
                app.drag = Some(Drag::Region(origin.center(), origin));
                app.update_drag(origin.center() + delta, screen, false);
                let (x, y, width, height) = app.crop_bounds(screen).unwrap();
                assert_eq!([width, height], [101, 51]);
                assert!(x + width <= 1040 && y + height <= 620);
            }
        }
    }

    #[test]
    fn screenshot_and_idle_video_share_the_frame_geometry_and_crop_interactions() {
        let mut geometry = Vec::new();
        let mut crops = Vec::new();
        let mut cursors = Vec::new();
        for video in [false, true] {
            let (ctx, mut app) = ocr_app();
            app.select_tool(Tool::Move);
            app.video.mode = video;
            let selection = app.selection.unwrap();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                app.paint_capture_frame(&ctx.layer_painter(egui::LayerId::background()), selection);
            });
            geometry.push(output.shapes);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let mut icons = Vec::new();
            for point in [
                selection.left_top(),
                selection.center(),
                Pos2::new(100.0, 100.0),
            ] {
                icons.push(
                    frame_output(
                        &mut app,
                        &ctx,
                        &mut time,
                        vec![egui::Event::PointerMoved(point)],
                    )
                    .platform_output
                    .cursor_icon,
                );
            }
            cursors.push(icons);
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    selection.left_top(),
                    Pos2::new(280.0, 180.0),
                    Pos2::new(260.0, 160.0),
                ],
            );
            let center = app.selection.unwrap().center();
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    center,
                    center + Vec2::new(10.0, 10.0),
                    center + Vec2::new(20.0, 20.0),
                ],
            );
            crops.push(app.selection);
        }
        assert_eq!(geometry[0], geometry[1]);
        assert_eq!(cursors[0], cursors[1]);
        assert_eq!(cursors[1][2], egui::CursorIcon::Crosshair);
        assert_eq!(crops[0], crops[1]);
        assert_ne!(crops[0].unwrap().min, Pos2::new(300.0, 200.0));
    }

    #[test]
    fn copying_and_saving_live_modes_preserves_modes_tools_annotations_and_recording() {
        for (detach, video, recording) in [
            (true, false, false),
            (false, true, false),
            (false, true, true),
            (true, true, true),
        ] {
            let (ctx, mut app) = ocr_app();
            app.select_tool(Tool::Step);
            let mut time = 0.0;
            frame(&mut app, &ctx, &mut time, Vec::new());
            app.add_step(Pos2::new(500.0, 300.0), ctx.content_rect());
            app.select_tool(Tool::Move);
            let crop = app.selection;
            if detach {
                app.toggle_detach(&ctx, ctx.content_rect());
            }
            app.video.mode = video;
            if recording {
                app.video.phase = Phase::Recording;
            }
            app.select_tool(Tool::Move);
            app.settings.autosave = true;
            app.settings.autosave_when = AutosaveWhen::Copy;
            let directory = settings::tests::directory("persistent-live-export");
            app.settings.save_directory = directory.clone();
            let before = app.document.snapshot();
            let base = app.document.base.clone();
            let selected = app.selection;
            let shortcut = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            };
            let output = frame_output(&mut app, &ctx, &mut time, vec![shortcut(egui::Key::C)]);
            let copied = output
                .platform_output
                .commands
                .iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyImage(image) => Some(image),
                    _ => None,
                })
                .unwrap();
            assert_eq!(copied.size, if detach { [1040, 620] } else { [500, 250] });
            frame(&mut app, &ctx, &mut time, vec![shortcut(egui::Key::S)]);
            assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
            assert_eq!(app.live, detach);
            assert_eq!(app.video.mode, video);
            assert_eq!(app.video.active(), recording);
            assert_eq!(app.selection, selected);
            if detach {
                assert_eq!(app.selection_before_detach, crop);
            }
            assert_eq!(app.tool, Tool::Move);
            assert!(app.document.snapshot() == before);
            assert_eq!(app.document.base, base);
            assert!(!app.finish_next_frame && !app.video.close_after);
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn detach_and_video_keep_the_desktop_fullscreen_without_a_frame_in_both_activation_orders() {
        for detach_first in [false, true] {
            let (ctx, mut app) = ocr_app();
            app.select_tool(Tool::Move);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let original = app.selection;
            let screen = ctx.content_rect();
            if detach_first {
                app.toggle_detach(&ctx, screen);
            }
            let camera = app.video.button.unwrap().center();
            click(&mut app, &ctx, &mut time, camera);
            if !detach_first {
                app.toggle_detach(&ctx, screen);
            }
            assert!(app.live && app.video.mode);
            assert_eq!(app.selection, Some(screen));
            let region = app.video_region(screen).unwrap();
            assert_eq!(
                (region.width, region.height),
                app.document.base.dimensions()
            );
            for (phase, paused) in [
                (Phase::Idle, false),
                (Phase::Recording, false),
                (Phase::Recording, true),
            ] {
                app.video.phase = phase;
                app.video.paused = paused;
                let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
                assert!(!has_frozen_frame(&app, &output));
                assert!(app.fullscreen_button.is_none());
                assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Rect(rect) if rect.rect == screen && rect.stroke.width == 2.0)));
                for text in [
                    "Управление окнами",
                    "Перемещение",
                    "Рисование",
                    "Esc — указатель / остановить запись",
                ] {
                    assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                        egui::Shape::Text(label) if label.galley.job.text == text)));
                }
            }
            app.video.phase = Phase::Idle;
            app.toggle_detach(&ctx, screen);
            assert!(!app.live && app.video.mode);
            assert_eq!(app.selection, original);
            let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
            assert!(!has_frozen_frame(&app, &output));
            assert!(app.fullscreen_button.is_some());
            app.toggle_detach(&ctx, screen);
            app.toggle_video(&ctx);
            assert!(app.live && !app.video.mode);
            assert_eq!(app.selection, Some(screen));
        }
    }

    #[test]
    fn camera_is_live_before_recording_and_its_region_can_be_replaced_and_resized() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        app.toggle_video(&ctx);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(!has_frozen_frame(&app, &output));
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[
                Pos2::new(300.0, 200.0),
                Pos2::new(285.0, 185.0),
                Pos2::new(270.0, 170.0),
            ],
        );
        assert_eq!(app.selection.unwrap().min, Pos2::new(270.0, 170.0));
        drag_path(
            &mut app,
            &ctx,
            &mut time,
            &[
                Pos2::new(60.0, 260.0),
                Pos2::new(140.0, 350.0),
                Pos2::new(220.0, 400.0),
            ],
        );
        assert_eq!(
            app.selection.unwrap(),
            Rect::from_min_max(Pos2::new(60.0, 260.0), Pos2::new(220.0, 400.0))
        );
        app.toggle_video(&ctx);
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(has_frozen_frame(&app, &output));
    }

    #[test]
    fn fullscreen_button_works_with_the_pointer_on_the_selected_monitor_at_different_scales() {
        for pixel_scale in [1, 2] {
            let (ctx, mut app) = ocr_app();
            app.document.base =
                RgbaImage::from_pixel(1040 * pixel_scale, 620 * pixel_scale, image::Rgba([255; 4]));
            app.capture_origin =
                Vec2::new(-1040.0 * pixel_scale as f32, -100.0 * pixel_scale as f32);
            let physical = pixel_scale as i32;
            app.monitor_rects = vec![
                [
                    -1040 * physical,
                    -100 * physical,
                    -520 * physical,
                    520 * physical,
                ],
                [-520 * physical, -100 * physical, 0, 520 * physical],
            ];
            app.selection = Some(Rect::from_min_max(
                Pos2::new(600.0, 200.0),
                Pos2::new(800.0, 450.0),
            ));
            app.video.mode = true;
            app.select_tool(Tool::Pointer);
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let button = app.fullscreen_button.unwrap().center();
            click(&mut app, &ctx, &mut time, button);
            assert_eq!(
                app.selection,
                Some(Rect::from_min_max(
                    Pos2::new(520.0, 0.0),
                    Pos2::new(1040.0, 620.0)
                ))
            );
            let region = app.video_region(ctx.content_rect()).unwrap();
            assert_eq!(
                (region.x, region.y, region.width, region.height),
                (
                    -520 * physical,
                    -100 * physical,
                    520 * pixel_scale,
                    620 * pixel_scale
                )
            );
            app.video.phase = Phase::Recording;
            let fixed = app.selection;
            app.fullscreen_selection(&ctx, ctx.content_rect());
            assert_eq!(app.selection, fixed);
        }
    }

    #[test]
    fn escape_resets_camera_tools_and_closes_from_pointer_only_when_video_is_idle() {
        for detach in [false, true] {
            for active in [false, true] {
                let (ctx, mut app) = ocr_app();
                app.video.mode = true;
                app.live = detach;
                app.select_tool(Tool::Pen);
                if active {
                    app.video.phase = Phase::Recording;
                }
                let mut time = 0.0;
                for (expected, should_close) in [
                    (Tool::Move, false),
                    (Tool::Pointer, false),
                    (Tool::Pointer, !active),
                ] {
                    for pressed in [true, false] {
                        let output = frame_output(
                            &mut app,
                            &ctx,
                            &mut time,
                            vec![egui::Event::Key {
                                key: egui::Key::Escape,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }],
                        );
                        let closes = output.viewport_output.values().any(|viewport| {
                            viewport.commands.contains(&egui::ViewportCommand::Close)
                        });
                        assert_eq!(closes, pressed && should_close);
                    }
                    assert_eq!(app.tool, expected);
                    assert_eq!(app.video.active(), active);
                    assert!(!app.finish_next_frame);
                }
                assert!(app.mouse_passthrough);
                assert_eq!(app.escape_enabled, !active);
            }
        }
    }

    #[test]
    fn recording_status_uses_the_disabled_start_button_without_changing_its_bounds() {
        let (ctx, mut app) = ocr_app();
        app.video.mode = true;
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let idle = app.video.start_button.unwrap();
        for phase in [
            Phase::Countdown(std::time::Instant::now() + Duration::from_secs(2)),
            Phase::Recording,
        ] {
            app.video.phase = phase;
            app.video.elapsed = Duration::from_secs(65);
            let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
            let start = app.video.start_button.unwrap();
            assert_eq!(start, idle);
            let status = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.job.text.starts_with("Запись через")
                            || text.galley.job.text == "● Запись 00:01:05" =>
                    {
                        Some(text)
                    }
                    _ => None,
                })
                .expect("The recording status is rendered");
            assert!(start.contains_rect(Rect::from_min_size(status.pos, status.galley.size())));
            click(&mut app, &ctx, &mut time, start.center());
            assert!(app.video.active());
        }
    }

    #[test]
    fn hints_use_the_same_pointer_anchor_for_different_control_sizes() {
        let mut positions = Vec::new();
        for height in [22.0, 44.0] {
            let ctx = egui::Context::default();
            ctx.style_mut(|style| {
                style.interaction.tooltip_delay = 0.0;
                style.interaction.show_tooltips_only_when_still = false;
            });
            let mut position = None;
            for tick in 0..4 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
                        time: Some(tick as f64),
                        events: vec![egui::Event::PointerMoved(Pos2::new(20.0, 20.0))],
                        ..Default::default()
                    },
                    |ctx| {
                        hints::begin(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.add_sized([100.0, height], egui::Button::new("control"))
                                .hint("Shared hint");
                        });
                        hints::paint(ctx, ctx.content_rect(), &[]);
                    },
                );
                position = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.job.text == "Shared hint" => {
                            Some(text.pos)
                        }
                        _ => None,
                    })
                    .or(position);
            }
            positions.push(position.expect("A hint is shown"));
        }
        assert_eq!(positions[0], positions[1]);
    }
}
