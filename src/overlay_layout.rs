use eframe::egui::{CursorIcon, Pos2, Rect, Vec2};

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

pub fn toolbar_positions(selection: Rect, screen: Rect, side: Vec2, actions: Vec2) -> (Pos2, Pos2) {
    let gap = 5.0;
    let side_x = if selection.right() + gap + side.x <= screen.right() {
        selection.right() + gap
    } else if selection.left() - gap - side.x >= screen.left() {
        selection.left() - gap - side.x
    } else {
        screen.right() - side.x - gap
    };
    let action_y = if selection.bottom() + gap + actions.y <= screen.bottom() {
        selection.bottom() + gap
    } else if selection.top() - gap - actions.y >= screen.top() {
        selection.top() - gap - actions.y
    } else {
        selection.bottom() - gap - actions.y
    };
    (
        fit_popup(Pos2::new(side_x, selection.bottom() - side.y), side, screen),
        fit_popup(
            Pos2::new(selection.right() - actions.x, action_y),
            actions,
            screen,
        ),
    )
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
    fn panels_stay_visible_for_a_selection_at_each_screen_corner() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let side = Vec2::new(29.0, 230.0);
        let actions = Vec2::new(180.0, 29.0);
        for origin in [
            Pos2::ZERO,
            Pos2::new(1800.0, 0.0),
            Pos2::new(0.0, 1000.0),
            Pos2::new(1800.0, 1000.0),
        ] {
            let selection = Rect::from_min_size(origin, Vec2::new(120.0, 80.0));
            let (a, b) = toolbar_positions(selection, screen, side, actions);
            assert!(screen.contains_rect(Rect::from_min_size(a, side)));
            assert!(screen.contains_rect(Rect::from_min_size(b, actions)));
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
