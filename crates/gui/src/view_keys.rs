//! The keys that turn a view and take it back to where it opened, by their places on the
//! keyboard.

use eframe::egui::{Event, Key};

/// What a key asks of the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Q: turn the view left.
    TurnLeft,
    /// E: turn the view right.
    TurnRight,
    /// Home: go back to where the view opened.
    Home,
}

/// The presses among a frame's events. A held key counts once, and none counts with Ctrl or Alt.
pub fn presses(events: &[Event]) -> Vec<Press> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                modifiers,
            } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
                match physical_key.unwrap_or(*key) {
                    Key::Q => Some(Press::TurnLeft),
                    Key::E => Some(Press::TurnRight),
                    Key::Home => Some(Press::Home),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use eframe::egui::Modifiers;

    use super::*;

    fn event(key: Key, physical_key: Option<Key>, repeat: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn keys_count_by_their_places() {
        let none = Modifiers::NONE;
        let events = [
            event(Key::Q, None, false, none),
            // The place of Q types A on some keyboards, and the other way round.
            event(Key::A, Some(Key::Q), false, none),
            event(Key::Q, Some(Key::A), false, none),
            event(Key::E, None, false, none),
            event(Key::Home, None, false, none),
            event(Key::E, None, true, none),
            event(Key::Q, None, false, Modifiers::CTRL),
        ];
        use Press::*;
        assert_eq!(presses(&events), [TurnLeft, TurnLeft, TurnRight, Home]);
    }
}
