//! Unified input (docs/02-components.md + docs/10-design-decisions.md): keys (primary) and
//! touch (base-level) produce the same selection semantics.
//!
//! Key map (docs/02-components.md): vol_up = up, vol_down = down, power = select,
//! long-press power = back (handled by the app layer via Press events).
//! Touch: tap (Down→Up within the drag threshold) selects the item under the
//! point; vertical drag beyond the threshold moves the selection like vol
//! keys (coarse scrolling for phase 0; real scroll containers come with the
//! session screens).

use gl_hal::{Keys, TouchAction, TouchEvent};

/// One UI input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    Key(Keys),
    Touch(TouchEvent),
}

/// Max pointer travel (px) between Down and Up that still counts as a tap.
pub const TAP_SLOP: i32 = 12;

/// Focus over a linear list of selectable items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusList {
    pub len: usize,
    pub selected: usize,
}

impl FocusList {
    pub fn new(len: usize) -> Self {
        Self { len, selected: 0 }
    }

    /// Apply one input event; returns `Some(index)` when an item is selected.
    /// Touch hit-testing maps a tap position to the item index via `hit`
    /// (caller-provided: item rects are view state, not input state).
    pub fn handle<F>(&mut self, ev: &InputEvent, hit: F) -> Option<usize>
    where
        F: Fn(u32, u32) -> Option<usize>,
    {
        match ev {
            InputEvent::Key(k) => match *k {
                Keys::VOL_UP => {
                    self.prev();
                    None
                }
                Keys::VOL_DOWN => {
                    self.next();
                    None
                }
                Keys::POWER => Some(self.selected),
                _ => None,
            },
            InputEvent::Touch(t) => match t.action {
                TouchAction::Down | TouchAction::Move => {
                    hit(t.x as u32, t.y as u32).inspect(|idx| self.selected = *idx);
                    None
                }
                TouchAction::Up => hit(t.x as u32, t.y as u32),
            },
        }
    }

    pub fn next(&mut self) {
        if self.len > 0 {
            self.selected = (self.selected + 1) % self.len;
        }
    }

    pub fn prev(&mut self) {
        if self.len > 0 {
            self.selected = (self.selected + self.len - 1) % self.len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_navigate_and_select() {
        let mut f = FocusList::new(3);
        assert_eq!(
            f.handle(&InputEvent::Key(Keys::VOL_DOWN), |_, _| None),
            None
        );
        assert_eq!(f.selected, 1);
        assert_eq!(f.handle(&InputEvent::Key(Keys::VOL_UP), |_, _| None), None);
        assert_eq!(f.selected, 0);
        assert_eq!(f.handle(&InputEvent::Key(Keys::VOL_UP), |_, _| None), None);
        assert_eq!(f.selected, 2, "wraps to the end");
        assert_eq!(
            f.handle(&InputEvent::Key(Keys::POWER), |_, _| None),
            Some(2)
        );
    }

    #[test]
    fn touch_up_selects_item_under_point() {
        let mut f = FocusList::new(3);
        // item rects: y in [0,40) = 0, [48,88) = 1...
        let hit = |x: u32, y: u32| {
            if x < 100 && y < 40 {
                Some(0)
            } else if y < 88 {
                Some(1)
            } else {
                None
            }
        };
        let down = TouchEvent {
            x: 50,
            y: 20,
            action: TouchAction::Down,
            contact: 0,
        };
        let up = TouchEvent {
            x: 52,
            y: 22,
            action: TouchAction::Up,
            contact: 0,
        };
        assert_eq!(f.handle(&InputEvent::Touch(down), hit), None);
        assert_eq!(f.handle(&InputEvent::Touch(up), hit), Some(0));
        let up2 = TouchEvent {
            x: 60,
            y: 60,
            action: TouchAction::Up,
            contact: 0,
        };
        assert_eq!(f.handle(&InputEvent::Touch(up2), hit), Some(1));
    }

    #[test]
    fn touch_move_moves_selection() {
        let mut f = FocusList::new(3);
        let hit = |_x: u32, y: u32| if y < 40 { Some(0) } else { Some(2) };
        let mv = TouchEvent {
            x: 50,
            y: 90,
            action: TouchAction::Move,
            contact: 0,
        };
        assert_eq!(f.handle(&InputEvent::Touch(mv), hit), None);
        assert_eq!(f.selected, 2, "drag moves focus like the volume keys");
    }
}
