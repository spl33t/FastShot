use super::*;
use crate::recording::{self, Format};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) enum Phase {
    #[default]
    Idle,
    Countdown(Instant),
    Preparing(Instant),
    Recording,
}

#[derive(Default)]
pub(super) struct State {
    pub mode: bool,
    pub phase: Phase,
    pub session: Option<recording::Session>,
    pub elapsed: Duration,
    pub paused: bool,
    pub close_after: bool,
    pub outcome: Option<recording::Outcome>,
    pub button: Option<Rect>,
    pub start_button: Option<Rect>,
    pub stop_button: Option<Rect>,
    pub pause_button: Option<Rect>,
    pub scene: Option<recording::Scene>,
    pub outcome_link: Option<Rect>,
    pub reveal_pending: Option<std::path::PathBuf>,
    pub region: Option<recording::Region>,
    pub system_audio_button: Option<Rect>,
    pub microphone_button: Option<Rect>,
}
impl State {
    pub fn active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }
    pub fn transparent(&self) -> bool {
        self.mode || self.active()
    }
    pub fn editing(&self) -> bool {
        matches!(self.phase, Phase::Recording)
            && !self
                .session
                .as_ref()
                .is_some_and(|session| session.stopping)
    }
}

impl ScreenText {
    pub(super) fn toggle_video(&mut self, ctx: &egui::Context) {
        if self.video.active() {
            return;
        }
        if self.video.mode {
            if self.live {
                self.video.mode = false;
            } else {
                self.freeze_live(ctx);
            }
        } else {
            self.video.mode = true;
            if !self.live {
                self.select_tool(Tool::Move);
            }
        }
        ctx.request_repaint();
    }

    fn video_crop(&self, screen: Rect) -> Option<(u32, u32, u32, u32)> {
        if self.live {
            Some((
                0,
                0,
                self.document.base.width(),
                self.document.base.height(),
            ))
        } else {
            self.crop_bounds(screen)
        }
    }

    pub(super) fn video_region(&self, screen: Rect) -> anyhow::Result<recording::Region> {
        let (x, y, width, height) = self
            .video_crop(screen)
            .ok_or_else(|| anyhow::anyhow!("Выделите область для видео"))?;
        let region = recording::Region {
            x: self.capture_origin.x as i32 + x as i32,
            y: self.capture_origin.y as i32 + y as i32,
            width,
            height,
        };
        region.size(self.settings.recording.format)?;
        Ok(region)
    }

    pub(super) fn stop_video(&mut self, ctx: &egui::Context) {
        if let Some(session) = &mut self.video.session {
            session.stop();
        } else {
            self.video.scene = None;
            self.video.phase = Phase::Idle;
            if let Some(presentation) = &self.presentation {
                let _ = presentation.exclude_from_recording(false);
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn poll_video(&mut self, ctx: &egui::Context, screen: Rect) {
        let mut completed = None;
        if let Some(session) = &self.video.session {
            while let Some(event) = session.poll() {
                match event {
                    recording::Event::Started => self.video.phase = Phase::Recording,
                    recording::Event::Progress(elapsed, paused) => {
                        self.video.elapsed = elapsed;
                        self.video.paused = paused;
                    }
                    recording::Event::Audio(system, microphone, error) => {
                        self.settings.recording.system_audio = system;
                        self.settings.recording.microphone = microphone;
                        if let Err(error) = self.settings.save() {
                            self.error =
                                Some(format!("Не удалось сохранить параметры звука: {error:#}"));
                        }
                        if let Some(error) = error {
                            self.error = Some(format!(
                                "Не удалось включить звук:\n{error}\nЗапись продолжается."
                            ));
                        }
                    }
                    recording::Event::Finished(result) => completed = Some(result),
                }
            }
        }
        if let Some(result) = completed {
            self.video.session.take();
            self.video.phase = Phase::Idle;
            self.video.scene = None;
            self.drag = None;
            self.text_frame_drag = None;
            if let Some(presentation) = &self.presentation {
                let _ = presentation.exclude_from_recording(false);
            }
            match result {
                Ok(Some(outcome)) => {
                    crate::native::notify(crate::copy_notification::Notice::Saved {
                        path: outcome.path.clone(),
                        video: true,
                    });
                    if let Some(warning) = &outcome.warning {
                        self.error = Some(format!(
                            "{warning}\nЗапись сохранена: {}",
                            outcome.path.display()
                        ));
                    }
                    self.video.outcome = Some(outcome);
                }
                Ok(None) => {}
                Err(error) => self.error = Some(format!("Не удалось записать видео: {error}")),
            }
        }
        let now = Instant::now();
        match self.video.phase {
            Phase::Countdown(deadline) if now >= deadline => {
                let result = self
                    .presentation
                    .as_ref()
                    .map(|p| p.exclude_from_recording(true))
                    .unwrap_or(Ok(()));
                match result {
                    Ok(()) => {
                        self.select_tool(Tool::Pointer);
                        self.video.phase = Phase::Preparing(now + Duration::from_millis(200));
                    }
                    Err(error) => {
                        self.error = Some(format!("{error:#}"));
                        self.video.phase = Phase::Idle;
                    }
                }
            }
            Phase::Preparing(deadline) if now >= deadline && self.video.session.is_none() => {
                match self.video_region(screen).and_then(|region| {
                    let (x, y, width, height) = self
                        .video_crop(screen)
                        .ok_or_else(|| anyhow::anyhow!("Область видео недоступна"))?;
                    let scene = recording::Scene::new(
                        self.fonts.clone(),
                        &self.document,
                        [x, y, width, height],
                    );
                    self.video.scene = Some(scene.clone());
                    self.video.region = Some(region);
                    recording::Session::start(
                        region,
                        self.settings.recording.clone(),
                        self.settings.save_directory.clone(),
                        ctx.clone(),
                        scene,
                    )
                }) {
                    Ok(session) => self.video.session = Some(session),
                    Err(error) => {
                        self.error = Some(format!("{error:#}"));
                        self.stop_video(ctx);
                    }
                }
            }
            _ => {}
        }
        if let Some(presentation) = &self.presentation {
            let state = if self
                .video
                .session
                .as_ref()
                .is_some_and(|session| session.stopping)
            {
                5
            } else {
                match self.video.phase {
                    Phase::Idle => 0,
                    Phase::Countdown(_) => 1,
                    Phase::Preparing(_) => 2,
                    Phase::Recording if self.video.paused => 4,
                    Phase::Recording => 3,
                }
            };
            presentation.recording_state(state);
        }
        if self.video.active() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if !self.video.active() && self.video.close_after {
            self.video.close_after = false;
            self.close(ctx);
        }
    }

    pub(super) fn video_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, screen: Rect) {
        self.video.outcome_link = None;
        let active = self.video.active();
        let stopping = self.video.session.as_ref().is_some_and(|s| s.stopping);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Видео");
            ui.add_enabled_ui(!active, |ui| {
                changed |= ui
                    .selectable_value(&mut self.settings.recording.format, Format::Mp4, "MP4")
                    .changed();
                changed |= ui
                    .selectable_value(&mut self.settings.recording.format, Format::Gif, "GIF")
                    .changed();
            });
            ui.separator();
            ui.label("Звук");
            let mp4 = self.settings.recording.format == Format::Mp4;
            ui.add_enabled_ui(mp4 && (!active || self.video.editing()), |ui| {
                let system = icon_button(
                    ui,
                    Icon::SystemAudio,
                    mp4 && self.settings.recording.system_audio,
                    "Системный звук",
                );
                self.video.system_audio_button = Some(system.rect);
                if system.clicked() {
                    self.settings.recording.system_audio = !self.settings.recording.system_audio;
                    changed = true;
                }
                let microphone = icon_button(
                    ui,
                    Icon::Microphone,
                    mp4 && self.settings.recording.microphone,
                    "Микрофон",
                );
                self.video.microphone_button = Some(microphone.rect);
                if microphone.clicked() {
                    self.settings.recording.microphone = !self.settings.recording.microphone;
                    changed = true;
                }
            })
            .response
            .disabled_hint(if mp4 {
                "Дождитесь начала или завершения записи"
            } else {
                "GIF сохраняется без звука"
            });
        });
        if changed && let Some(session) = &self.video.session {
            session.audio(
                self.settings.recording.system_audio,
                self.settings.recording.microphone,
            );
        }
        if changed && let Err(error) = self.settings.save() {
            self.error = Some(format!("Не удалось сохранить параметры видео: {error:#}"));
        }
        let seconds = self.video.elapsed.as_secs();
        let status = if stopping {
            "Сохранение…".to_owned()
        } else {
            match self.video.phase {
                Phase::Idle => "● Начать запись".to_owned(),
                Phase::Countdown(deadline) => format!(
                    "Запись через {}…",
                    deadline.saturating_duration_since(Instant::now()).as_secs() + 1
                ),
                Phase::Preparing(_) => "Подготовка…".to_owned(),
                Phase::Recording => format!(
                    "{} {:02}:{:02}:{:02}",
                    if self.video.paused {
                        "Пауза"
                    } else {
                        "● Запись"
                    },
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                ),
            }
        };
        ui.horizontal(|ui| {
            let start = ui.add_enabled(
                !active,
                egui::Button::new(status).min_size(Vec2::new(132.0, 18.0)),
            );
            self.video.start_button = Some(start.rect);
            if start.clicked() {
                match self.video_region(screen) {
                    Ok(_) => {
                        self.color_editor = None;
                        self.show_text_settings = false;
                        self.selected_note = None;
                        self.selected_step = None;
                        self.close_ocr();
                        self.drag = None;
                        self.text_frame_drag = None;
                        self.video.outcome = None;
                        self.video.elapsed = Duration::ZERO;
                        self.video.paused = false;
                        self.video.phase =
                            Phase::Countdown(Instant::now() + Duration::from_secs(3));
                        ctx.request_repaint();
                    }
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
            let pause = ui.add_enabled(
                matches!(self.video.phase, Phase::Recording) && !stopping,
                egui::Button::new(if self.video.paused {
                    "Продолжить"
                } else {
                    "Пауза"
                })
                .min_size(Vec2::new(88.0, 0.0)),
            );
            self.video.pause_button = Some(pause.rect);
            if pause.clicked()
                && let Some(session) = &self.video.session
            {
                session.pause(!self.video.paused);
            }
            let stop = ui.add_enabled(active && !stopping, egui::Button::new("Стоп"));
            self.video.stop_button = Some(stop.rect);
            if stop.clicked() {
                self.stop_video(ctx);
            }
        });
        if let Some(outcome) = &self.video.outcome {
            let label = format!(
                "Сохранено: {}",
                outcome
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            );
            let link = ui
                .scope(|ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.link(label).hint(outcome.path.to_string_lossy().as_ref())
                })
                .inner;
            self.video.outcome_link = Some(link.rect);
            if link.clicked() {
                self.video.reveal_pending = Some(outcome.path.clone());
                self.select_tool(Tool::Pointer);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn sync_video_region(&mut self, screen: Rect) {
        if self.video.editing()
            && let (Some(session), Ok(region), Some((x, y, _, _))) = (
                &self.video.session,
                self.video_region(screen),
                self.video_crop(screen),
            )
            && self.video.region != Some(region)
        {
            session.move_to([region.x, region.y], [x, y]);
            self.video.region = Some(region);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{click, drag_path, frame, frame_output, ocr_app};

    #[test]
    fn audio_sources_can_be_toggled_independently_while_recording_and_paused() {
        for paused in [false, true] {
            let (ctx, mut app) = ocr_app();
            app.select_tool(Tool::Move);
            app.video.mode = true;
            app.video.phase = Phase::Recording;
            app.video.paused = paused;
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let system = app.video.system_audio_button.unwrap().center();
            let microphone = app.video.microphone_button.unwrap().center();
            eprintln!(
                "audio button centers relative to palette: system={:?}; microphone={:?}",
                system - app.palette_rect.unwrap().min,
                microphone - app.palette_rect.unwrap().min
            );
            click(&mut app, &ctx, &mut time, system);
            assert!(!app.settings.recording.system_audio && app.settings.recording.microphone);
            click(&mut app, &ctx, &mut time, microphone);
            assert!(!app.settings.recording.system_audio && !app.settings.recording.microphone);
            click(&mut app, &ctx, &mut time, system);
            assert!(app.settings.recording.system_audio && !app.settings.recording.microphone);
            click(&mut app, &ctx, &mut time, microphone);
            assert!(app.settings.recording.system_audio && app.settings.recording.microphone);
            assert!(app.video.editing());
            assert_eq!(app.video.paused, paused);
            app.settings.recording.format = Format::Gif;
            frame(&mut app, &ctx, &mut time, Vec::new());
            click(&mut app, &ctx, &mut time, system);
            click(&mut app, &ctx, &mut time, microphone);
            assert!(app.settings.recording.system_audio && app.settings.recording.microphone);
        }
    }

    #[test]
    fn format_and_sound_share_a_row_and_saved_recordings_use_a_compact_file_link() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        app.video.mode = true;
        app.video.outcome = Some(recording::Outcome {
            path: std::path::PathBuf::from("FastShot-2026-12-13-recording.mp4"),
            warning: None,
        });
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        let label_position = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => Some(text.pos),
                    _ => None,
                })
                .unwrap()
        };
        assert!((label_position("Видео").y - label_position("Звук").y).abs() < 1.0);
        assert!(!output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text=="Открыть папку")));
        let panel = app.palette_rect.unwrap();
        let link = app.video.outcome_link.unwrap();
        assert!(link.height() < 24.0 && panel.contains_rect(link));
        let relative = link.center() - panel.min;
        println!("VIDEO_SAVED_LINK_LAYOUT {:?}", relative);
    }

    #[test]
    fn video_palette_keeps_its_buttons_and_disables_unavailable_actions_during_countdown() {
        let (ctx, mut app) = ocr_app();
        app.video.mode = true;
        app.select_tool(Tool::Step);
        app.add_step(
            Pos2::new(400.0, 300.0),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0)),
        );
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        let mut positions = None;
        for phase in [
            Phase::Idle,
            Phase::Countdown(Instant::now() + Duration::from_secs(600)),
            Phase::Preparing(Instant::now() + Duration::from_secs(600)),
            Phase::Recording,
        ] {
            app.video.phase = phase;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let panel = app.palette_rect.unwrap();
            let buttons = [
                app.pointer_button.unwrap(),
                app.pen_button.unwrap(),
                app.step_button.unwrap(),
                app.detach_button.unwrap(),
                app.video.button.unwrap(),
                app.clear_button.unwrap().0,
                app.video.start_button.unwrap(),
                app.video.pause_button.unwrap(),
                app.video.stop_button.unwrap(),
            ]
            .map(|rect| rect.translate(-panel.min.to_vec2()));
            if let Some(expected) = positions {
                assert_eq!(
                    buttons, expected,
                    "Recording phases must preserve the panel layout"
                );
            } else {
                positions = Some(buttons);
            }
            assert!(
                buttons[6].top() > buttons[5].bottom(),
                "Recording controls belong below the editor actions"
            );
            if app.video.active() && !app.video.editing() {
                assert!(!app.clear_button.unwrap().1);
                assert!(!app.undo_button.unwrap().1);
                let before = app.document.snapshot();
                for button in [
                    app.pen_button.unwrap(),
                    app.clear_button.unwrap().0,
                    app.detach_button.unwrap(),
                    app.video.button.unwrap(),
                    app.video.start_button.unwrap(),
                ] {
                    click(&mut app, &ctx, &mut time, button.center());
                }
                assert_eq!(app.tool, Tool::Move);
                assert!(app.video.mode && !app.live);
                assert!(app.document.snapshot() == before);
            }
        }
        assert!(app.clear_button.unwrap().1);
        let pen = app.pen_button.unwrap().center();
        click(&mut app, &ctx, &mut time, pen);
        assert_eq!(app.tool, Tool::Pen);
    }

    #[test]
    fn recording_border_remains_visible_with_the_pointer_and_while_paused() {
        fn red_border(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().any(red_border),
                egui::Shape::LineSegment { stroke, .. } => {
                    stroke.color == Color32::from_rgb(244, 76, 76)
                }
                _ => false,
            }
        }
        let (ctx, mut app) = ocr_app();
        app.video.mode = true;
        app.select_tool(Tool::Pointer);
        let mut time = 0.0;
        for paused in [false, true] {
            app.video.phase = Phase::Recording;
            app.video.paused = paused;
            let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
            assert!(
                output.shapes.iter().any(|shape| red_border(&shape.shape)),
                "The capture border must be drawn even with the pass-through pointer"
            );
            assert!(!output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Mesh(mesh) if mesh.texture_id == app.background.id()
            )));
        }
    }

    #[test]
    fn recording_step_click_uses_the_release_position_when_the_pointer_moves_in_the_same_frame() {
        let (ctx, mut app) = ocr_app();
        app.video.phase = Phase::Recording;
        app.select_tool(Tool::Step);
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        let point = Pos2::new(500.0, 300.0);

        let button = |pressed| egui::Event::PointerButton {
            pos: point,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(point), button(true)],
        );
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![
                button(false),
                egui::Event::PointerMoved(Pos2::new(580.0, 380.0)),
            ],
        );
        assert_eq!(app.document.steps.len(), 1);
        assert_eq!(app.document.steps[0].center, [500.0, 300.0]);
    }

    #[test]
    fn recording_editor_draws_edits_and_pans_the_capture_without_resizing_or_moving_annotations() {
        for paused in [false, true] {
            let (ctx, mut app) = ocr_app();
            app.select_tool(Tool::Pointer);
            app.video.mode = true;
            app.video.phase = Phase::Recording;
            app.video.paused = paused;
            let crop = app.selection;
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            assert!(app.mouse_passthrough);
            let pen = app.pen_button.unwrap().center();
            click(&mut app, &ctx, &mut time, pen);
            assert!(app.tool == Tool::Pen && !app.mouse_passthrough);
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    Pos2::new(350.0, 250.0),
                    Pos2::new(400.0, 270.0),
                    Pos2::new(450.0, 300.0),
                ],
            );
            assert_eq!(app.document.marks.len(), 1);
            let step = app.step_button.unwrap().center();
            click(&mut app, &ctx, &mut time, step);
            click(&mut app, &ctx, &mut time, Pos2::new(500.0, 300.0));
            assert_eq!(app.document.steps.len(), 1);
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
                vec![key(egui::Key::V, egui::Modifiers::NONE)],
            );
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    Pos2::new(500.0, 300.0),
                    Pos2::new(550.0, 320.0),
                    Pos2::new(600.0, 330.0),
                ],
            );
            assert_eq!(app.document.steps[0].center, [600.0, 330.0]);
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![key(egui::Key::Delete, egui::Modifiers::NONE)],
            );
            assert!(app.document.steps.is_empty());
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
            );
            assert_eq!(app.document.steps.len(), 1);
            drag_path(
                &mut app,
                &ctx,
                &mut time,
                &[
                    Pos2::new(350.0, 350.0),
                    Pos2::new(380.0, 370.0),
                    Pos2::new(420.0, 380.0),
                ],
            );
            let moved_crop = crop.map(|crop| crop.translate(Vec2::new(70.0, 30.0)));
            assert_eq!(app.selection, moved_crop);
            assert_eq!(app.document.steps[0].center, [600.0, 330.0]);
            assert_eq!(app.document.marks[0].points[0], [350.0, 250.0]);
            let text = app.text_button.unwrap().center();
            click(&mut app, &ctx, &mut time, text);
            click(&mut app, &ctx, &mut time, Pos2::new(450.0, 350.0));
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![egui::Event::Text("Video note".into())],
            );
            assert!(
                app.document
                    .notes
                    .iter()
                    .any(|note| note.text == "Video note")
            );
            frame(
                &mut app,
                &ctx,
                &mut time,
                vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            );
            assert!(app.video.editing() && app.tool == Tool::Move && !app.mouse_passthrough);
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
                vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            );

            assert!(app.video.editing() && app.tool == Tool::Pointer && app.mouse_passthrough);
            assert!(!app.show_text_settings);
            // Closing the text settings changes the panel height; let placement
            // finish before clicking its new position, as a native frame does.
            for _ in 0..3 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let (clear, enabled) = app.clear_button.unwrap();
            assert!(enabled);
            click(&mut app, &ctx, &mut time, clear.center());
            frame(&mut app, &ctx, &mut time, Vec::new());
            assert!(
                app.document.marks.is_empty()
                    && app.document.notes.is_empty()
                    && app.document.steps.is_empty()
            );
            let undo = app.undo_button.unwrap().0.center();
            click(&mut app, &ctx, &mut time, undo);
            assert_eq!(app.document.steps.len(), 1);
            assert_eq!(app.document.marks.len(), 1);
            assert_eq!(app.selection, moved_crop);
            assert!(!app.finish_next_frame);
        }
    }

    #[test]
    fn video_countdown_can_be_cancelled_without_touching_annotations_or_selection() {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Step);
        app.add_step(Pos2::new(400.0, 300.0), ctx.content_rect());
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let button = app.video.button.unwrap().center();
        click(&mut app, &ctx, &mut time, button);
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        assert!(app.video.mode);
        let crop = app.selection;
        let before = app.document.snapshot();
        let start = app.video.start_button.unwrap().center();
        click(&mut app, &ctx, &mut time, start);
        assert!(matches!(app.video.phase, Phase::Countdown(_)));
        assert!(app.video.session.is_none());
        let stop = app.video.stop_button.unwrap().center();
        click(&mut app, &ctx, &mut time, stop);
        assert!(!app.video.active());
        assert!(!app.finish_next_frame);
        assert_eq!(app.selection, crop);
        assert!(app.document.snapshot() == before);
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let start = app.video.start_button.unwrap().center();
        click(&mut app, &ctx, &mut time, start);
        assert!(matches!(app.video.phase, Phase::Countdown(_)));
        for _ in 0..3 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let stop = app.video.stop_button.unwrap().center();
        click(&mut app, &ctx, &mut time, stop);
        assert!(!app.video.active());
        assert!(app.video.session.is_none());
        for (format, active, paused) in [
            (Format::Mp4, false, false),
            (Format::Gif, false, false),
            (Format::Mp4, true, false),
            (Format::Mp4, true, true),
        ] {
            app.settings.recording.format = format;
            app.video.phase = if active {
                Phase::Recording
            } else {
                Phase::Idle
            };
            app.video.paused = paused;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let panel = app.palette_rect.unwrap();
            let relative = |rect: Option<Rect>| {
                rect.map(|rect| {
                    let point = rect.center() - panel.min;
                    [point.x, point.y]
                })
            };
            println!(
                "VIDEO_LAYOUT {}",
                serde_json::json!({"format":format,"active":active,"paused":paused,"start":relative(app.video.start_button),"stop":relative(app.video.stop_button),"pause":relative(app.video.pause_button),"pen":relative(app.pen_button),"text":relative(app.text_button),"step":relative(app.step_button),"pointer":relative(app.pointer_button),"clear":relative(app.clear_button.map(|button|button.0))})
            );
        }
    }

    #[test]
    fn recording_preparation_uses_physical_crop_and_hides_the_frozen_frame() {
        let (ctx, mut app) = ocr_app();
        app.video.mode = true;
        app.select_tool(Tool::Move);
        let mut time = 0.0;
        frame(&mut app, &ctx, &mut time, Vec::new());
        app.capture_origin = Vec2::new(-1920.0, -100.0);
        let region = app.video_region(ctx.content_rect()).unwrap();
        assert_eq!(
            region,
            recording::Region {
                x: -1620,
                y: 100,
                width: 500,
                height: 250
            }
        );
        app.video.phase = Phase::Countdown(Instant::now());
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert!(matches!(app.video.phase, Phase::Preparing(_)));
        assert!(
            app.video.session.is_none(),
            "Do not capture before the transparent frame is presented"
        );
        assert!(app.mouse_passthrough && !app.escape_enabled);
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == app.background.id())));
        app.stop_video(&ctx);
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(
            app.mouse_passthrough,
            "Stopping keeps the camera's pointer available"
        );
    }
}
