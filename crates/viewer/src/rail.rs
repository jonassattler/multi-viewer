//! The rail at the right edge of the window: always there, with a button for each of the panels that
//! can be open beside it. A click opens one, and a click on the one that is open closes it.

use egui::{CornerRadius, Rect, Role, Sense, Ui, Vec2, WidgetInfo};

use crate::app::{Action, App};
use crate::carbon::{self, Hint, Icon};
use crate::settings::Side;

/// How wide it is, and how tall each of its buttons.
pub const WIDTH: f32 = 40.0;

/// The panels, the uppermost first.
const PANELS: [(Side, Icon, &str); 2] = [
    (Side::Info, Icon::Information, "Info: the details of what is selected"),
    (Side::Chat, Icon::AiLaunch, "AI Chat: ask about the data, and have the viewer worked"),
];

/// Where its buttons were last frame.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub buttons: Vec<(Side, Rect)>,
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let t = carbon::of(ui);
    let bar = ui.available_rect_before_wrap();
    // Its first line ends where those of the panels do.
    carbon::head_line(ui, bar.with_max_y(bar.top() + carbon::HEAD_H));
    let open = app.settings.side;
    let mut buttons = Vec::new();
    let mut top = bar.top();
    for (side, icon, hint) in PANELS {
        let rect = Rect::from_min_size(egui::pos2(bar.left(), top), Vec2::splat(WIDTH));
        top = rect.bottom();
        let selected = side == open;
        let id = egui::Id::unique(("rail", side));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, hint));
        if selected {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, t.layer_selected_01);
        }
        carbon::paint_icon_button_of(ui, rect, &response, icon, 20.0);
        if selected {
            let mark = rect.with_max_x(rect.left() + 3.0);
            ui.painter().rect_filled(mark, CornerRadius::ZERO, t.border_interactive);
        }
        if side == Side::Chat && !selected {
            // What goes on in the chat is seen while that is closed, too.
            if let Some(ink) = app.ai.at_work().map(|waits| match waits {
                true => t.support_warning,
                false => t.support_info,
            }) {
                let at = rect.right_top() + egui::vec2(-9.0, 9.0);
                ui.painter().circle_filled(at, 5.0, t.background);
                ui.painter().circle_filled(at, 4.0, ink);
            }
        }
        let says = match (selected, side == Side::Chat, app.ai.at_work()) {
            (true, ..) => "Close this panel".to_owned(),
            (_, true, Some(true)) => format!("{hint}\nIt waits for you"),
            (_, true, Some(false)) => format!("{hint}\nIt is at work"),
            _ => hint.to_owned(),
        };
        if response.hint(says).clicked() {
            app.act(Action::ShowSide(if selected { Side::None } else { side }));
        }
        buttons.push((side, rect));
    }
    app.rail = Drawn { buttons };
}
