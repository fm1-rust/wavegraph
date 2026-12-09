use gpui::{Path, PathBuilder, Pixels, Point, point};

/// Connect the upper and lower peaks from left to right into one filled path.
pub(super) struct Envelope {
    path: PathBuilder,
    lower: Vec<Point<Pixels>>,
}

impl Envelope {
    pub(super) fn new() -> Self {
        Self {
            path: PathBuilder::fill(),
            lower: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, x: Pixels, top: Pixels, bottom: Pixels) {
        if self.lower.is_empty() {
            self.path.move_to(point(x, top));
        } else {
            self.path.line_to(point(x, top));
        }
        self.lower.push(point(x, bottom));
    }

    pub(super) fn finish(mut self) -> Option<Path> {
        if self.lower.len() < 2 {
            return None;
        }
        for point in self.lower.into_iter().rev() {
            self.path.line_to(point);
        }
        self.path.close();
        self.path.build().ok()
    }
}
