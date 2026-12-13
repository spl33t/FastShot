use super::*;

pub(super) struct State {
    pub busy: bool,
    pub button: Option<(Rect, bool)>,
    sender: mpsc::Sender<Result<String, String>>,
    receiver: mpsc::Receiver<Result<String, String>>,
    prepare: fn(&RgbaImage) -> anyhow::Result<String>,
}

impl Default for State {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            busy: false,
            button: None,
            sender,
            receiver,
            #[cfg(not(test))]
            prepare: crate::image_search::prepare,
            #[cfg(test)]
            prepare: |_| anyhow::bail!("Use a fake uploader in windowless UI tests"),
        }
    }
}

impl ScreenText {
    pub(super) fn image_search_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        screen: Rect,
    ) {
        let enabled = !self.image_search.busy && (!self.video.active() || self.video.editing());
        let button = ui
            .add_enabled_ui(enabled, |ui| {
                icon_button(
                    ui,
                    Icon::ImageSearch,
                    self.image_search.busy,
                    "Поиск по картинке в Google Lens — отправить текущую область с пометками",
                )
            })
            .inner;
        let button = button.disabled_hint(if self.image_search.busy {
            "Открываем Google Lens…"
        } else {
            "Дождитесь начала или завершения записи"
        });
        self.image_search.button = Some((button.rect, button.enabled()));
        if button.clicked() {
            self.start_image_search(ctx, screen);
        }
    }

    fn start_image_search(&mut self, ctx: &egui::Context, screen: Rect) {
        if self.image_search.busy {
            return;
        }
        let Some(image) = self.output_for_action(ctx, screen) else {
            return;
        };
        self.image_search.busy = true;
        let sender = self.image_search.sender.clone();
        let prepare = self.image_search.prepare;
        let context = ctx.clone();
        if let Err(error) = thread::Builder::new()
            .name("google-image-search".into())
            .spawn(move || {
                let result = prepare(&image).map_err(|error| format!("{error:#}"));
                let _ = sender.send(result);
                context.request_repaint();
            })
        {
            self.image_search.busy = false;
            self.error = Some(format!("Не удалось начать поиск по картинке: {error}"));
        }
        ctx.request_repaint();
    }

    pub(super) fn poll_image_search(&mut self, ctx: &egui::Context) {
        if let Ok(result) = self.image_search.receiver.try_recv() {
            self.image_search.busy = false;
            match result {
                Ok(url) => {
                    if self.live || self.video.transparent() {
                        self.select_tool(Tool::Pointer);
                    } else {
                        self.finish_next_frame = true;
                    }
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                Err(error) => {
                    self.error = Some(format!("Не удалось выполнить поиск по картинке: {error}"))
                }
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{click, frame, frame_output, ocr_app};

    fn uploaded(image: &RgbaImage) -> anyhow::Result<String> {
        let point = if image.width() == 500 {
            assert_eq!(image.height(), 250);
            [100, 50]
        } else {
            assert_eq!(image.dimensions(), (1040, 620));
            [400, 250]
        };
        assert_eq!(image.get_pixel(point[0], point[1]).0, [244, 37, 48, 255]);
        Ok("file:///C:/FastShot-Lens-synthetic.html".into())
    }

    fn with_annotation() -> (egui::Context, ScreenText) {
        let (ctx, mut app) = ocr_app();
        app.select_tool(Tool::Move);
        app.document.marks.push(Mark {
            kind: MarkKind::Line,
            points: vec![[350.0, 250.0], [450.0, 250.0]],
            width: 3.0,
            color: [244, 37, 48, 255],
        });
        app.image_search.prepare = uploaded;
        (ctx, app)
    }

    #[test]
    fn image_search_is_after_the_camera_and_a_busy_request_disables_only_its_button() {
        let (ctx, mut app) = with_annotation();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let camera = app.video.button.unwrap();
        let (search, enabled) = app.image_search.button.unwrap();
        assert!(enabled && search.left() > camera.right());
        assert!((search.center().y - camera.center().y).abs() < 1.0);
        app.image_search.busy = true;
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(!app.image_search.button.unwrap().1);
        assert_eq!(app.image_search.button.unwrap().0, search);
        frame(
            &mut app,
            &ctx,
            &mut time,
            vec![egui::Event::PointerMoved(search.center())],
        );
        let output = frame_output(&mut app, &ctx, &mut time, Vec::new());
        assert_ne!(output.platform_output.cursor_icon, egui::CursorIcon::Grab);
        click(&mut app, &ctx, &mut time, search.center());
        assert!(app.image_search.busy && !app.finish_next_frame);
        let pen = app.pen_button.unwrap().center();
        click(&mut app, &ctx, &mut time, pen);
        assert!(app.tool == Tool::Pen);
    }

    #[test]
    fn search_uploads_the_exported_annotations_and_opens_one_result_without_stopping_live_modes() {
        for (detach, camera, recording) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, true, true),
            (true, true, true),
        ] {
            let (ctx, mut app) = with_annotation();
            app.live = detach;
            app.video.mode = camera;
            if recording {
                app.video.phase = video_ui::Phase::Recording;
            }
            let original = app.document.snapshot();
            let crop = app.selection;
            let mut time = 0.0;
            for _ in 0..4 {
                frame(&mut app, &ctx, &mut time, Vec::new());
            }
            let button = app.image_search.button.unwrap().0.center();
            click(&mut app, &ctx, &mut time, button);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            let mut commands = Vec::new();
            while app.image_search.busy {
                assert!(std::time::Instant::now() < deadline);
                commands.extend(
                    frame_output(&mut app, &ctx, &mut time, Vec::new())
                        .platform_output
                        .commands,
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(app.error.is_none(), "{:?}", app.error);
            assert_eq!(commands.iter().filter(|command| matches!(command, egui::OutputCommand::OpenUrl(url) if url.url == "file:///C:/FastShot-Lens-synthetic.html")).count(), 1);
            assert!(commands.iter().all(|command| !matches!(
                command,
                egui::OutputCommand::CopyImage(_) | egui::OutputCommand::CopyText(_)
            )));
            assert!(app.document.snapshot() == original);
            assert_eq!(app.selection, crop);
            assert_eq!(app.live, detach);
            assert_eq!(app.video.mode, camera);
            assert_eq!(app.video.active(), recording);
            assert_eq!(app.finish_next_frame, !detach && !camera);
            if detach || camera {
                assert!(app.tool == Tool::Pointer && app.mouse_passthrough);
            }
        }
    }

    #[test]
    fn upload_failure_keeps_the_crop_and_annotations_and_allows_retry() {
        let (ctx, mut app) = with_annotation();
        app.image_search.prepare = |_| anyhow::bail!("Offline");
        let crop = app.selection;
        let original = app.document.snapshot();
        let mut time = 0.0;
        for _ in 0..4 {
            frame(&mut app, &ctx, &mut time, Vec::new());
        }
        let button = app.image_search.button.unwrap().0.center();
        click(&mut app, &ctx, &mut time, button);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.image_search.busy {
            assert!(std::time::Instant::now() < deadline);
            frame(&mut app, &ctx, &mut time, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            app.error
                .as_ref()
                .is_some_and(|error| error.contains("Offline"))
        );
        assert!(!app.finish_next_frame && app.document.snapshot() == original);
        assert_eq!(app.selection, crop);
        app.error = None;
        frame(&mut app, &ctx, &mut time, Vec::new());
        assert!(app.image_search.button.unwrap().1);
    }
}
