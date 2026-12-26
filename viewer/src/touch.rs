// Fingers on the picture: what one or two of them moving means for the camera.
// web.rs passes the browser's pointer events on; this only does the sums.

/// Fingers nearer to each other than this count as this far apart, so that two fingers
/// almost on one spot don't make the zoom jump.
const CLOSEST: f32 = 20.0;

#[derive(Debug, PartialEq)]
pub enum Gesture {
    /// One finger: turn the model by these pixels.
    Turn(f32, f32),
    /// Two fingers: slide by `slide`, and zoom by `k` (below 1 is closer) around `at`.
    Two { at: (f32, f32), slide: (f32, f32), k: f32 },
}

/// The fingers on the glass, in the order they came: the browser's number for each, and where.
#[derive(Default)]
pub struct Fingers(Vec<(i32, f32, f32)>);

impl Fingers {
    pub fn down(&mut self, id: i32, x: f32, y: f32) {
        self.0.retain(|f| f.0 != id);
        self.0.push((id, x, y));
    }

    /// A finger left. False if it was not one of these.
    pub fn up(&mut self, id: i32) -> bool {
        let before = self.0.len();
        self.0.retain(|f| f.0 != id);
        self.0.len() < before
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// A finger moved to (x, y). A third finger is followed, but does nothing.
    pub fn moved(&mut self, id: i32, x: f32, y: f32) -> Option<Gesture> {
        let i = self.0.iter().position(|f| f.0 == id)?;
        let before = self.pair();
        let (dx, dy) = (x - self.0[i].1, y - self.0[i].2);
        self.0[i] = (id, x, y);
        match (before, self.pair()) {
            (Some((was, apart)), Some((at, now))) if i < 2 => Some(Gesture::Two { at, slide: (at.0 - was.0, at.1 - was.1), k: apart / now }),
            (None, None) => Some(Gesture::Turn(dx, dy)),
            _ => None,
        }
    }

    /// The point between the first two fingers, and how far apart they are.
    fn pair(&self) -> Option<((f32, f32), f32)> {
        let [a, b, ..] = self.0[..] else { return None };
        Some((((a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0), (a.1 - b.1).hypot(a.2 - b.2).max(CLOSEST)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_finger_turns_and_two_slide_and_zoom() {
        let mut f = Fingers::default();
        f.down(7, 100.0, 100.0);
        assert_eq!(f.moved(7, 110.0, 95.0), Some(Gesture::Turn(10.0, -5.0)));
        f.down(8, 210.0, 95.0);
        // the second finger goes twice as far away: twice as close, around the point between
        assert_eq!(f.moved(8, 310.0, 95.0), Some(Gesture::Two { at: (210.0, 95.0), slide: (50.0, 0.0), k: 0.5 }));
        // a third finger changes nothing
        f.down(9, 0.0, 0.0);
        assert_eq!(f.moved(9, 50.0, 50.0), None);
        // the first two leave: the one that stays turns on from where it is, without a jump
        assert!(f.up(7) && f.up(8) && !f.up(8));
        assert_eq!((f.count(), f.moved(9, 51.0, 50.0)), (1, Some(Gesture::Turn(1.0, 0.0))));
        assert_eq!(f.moved(7, 0.0, 0.0), None, "a finger that is not there");
    }

    #[test]
    fn fingers_on_one_spot_do_not_make_the_zoom_jump() {
        let mut f = Fingers::default();
        f.down(1, 50.0, 50.0);
        f.down(2, 50.0, 50.0);
        let Some(Gesture::Two { k, .. }) = f.moved(2, 60.0, 50.0) else { panic!() };
        assert_eq!(k, 1.0);
    }
}
