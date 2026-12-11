use crate::ocr;
use eframe::egui::{Pos2, Rect, Vec2};
use std::ops::RangeInclusive;

pub struct Word {
    pub text: String,
    pub bounds: Rect,
    line: usize,
    separator: String,
}

#[derive(Default)]
pub struct TextSelection {
    pub words: Vec<Word>,
    anchor: Option<usize>,
    focus: Option<usize>,
}

impl TextSelection {
    pub fn new(recognition: &ocr::Recognition, origin: Pos2) -> Self {
        let mut words = Vec::new();
        for (line, result) in recognition.lines.iter().enumerate() {
            let mut offset = 0;
            for word in &result.words {
                let separator = if let Some(position) = result.text[offset..].find(&word.text) {
                    let start = offset + position;
                    let separator = result.text[offset..start].to_owned();
                    offset = start + word.text.len();
                    separator
                } else {
                    " ".into()
                };
                let [x, y, width, height] = word.bounds;
                if width > 0.0 && height > 0.0 && !word.text.is_empty() {
                    words.push(Word {
                        text: word.text.clone(),
                        bounds: Rect::from_min_size(
                            origin + Vec2::new(x, y),
                            Vec2::new(width, height),
                        ),
                        line,
                        separator,
                    });
                }
            }
        }
        Self {
            words,
            ..Default::default()
        }
    }

    pub fn range(&self) -> Option<RangeInclusive<usize>> {
        let (a, b) = (self.anchor?, self.focus?);
        Some(a.min(b)..=a.max(b))
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
    }

    pub fn select(&mut self, index: usize, extend: bool) {
        if index >= self.words.len() {
            return;
        }
        if !extend || self.anchor.is_none() {
            self.anchor = Some(index);
        }
        self.focus = Some(index);
    }

    pub fn select_all(&mut self) {
        if !self.words.is_empty() {
            self.anchor = Some(0);
            self.focus = Some(self.words.len() - 1);
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let range = self.range()?;
        let mut text = String::new();
        let mut previous_line = None;
        for word in &self.words[range] {
            if let Some(line) = previous_line {
                if line == word.line {
                    text.push_str(&word.separator);
                } else {
                    text.push('\n');
                }
            }
            text.push_str(&word.text);
            previous_line = Some(word.line);
        }
        Some(text)
    }

    pub fn word_at(&self, point: Pos2) -> Option<usize> {
        self.words
            .iter()
            .enumerate()
            .filter(|(_, word)| word.bounds.expand(2.0).contains(point))
            .min_by(|(_, a), (_, b)| {
                a.bounds
                    .distance_sq_to_pos(point)
                    .total_cmp(&b.bounds.distance_sq_to_pos(point))
                    .then_with(|| {
                        (a.bounds.center().y - point.y)
                            .abs()
                            .total_cmp(&(b.bounds.center().y - point.y).abs())
                    })
                    .then_with(|| {
                        (a.bounds.center().x - point.x)
                            .abs()
                            .total_cmp(&(b.bounds.center().x - point.x).abs())
                    })
            })
            .map(|(index, _)| index)
    }

    pub fn nearest_word(&self, point: Pos2) -> Option<usize> {
        // A word hit is more precise than a line's union: a tall glyph or an
        // OCR box elsewhere on the preceding line can overlap this line in y.
        if let Some(word) = self.word_at(point) {
            return Some(word);
        }
        // Outside words, prefer the nearest row before horizontal distance.
        // A pointer in the margin should reach this row's first/last word.
        let mut rows: Vec<(usize, Rect)> = Vec::new();
        for word in &self.words {
            if let Some((line, bounds)) = rows.last_mut()
                && *line == word.line
            {
                *bounds = bounds.union(word.bounds);
            } else {
                rows.push((word.line, word.bounds));
            }
        }
        let line = rows
            .iter()
            .min_by(|(_, a), (_, b)| {
                let distance =
                    |bounds: Rect| (point.y - point.y.clamp(bounds.top(), bounds.bottom())).abs();
                distance(*a).total_cmp(&distance(*b)).then_with(|| {
                    (a.center().y - point.y)
                        .abs()
                        .total_cmp(&(b.center().y - point.y).abs())
                })
            })?
            .0;
        self.words
            .iter()
            .enumerate()
            .filter(|(_, word)| word.line == line)
            .min_by(|(_, a), (_, b)| {
                let distance =
                    |bounds: Rect| (point.x - point.x.clamp(bounds.left(), bounds.right())).abs();
                let a = distance(a.bounds);
                let b = distance(b.bounds);
                a.total_cmp(&b)
            })
            .map(|(index, _)| index)
    }

    pub fn highlights(&self) -> Vec<Rect> {
        let Some(range) = self.range() else {
            return Vec::new();
        };
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        for word in &self.words[range] {
            if let Some((line, bounds)) = rects.last_mut()
                && *line == word.line
            {
                *bounds = bounds.union(word.bounds);
            } else {
                rects.push((word.line, word.bounds));
            }
        }
        rects.into_iter().map(|(_, bounds)| bounds).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TextSelection {
        let line = |text: &[&str], y| ocr::Line {
            text: text.join(" "),
            words: text
                .iter()
                .enumerate()
                .map(|(i, text)| ocr::Word {
                    text: (*text).into(),
                    bounds: [i as f32 * 60.0, y, 50.0, 15.0],
                })
                .collect(),
        };
        TextSelection::new(
            &ocr::Recognition {
                lines: vec![
                    line(&["Первый", "текст,"], 0.0),
                    line(&["second", "line!"], 30.0),
                ],
            },
            Pos2::new(100.0, 50.0),
        )
    }

    #[test]
    fn selection_in_either_direction_preserves_unicode_punctuation_and_line_breaks() {
        for (start, end) in [(0, 3), (3, 0)] {
            let mut selection = sample();
            selection.select(start, false);
            selection.select(end, true);
            assert_eq!(
                selection.selected_text().as_deref(),
                Some("Первый текст,\nsecond line!")
            );
            assert_eq!(selection.highlights().len(), 2);
            assert_eq!(selection.words[0].bounds.min, Pos2::new(100.0, 50.0));
        }
        let mut selection = sample();
        selection.select(1, false);
        selection.select(2, true);
        assert_eq!(selection.selected_text().as_deref(), Some("текст,\nsecond"));
        selection.clear();
        assert!(selection.selected_text().is_none());
        selection.select_all();
        assert_eq!(selection.range(), Some(0..=3));
    }

    #[test]
    fn dragging_through_margins_follows_the_nearest_row() {
        let mut selection = sample();
        assert_eq!(selection.word_at(Pos2::new(110.0, 55.0)), Some(0));
        assert_eq!(selection.word_at(Pos2::new(400.0, 55.0)), None);
        assert_eq!(selection.nearest_word(Pos2::new(400.0, 55.0)), Some(1));
        assert_eq!(selection.nearest_word(Pos2::new(10.0, 85.0)), Some(2));
        selection.words[0].bounds.max.y = 55.0;
        assert_eq!(
            selection.nearest_word(Pos2::new(110.0, 63.0)),
            Some(0),
            "Different glyph heights in the same row must not change horizontal selection"
        );
        let mut empty = TextSelection::default();
        empty.select_all();
        empty.select(0, false);
        assert!(empty.nearest_word(Pos2::ZERO).is_none());
        assert!(empty.range().is_none());
    }

    #[test]
    fn horizontal_drag_does_not_jump_to_a_tall_overlapping_row_above() {
        let recognition = ocr::Recognition {
            lines: vec![
                ocr::Line {
                    text: "Заголовок".into(),
                    words: vec![ocr::Word {
                        text: "Заголовок".into(),
                        bounds: [280.0, 0.0, 100.0, 70.0],
                    }],
                },
                ocr::Line {
                    text: "первая строка".into(),
                    words: vec![
                        ocr::Word {
                            text: "первая".into(),
                            bounds: [0.0, 40.0, 50.0, 12.0],
                        },
                        ocr::Word {
                            text: "строка".into(),
                            bounds: [65.0, 40.0, 55.0, 12.0],
                        },
                    ],
                },
            ],
        };
        let mut selection = TextSelection::new(&recognition, Pos2::new(100.0, 50.0));
        let first = selection.word_at(Pos2::new(110.0, 96.0)).unwrap();
        assert_eq!(first, 1);
        selection.select(first, false);
        let second = Pos2::new(175.0, 96.0);
        assert_eq!(selection.word_at(second), Some(2));
        assert_eq!(
            selection.nearest_word(second),
            Some(2),
            "The word under the pointer must win over the row above"
        );
        selection.select(selection.nearest_word(second).unwrap(), true);
        assert_eq!(selection.selected_text().as_deref(), Some("первая строка"));
        assert_eq!(selection.nearest_word(Pos2::new(155.0, 96.0)), Some(1));
        assert_eq!(selection.nearest_word(Pos2::new(500.0, 96.0)), Some(2));
    }

    #[test]
    fn clicking_a_long_word_is_not_stolen_by_the_short_word_above_its_edge() {
        let selection = TextSelection::new(
            &ocr::Recognition {
                lines: vec![
                    ocr::Line {
                        text: "a".into(),
                        words: vec![ocr::Word {
                            text: "a".into(),
                            bounds: [0.0, 0.0, 8.0, 12.0],
                        }],
                    },
                    ocr::Line {
                        text: "длинноеслово".into(),
                        words: vec![ocr::Word {
                            text: "длинноеслово".into(),
                            bounds: [0.0, 13.0, 120.0, 12.0],
                        }],
                    },
                ],
            },
            Pos2::ZERO,
        );
        assert_eq!(selection.word_at(Pos2::new(5.0, 13.5)), Some(1));
    }

    #[test]
    fn copying_preserves_recognized_spacing_including_languages_without_spaces() {
        for (source, expected) in [("one   two", "one   two"), ("onetwo", "onetwo")] {
            let mut selection = TextSelection::new(
                &ocr::Recognition {
                    lines: vec![ocr::Line {
                        text: source.into(),
                        words: vec![
                            ocr::Word {
                                text: "one".into(),
                                bounds: [0.0, 0.0, 20.0, 10.0],
                            },
                            ocr::Word {
                                text: "two".into(),
                                bounds: [25.0, 0.0, 20.0, 10.0],
                            },
                        ],
                    }],
                },
                Pos2::ZERO,
            );
            selection.select_all();
            assert_eq!(selection.selected_text().as_deref(), Some(expected));
            selection.select(1, false);
            assert_eq!(selection.selected_text().as_deref(), Some("two"));
        }
    }
}
