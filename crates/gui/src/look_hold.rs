//! Holding the pointer while the camera is turned with it, so that the screen's edge is never
//! met. It is kept frame by frame: whatever stops asking for it lets the pointer go.

use eframe::egui::{self, CursorGrab, CursorIcon, Event, Id, Pos2, Vec2, ViewportCommand};

/// The pointer while it is held.
#[derive(Clone, Copy)]
struct Held {
    /// Where the drag began.
    origin: Pos2,
    /// The mouse's own movement has arrived during this hold.
    raw: bool,
    /// Asked for since the last sweep.
    kept: bool,
}

fn held_id() -> Id {
    Id::unique("look hold")
}

fn never_id() -> Id {
    Id::unique("look hold never")
}

fn held(ctx: &egui::Context) -> Option<Held> {
    ctx.data(|d| d.get_temp(held_id()))
}

/// The pointer is never to be touched in this window: a script drives it.
pub fn never(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(never_id(), true));
}

/// Called in every frame of a drag that turns the camera: holds the pointer once the press
/// can no longer be a click, and keeps it. True while it is held.
pub fn keep(ctx: &egui::Context) -> bool {
    let (focused, decided, origin) = ctx.input(|i| {
        let p = &i.pointer;
        (i.focused, p.is_decidedly_dragging(), p.press_origin())
    });
    if !focused || ctx.data(|d| d.get_temp::<bool>(never_id())).is_some() {
        return false;
    }
    let mut now = match (held(ctx), origin) {
        (Some(now), _) => now,
        (None, Some(origin)) if decided => {
            // Locked keeps the pointer in place. Where that is not supported, as on X11,
            // the request is refused and the confinement before it stays.
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::Confined));
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::Locked));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
            Held {
                origin,
                raw: false,
                kept: true,
            }
        }
        _ => return false,
    };
    now.kept = true;
    ctx.data_mut(|d| d.insert_temp(held_id(), now));
    // Said every frame, or egui would show the pointer again.
    ctx.set_cursor_icon(CursorIcon::None);
    true
}

/// How far a drag moved in this frame, in physical pixels.
pub fn movement(ctx: &egui::Context) -> Vec2 {
    let ppp = ctx.pixels_per_point();
    let (mouse, pointer) = ctx.input(|i| {
        let mouse = i.events.iter().filter_map(|e| match e {
            Event::MouseMoved(by) => Some(*by),
            _ => None,
        });
        (mouse.reduce(|a, b| a + b), i.pointer.delta() * ppp)
    });
    let Some(mut now) = held(ctx) else {
        return pointer;
    };
    if mouse.is_some() && !now.raw {
        now.raw = true;
        ctx.data_mut(|d| d.insert_temp(held_id(), now));
    }
    // Once the mouse is heard, a jump of the held pointer must not count. Where it is never
    // heard, the pointer's own movement is all there is.
    if now.raw {
        mouse.unwrap_or_default()
    } else {
        pointer
    }
}

/// Ends a frame: lets the pointer go if nothing asked to keep it.
pub fn sweep(ctx: &egui::Context) {
    match held(ctx) {
        Some(mut now) if now.kept => {
            now.kept = false;
            ctx.data_mut(|d| d.insert_temp(held_id(), now));
        }
        Some(_) => release(ctx),
        None => {}
    }
}

/// Lets the pointer go, if it is held, and puts it back where the drag began.
pub fn release(ctx: &egui::Context) {
    let focused = ctx.input(|i| i.focused);
    // Not while another window has the focus: the pointer is in use there.
    let_go(ctx, focused);
}

/// The window lost the focus: lets the pointer go where it is and ends the drag, so that it
/// is not taken again when the focus returns, the button's release having gone elsewhere.
pub fn focus_lost(ctx: &egui::Context) {
    if held(ctx).is_some() {
        ctx.stop_dragging();
    }
    let_go(ctx, false);
}

fn let_go(ctx: &egui::Context, put_back: bool) {
    let Some(now) = held(ctx) else {
        return;
    };
    ctx.data_mut(|d| d.remove::<Held>(held_id()));
    ctx.send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::None));
    if put_back {
        ctx.send_viewport_cmd(ViewportCommand::CursorPosition(now.origin));
    }
    ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Modifiers, PointerButton, RawInput, ViewportId, pos2, vec2};

    use super::*;

    /// One frame with `events`; returns what the window is asked to do with the pointer.
    fn frame(ctx: &egui::Context, events: Vec<Event>, keeps: bool) -> Vec<ViewportCommand> {
        let input = RawInput {
            events,
            focused: true,
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            if keeps {
                keep(ui.ctx());
            }
            sweep(ui.ctx());
        });
        // Nothing paints them here.
        output.textures_delta.clear();
        output
            .viewport_output
            .remove(&ViewportId::ROOT)
            .map_or_else(Vec::new, |v| v.commands)
            .into_iter()
            // A new context also says its theme.
            .filter(|c| !matches!(c, ViewportCommand::SetTheme(_)))
            .collect()
    }

    fn press() -> Vec<Event> {
        vec![
            Event::PointerMoved(pos2(100.0, 100.0)),
            Event::PointerButton {
                pos: pos2(100.0, 100.0),
                button: PointerButton::Secondary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    fn drag() -> Vec<Event> {
        vec![Event::PointerMoved(pos2(140.0, 100.0))]
    }

    fn grabs() -> [ViewportCommand; 3] {
        [
            ViewportCommand::CursorGrab(CursorGrab::Confined),
            ViewportCommand::CursorGrab(CursorGrab::Locked),
            ViewportCommand::CursorVisible(false),
        ]
    }

    #[test]
    fn a_drag_holds_the_pointer_and_its_end_puts_it_back() {
        let ctx = egui::Context::default();
        // A press that may still be a click holds nothing.
        assert_eq!(frame(&ctx, press(), true), []);
        assert_eq!(frame(&ctx, drag(), true), grabs());
        assert_eq!(frame(&ctx, Vec::new(), true), []);
        // Not asked for any more: a button up, another tab or screen.
        assert_eq!(
            frame(&ctx, Vec::new(), false),
            [
                ViewportCommand::CursorGrab(CursorGrab::None),
                ViewportCommand::CursorPosition(pos2(100.0, 100.0)),
                ViewportCommand::CursorVisible(true),
            ]
        );
        assert_eq!(frame(&ctx, Vec::new(), false), []);
    }

    #[test]
    fn losing_the_focus_leaves_the_pointer_where_it_is() {
        let ctx = egui::Context::default();
        frame(&ctx, press(), true);
        frame(&ctx, drag(), true);
        // As the window does it: before the frame that says so.
        focus_lost(&ctx);
        assert_eq!(
            frame(&ctx, vec![Event::WindowFocused(false)], false),
            [
                ViewportCommand::CursorGrab(CursorGrab::None),
                ViewportCommand::CursorVisible(true),
            ]
        );
    }

    #[test]
    fn a_script_never_holds_the_pointer() {
        let ctx = egui::Context::default();
        never(&ctx);
        assert_eq!(frame(&ctx, press(), true), []);
        assert_eq!(frame(&ctx, drag(), true), []);
    }

    #[test]
    fn a_held_drag_follows_the_mouse_itself() {
        let ctx = egui::Context::default();
        frame(&ctx, press(), true);
        frame(&ctx, drag(), true);
        let moved = |events| {
            let input = RawInput {
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut by = Vec2::ZERO;
            let mut output = ctx.run_ui(input, |ui| by = movement(ui.ctx()));
            output.textures_delta.clear();
            by
        };
        // Until the mouse is heard, the pointer counts.
        assert_eq!(
            moved(vec![Event::PointerMoved(pos2(150.0, 100.0))]),
            vec2(10.0, 0.0)
        );
        let mouse = |x| Event::MouseMoved(vec2(x, 1.0));
        assert_eq!(moved(vec![mouse(3.0), mouse(4.0)]), vec2(7.0, 2.0));
        // Then a jump of the pointer does not.
        assert_eq!(moved(vec![Event::PointerMoved(pos2(0.0, 0.0))]), Vec2::ZERO);
    }
}
