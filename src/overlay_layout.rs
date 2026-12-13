use eframe::egui::{CursorIcon, Pos2, Rect, Vec2};

pub fn palette_screen(
    selection: Rect,
    screen: Rect,
    monitors: &[Rect],
    preferred: Option<Pos2>,
) -> Rect {
    let target = preferred.unwrap_or(selection.max);
    let mut best = screen;
    let mut best_area = -1.0;
    let mut best_distance = f32::INFINITY;
    for monitor in monitors
        .iter()
        .map(|monitor| monitor.intersect(screen))
        .filter(Rect::is_positive)
    {
        let intersection = monitor.intersect(selection);
        let area = if preferred.is_some() || !intersection.is_positive() {
            0.0
        } else {
            intersection.area()
        };
        let distance = monitor.distance_sq_to_pos(target);
        if area > best_area || (area == best_area && distance < best_distance) {
            best = monitor;
            best_area = area;
            best_distance = distance;
        }
    }
    best
}

pub fn palette_placement(
    selection: Rect,
    screen: Rect,
    monitors: &[Rect],
    size: Vec2,
    preferred: Option<Pos2>,
    editor: Option<Rect>,
) -> (Pos2, Rect) {
    let bounds = palette_screen(selection, screen, monitors, preferred);
    let initial = palette_position(selection, bounds, size, preferred, editor);
    if preferred.is_some() || !Rect::from_min_size(initial, size).intersects(selection.expand(5.0))
    {
        return (initial, bounds);
    }
    let mut best = None;
    for monitor in monitors
        .iter()
        .map(|monitor| monitor.intersect(screen))
        .filter(Rect::is_positive)
    {
        if monitor.width() < size.x + 8.0 || monitor.height() < size.y + 8.0 {
            continue;
        }
        let position = palette_position(selection, monitor, size, None, editor);
        let rect = Rect::from_min_size(position, size);
        if rect.intersects(selection.expand(5.0))
            || editor.is_some_and(|editor| rect.intersects(editor.expand(5.0)))
        {
            continue;
        }
        let distance = rect.distance_sq_to_pos(selection.max);
        if best.is_none_or(|(_, _, old_distance)| distance < old_distance) {
            best = Some((position, monitor, distance));
        }
    }
    best.map_or((initial, bounds), |(position, monitor, _)| {
        (position, monitor)
    })
}

pub fn fit_popup(position: Pos2, size: Vec2, screen: Rect) -> Pos2 {
    Pos2::new(
        position.x.clamp(
            screen.left() + 4.0,
            (screen.right() - size.x - 4.0).max(screen.left() + 4.0),
        ),
        position.y.clamp(
            screen.top() + 4.0,
            (screen.bottom() - size.y - 4.0).max(screen.top() + 4.0),
        ),
    )
}

/// Place the entire palette outside the crop when possible. A position chosen
/// by dragging stays put as sections expand, subject only to screen bounds.
pub fn palette_position(
    selection: Rect,
    screen: Rect,
    size: Vec2,
    preferred: Option<Pos2>,
    editor: Option<Rect>,
) -> Pos2 {
    if let Some(position) = preferred.filter(|p| p.x.is_finite() && p.y.is_finite()) {
        return fit_popup(position, size, screen);
    }
    let gap = 6.0;
    for position in [
        Pos2::new(selection.right() - size.x, selection.bottom() + gap),
        Pos2::new(selection.right() - size.x, selection.top() - size.y - gap),
        Pos2::new(selection.right() + gap, selection.bottom() - size.y),
        Pos2::new(selection.left() - size.x - gap, selection.bottom() - size.y),
    ] {
        let position = fit_popup(position, size, screen);
        let rect = Rect::from_min_size(position, size);
        if !rect.intersects(selection.expand(gap - 0.1))
            && !editor.is_some_and(|editor| rect.intersects(editor.expand(gap)))
        {
            return position;
        }
    }
    let fallback = fit_popup(selection.max - size - Vec2::splat(gap), size, screen);
    for position in [
        fallback,
        Pos2::new(selection.left() + gap, selection.bottom() - size.y - gap),
        Pos2::new(selection.right() - size.x - gap, selection.top() + gap),
        selection.min + Vec2::splat(gap),
    ] {
        let position = fit_popup(position, size, screen);
        if !editor.is_some_and(|editor| {
            Rect::from_min_size(position, size).intersects(editor.expand(gap))
        }) {
            return position;
        }
    }
    fallback
}

pub fn handles(rect: Rect) -> [Pos2; 8] {
    [
        rect.left_top(),
        rect.center_top(),
        rect.right_top(),
        rect.right_center(),
        rect.right_bottom(),
        rect.center_bottom(),
        rect.left_bottom(),
        rect.left_center(),
    ]
}

pub fn size_label_position(selection: Rect, size: Vec2, screen: Rect) -> Pos2 {
    let above = Pos2::new(selection.left(), selection.top() - size.y - 4.0);
    if screen.contains_rect(Rect::from_min_size(above, size)) {
        return above;
    }
    let x = if selection.left() + size.x + 4.0 <= screen.right() {
        selection.left() + 4.0
    } else {
        selection.right() - size.x - 4.0
    };
    let y = if selection.top() + size.y + 4.0 <= screen.bottom() {
        selection.top() + 4.0
    } else {
        selection.bottom() - size.y - 4.0
    };
    Pos2::new(x, y)
}

pub fn size_label_placement(
    selection: Rect,
    size: Vec2,
    screen: Rect,
    avoid: &[Rect],
) -> Option<Pos2> {
    let preferred = size_label_position(selection, size, screen);
    let clear = |position: Pos2| {
        let rect = Rect::from_min_size(position, size);
        screen.contains_rect(rect)
            && avoid
                .iter()
                .all(|other| !rect.intersects(other.expand(4.0)))
    };
    if clear(preferred) {
        return Some(preferred);
    }
    // A collision sends the label straight inside the crop. Do not search for
    // another outside position alongside the toolbar.
    let inside = selection.intersect(screen).shrink(4.0);
    if inside.width() < size.x || inside.height() < size.y {
        return None;
    }
    let mut xs = vec![inside.left(), inside.right() - size.x];
    let mut ys = vec![inside.top(), inside.bottom() - size.y];
    for other in avoid {
        xs.extend([other.left() - size.x - 5.0, other.right() + 5.0]);
        ys.extend([other.top() - size.y - 5.0, other.bottom() + 5.0]);
    }
    xs.into_iter()
        .flat_map(|x| ys.iter().map(move |&y| Pos2::new(x, y)))
        .filter(|&position| {
            clear(position) && inside.contains_rect(Rect::from_min_size(position, size))
        })
        .min_by(|a, b| {
            a.distance_sq(inside.min)
                .total_cmp(&b.distance_sq(inside.min))
        })
}

pub fn resize_handle_at(rect: Rect, point: Pos2) -> Option<usize> {
    const TOLERANCE: f32 = 6.0;
    if !rect.expand(TOLERANCE).contains(point) {
        return None;
    }
    let positions = handles(rect);
    // Corners take priority where their grab area overlaps a side.
    if let Some(corner) = [0, 2, 4, 6]
        .into_iter()
        .filter(|&index| {
            let distance = positions[index] - point;
            distance.x.abs() <= TOLERANCE && distance.y.abs() <= TOLERANCE
        })
        .min_by(|&a, &b| {
            positions[a]
                .distance_sq(point)
                .total_cmp(&positions[b].distance_sq(point))
        })
    {
        return Some(corner);
    }
    [
        (1, (point.y - rect.top()).abs()),
        (3, (point.x - rect.right()).abs()),
        (5, (point.y - rect.bottom()).abs()),
        (7, (point.x - rect.left()).abs()),
    ]
    .into_iter()
    .filter(|(_, distance)| *distance <= TOLERANCE)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(index, _)| index)
}

pub fn resize_cursor(handle: usize) -> CursorIcon {
    match handle {
        0 | 4 => CursorIcon::ResizeNwSe,
        2 | 6 => CursorIcon::ResizeNeSw,
        1 | 5 => CursorIcon::ResizeVertical,
        3 | 7 => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::Default,
    }
}

pub fn resize_drag_cursor(rect: Rect, handle: usize, delta: Vec2, screen: Rect) -> CursorIcon {
    if !matches!(handle, 0 | 2 | 4 | 6) {
        return resize_cursor(handle);
    }
    let positions = handles(rect);
    let moving = (positions[handle] + delta).clamp(screen.min, screen.max);
    let fixed = positions[(handle + 4) % 8];
    if (moving.x - fixed.x) * (moving.y - fixed.y) >= 0.0 {
        CursorIcon::ResizeNwSe
    } else {
        CursorIcon::ResizeNeSw
    }
}

pub fn resize(rect: Rect, handle: usize, delta: Vec2, screen: Rect) -> Rect {
    let mut a = rect.min;
    let mut b = rect.max;
    if matches!(handle, 0 | 6 | 7) {
        a.x += delta.x;
    }
    if matches!(handle, 0..=2) {
        a.y += delta.y;
    }
    if matches!(handle, 2..=4) {
        b.x += delta.x;
    }
    if matches!(handle, 4..=6) {
        b.y += delta.y;
    }
    Rect::from_two_pos(
        a.clamp(screen.min, screen.max),
        b.clamp(screen.min, screen.max),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_label_collision_jumps_inside_the_crop_instead_of_sliding_outside() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0));
        let crop = Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(500.0, 250.0));
        let size = Vec2::new(90.0, 26.0);
        assert_eq!(
            size_label_placement(crop, size, screen, &[]),
            Some(Pos2::new(300.0, 170.0))
        );
        let obstacle = Rect::from_min_max(Pos2::new(290.0, 160.0), Pos2::new(500.0, 199.0));
        assert_eq!(
            size_label_placement(crop, size, screen, &[obstacle]),
            Some(Pos2::new(304.0, 204.0))
        );
        let tiny = Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::splat(10.0));
        assert!(size_label_placement(tiny, size, screen, &[obstacle]).is_none());
    }
    #[test]
    fn size_label_avoids_the_entire_palette_and_text_editor_on_each_monitor() {
        for origin in [Pos2::ZERO, Pos2::new(-1200.0, -200.0)] {
            let screen = Rect::from_min_size(origin, Vec2::new(1040.0, 620.0));
            for crop in [
                screen,
                Rect::from_min_size(origin + Vec2::new(300.0, 200.0), Vec2::new(500.0, 250.0)),
            ] {
                let size = Vec2::new(90.0, 26.0);
                let previous = size_label_position(crop, size, screen);
                let palette =
                    Rect::from_min_size(previous, Vec2::new(288.0, 330.0)).intersect(screen);
                let editor =
                    Rect::from_min_size(origin + Vec2::new(100.0, 30.0), Vec2::new(250.0, 100.0));
                let position =
                    size_label_placement(crop, size, screen, &[palette, editor]).unwrap();
                let rect = Rect::from_min_size(position, size);
                assert!(screen.contains_rect(rect));
                assert!(
                    !rect.intersects(palette.expand(4.0)) && !rect.intersects(editor.expand(4.0))
                );
            }
            assert!(
                size_label_placement(screen, Vec2::new(90.0, 26.0), screen, &[screen]).is_none()
            );
        }
    }
    #[test]
    fn fixes_size_label_jumps_inside_instead_of_sliding_against_the_screen_edge() {
        let screen = Rect::from_min_max(Pos2::new(-1200.0, -200.0), Pos2::new(0.0, 500.0));
        let size = Vec2::new(80.0, 18.0);
        let outside = Rect::from_min_size(Pos2::new(-1000.0, -177.0), Vec2::new(300.0, 200.0));
        assert_eq!(
            size_label_position(outside, size, screen),
            Pos2::new(-1000.0, -199.0)
        );
        let inside = outside.translate(Vec2::new(0.0, -2.0));
        let position = size_label_position(inside, size, screen);
        assert_eq!(position, Pos2::new(-996.0, -175.0));
        assert!(inside.contains_rect(Rect::from_min_size(position, size)));
        for selection in [
            screen,
            Rect::from_min_size(Pos2::new(-2.0, 498.0), Vec2::splat(2.0)),
        ] {
            assert!(screen.contains_rect(Rect::from_min_size(
                size_label_position(selection, size, screen),
                size
            )));
        }
    }
    #[test]
    fn monitor_placement_uses_visible_displays_and_adjacent_space() {
        let screen = Rect::from_min_max(Pos2::new(-1200.0, -200.0), Pos2::new(2400.0, 900.0));
        let monitors = [
            Rect::from_min_max(Pos2::new(-1200.0, 0.0), Pos2::new(0.0, 700.0)),
            Rect::from_min_max(Pos2::new(0.0, -200.0), Pos2::new(1200.0, 800.0)),
            Rect::from_min_max(Pos2::new(1200.0, 100.0), Pos2::new(2400.0, 900.0)),
        ];
        for monitor in monitors {
            let selection = Rect::from_center_size(monitor.center(), Vec2::new(600.0, 300.0));
            let size = Vec2::new(288.0, 90.0);
            let (position, bounds) =
                palette_placement(selection, screen, &monitors, size, None, None);
            let panel = Rect::from_min_size(position, size);
            assert_eq!(bounds, monitor);
            assert!(monitor.contains_rect(panel));
            assert!(!panel.intersects(selection));
        }
        let size = Vec2::new(288.0, 90.0);
        let (position, bounds) =
            palette_placement(monitors[1], screen, &monitors, size, None, None);
        assert!(!Rect::from_min_size(position, size).intersects(monitors[1]));
        assert!(bounds.contains_rect(Rect::from_min_size(position, size)));
        let (_, manual_bounds) = palette_placement(
            monitors[2],
            screen,
            &monitors,
            size,
            Some(Pos2::new(-1000.0, 60.0)),
            None,
        );
        assert_eq!(manual_bounds, monitors[0]);
    }

    #[test]
    fn the_whole_palette_prefers_space_outside_the_crop_and_stays_on_screen() {
        for screen in [
            Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 240.0)),
            Rect::from_min_size(Pos2::new(-1280.0, 0.0), Vec2::new(1280.0, 720.0)),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0 / 1.75, 1080.0 / 1.75)),
        ] {
            for height in [54.0, 90.0, 188.0] {
                let size = Vec2::new(288.0, height);
                for selection in [
                    screen,
                    Rect::from_center_size(screen.center(), Vec2::new(100.0, 30.0)),
                ] {
                    let position = palette_position(selection, screen, size, None, None);
                    assert!(screen.contains_rect(Rect::from_min_size(position, size)));
                }
            }
        }
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1040.0, 620.0));
        let selection = Rect::from_min_max(Pos2::new(300.0, 100.0), Pos2::new(800.0, 350.0));
        for height in [54.0, 90.0, 188.0, 250.0] {
            let size = Vec2::new(288.0, height);
            let rect =
                Rect::from_min_size(palette_position(selection, screen, size, None, None), size);
            assert!(!rect.intersects(selection.expand(5.0)), "{rect:?}");
        }
    }

    #[test]
    fn a_dragged_palette_keeps_its_anchor_and_clamps_expansion_to_the_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let anchor = Pos2::new(30.0, 40.0);
        for size in [Vec2::new(288.0, 54.0), Vec2::new(288.0, 250.0)] {
            assert_eq!(
                palette_position(screen, screen, size, Some(anchor), None),
                anchor
            );
            let position =
                palette_position(screen, screen, size, Some(Pos2::new(5000.0, -1000.0)), None);
            assert!(screen.contains_rect(Rect::from_min_size(position, size)));
        }
    }
    #[test]
    fn resize_can_cross_the_opposite_corner_and_clamps_to_the_desktop() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let selection = Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(400.0, 300.0));
        let resized = resize(selection, 0, Vec2::new(900.0, 900.0), screen);
        assert_eq!(
            resized,
            Rect::from_min_max(Pos2::new(400.0, 300.0), screen.max)
        );
    }
}
