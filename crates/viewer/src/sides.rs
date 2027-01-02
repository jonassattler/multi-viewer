//! What is beside the middle of the window: the list of files at the left, the details of what is
//! selected at the right, and the AI Chat, which is a column of its own at the right of those.
//!
//! None of them may take the plots' room, which keep a third of the width. Where the chat is opened
//! and there is not the room for all three, the details give way to it: they are collapsed to their
//! bar, and are as they were once the chat is closed or the window is wide enough. The user can
//! open them all the same.

use egui::{containers::panel::PanelState, Ui};

/// A panel: what it is called, how wide it is at first, and how wide at least.
pub struct Side {
    pub id: &'static str,
    pub first: f32,
    pub least: f32,
}

pub const FILES: Side = Side { id: "files", first: 320.0, least: 200.0 };
pub const INFO: Side = Side { id: "info", first: 340.0, least: 220.0 };
pub const CHAT: Side = Side { id: "chat", first: 400.0, least: 280.0 };

/// What the plots keep where the user opened the details although there is not the room for them.
const LEFT_OVER: f32 = 240.0;

impl Side {
    /// How wide it was left, whether it is open or not.
    fn width(&self, ui: &Ui, most: f32) -> f32 {
        let state = PanelState::load(ui.ctx(), ui.scope_id().with_salt(egui::IdSalt::new(self.id)));
        state.map_or(self.first, |s| s.size().x).clamp(self.least, most.max(self.least))
    }
}

/// Whether the details give way to the chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gives {
    /// There is room for both, or no chat.
    #[default]
    No,
    /// They are collapsed for as long as there is not.
    Way,
    /// There is not, but the user opened them.
    Not,
}

/// How the width of the window is shared.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub gives: Gives,
    /// Whether all three fit, as wide as each was left.
    fit: bool,
    /// What that was decided for: whether the chat is open, and the width there is.
    of: Option<(bool, f32)>,
    /// The width there is, how wide each was left, and whether each of the right ones is open.
    all: f32,
    was: [f32; 3],
    open: [bool; 2],
}

impl Sides {
    /// Decide for a frame. It is decided again only when the chat is opened or closed, or the window is
    /// as wide as it was not: nothing opens or closes while the edge of a panel is dragged.
    pub fn share(&mut self, ui: &Ui, collapsed: bool, chat: bool) {
        let all = ui.available_rect_before_wrap().width();
        let was = [
            FILES.width(ui, Self::files_cap(all)),
            INFO.width(ui, Self::most(all)),
            CHAT.width(ui, Self::most(all)),
        ];
        self.decide(all, was, chat);
        self.open = [!self.collapsed(collapsed), chat];
    }

    fn decide(&mut self, all: f32, was: [f32; 3], chat: bool) {
        (self.all, self.was) = (all, was);
        self.fit = was.iter().sum::<f32>() <= all - all / 3.0 + 0.5;
        if self.of == Some((chat, all)) {
            return;
        }
        self.of = Some((chat, all));
        self.gives = match self.gives {
            _ if !chat || self.fit => Gives::No,
            Gives::Not => Gives::Not,
            Gives::No | Gives::Way => Gives::Way,
        };
    }

    /// Whether the details are, where the user has them `collapsed` or not.
    pub fn collapsed(&self, collapsed: bool) -> bool {
        match self.gives {
            Gives::No => collapsed,
            Gives::Way => true,
            Gives::Not => false,
        }
    }

    /// The user collapses the details, or opens them: what is to be kept of that.
    pub fn collapse(&mut self, yes: bool, chat: bool) -> Option<bool> {
        match (yes, self.gives) {
            // They are where they were before the user opened them, and open again after the chat.
            (true, Gives::Not) => {
                self.gives = Gives::Way;
                None
            }
            (true, _) => Some(true),
            (false, _) => {
                if chat && !self.fit {
                    self.gives = Gives::Not;
                }
                Some(false)
            }
        }
    }

    /// How wide the details or the chat may be at most.
    fn most(all: f32) -> f32 {
        (all / 3.0).max(200.0)
    }

    /// How wide the list of files and channels may be at most: two thirds, so the plots keep a third.
    fn files_cap(all: f32) -> f32 {
        (all * 2.0 / 3.0).max(FILES.least)
    }

    /// What all of them may have together.
    fn room(&self) -> f32 {
        let least = self.all / 3.0;
        self.all - if self.gives == Gives::Not { least.min(LEFT_OVER) } else { least }
    }

    /// The most `side` may have, beside others that have `taken`, if those that are not there yet
    /// have `later` and need `needed` of that. It stops there when it is dragged; it only gets
    /// narrower than it was where they could not even have what they need.
    fn at_most(&self, side: &Side, was: f32, taken: f32, later: f32, needed: f32, cap: f32) -> f32 {
        let free = self.room() - taken;
        let most = was.max(free - later).min(free - needed).min(cap);
        most.max(side.least)
    }

    /// Of the details: how wide they are, and how wide at least.
    fn info(&self) -> [f32; 2] {
        match self.open[0] {
            true => [self.was[1], INFO.least],
            false => [crate::inspector::COLLAPSED_W; 2],
        }
    }

    /// Of the chat, the same: nothing while it is closed.
    fn chat(&self) -> [f32; 2] {
        if self.open[1] {
            [self.was[2], CHAT.least]
        } else {
            [0.0; 2]
        }
    }

    /// The most the list of files may have, which is the first one there.
    pub fn files_most(&self) -> f32 {
        let ([info, info_least], [chat, chat_least]) = (self.info(), self.chat());
        self.at_most(
            &FILES,
            self.was[0],
            0.0,
            info + chat,
            info_least + chat_least,
            Self::files_cap(self.all),
        )
    }

    /// The most the chat may have, beside `files` that are so wide.
    pub fn chat_most(&self, files: f32) -> f32 {
        let [info, least] = self.info();
        self.at_most(&CHAT, self.was[2], files, info, least, Self::most(self.all))
    }

    /// And the details, beside both.
    pub fn info_most(&self, files: f32, chat: f32) -> f32 {
        self.at_most(&INFO, self.was[1], files + chat, 0.0, 0.0, Self::most(self.all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: [f32; 3] = [FILES.first, INFO.first, CHAT.first];

    /// How wide the files, the details and the chat are, and what is left of `all`.
    fn widths(sides: &mut Sides, all: f32, collapsed: bool, chat: bool) -> [f32; 4] {
        let was = [
            FIRST[0].min(Sides::files_cap(all)),
            FIRST[1].min(Sides::most(all)).max(INFO.least),
            FIRST[2].min(Sides::most(all)).max(CHAT.least),
        ];
        sides.decide(all, was, chat);
        sides.open = [!sides.collapsed(collapsed), chat];
        let files = was[0].min(sides.files_most());
        let talk = if chat { was[2].min(sides.chat_most(files)) } else { 0.0 };
        let info = match sides.open[0] {
            true => was[1].min(sides.info_most(files, talk)),
            false => crate::inspector::COLLAPSED_W,
        };
        [files, info, talk, all - files - info - talk]
    }

    #[test]
    fn the_details_give_way_to_the_chat_only_where_there_is_not_the_room() {
        let bar = crate::inspector::COLLAPSED_W;
        for (all, info) in [(1500.0, bar), (1589.0, bar), (1590.0, 340.0), (1920.0, 340.0)] {
            let mut sides = Sides::default();
            assert_eq!(widths(&mut sides, all, false, false)[1], 340.0, "{all}: no chat");
            let [files, is, chat, plots] = widths(&mut sides, all, false, true);
            assert_eq!([files, is, chat], [320.0, info, 400.0], "{all}");
            assert!(plots >= all / 3.0 - 0.5, "{all}: {plots}");
            // They are as they were without it.
            assert_eq!(widths(&mut sides, all, false, false)[1], 340.0, "{all}: closed");
            assert_eq!(widths(&mut sides, all, true, false)[1], bar, "{all}: collapsed before");
        }
    }

    #[test]
    fn the_user_opens_the_details_beside_the_chat_all_the_same() {
        let mut sides = Sides::default();
        widths(&mut sides, 1500.0, false, true);
        assert_eq!(sides.collapse(false, true), Some(false));
        assert_eq!(widths(&mut sides, 1500.0, false, true), [320.0, 340.0, 400.0, 440.0]);
        // Also while the window gets narrower; and then each has at least its least.
        for all in [1400.0, 1200.0, 1000.0, 800.0] {
            let [files, info, chat, plots] = widths(&mut sides, all, false, true);
            assert_eq!(sides.gives, Gives::Not);
            assert!(files >= FILES.least && info >= INFO.least && chat >= CHAT.least, "{all}");
            assert!(plots >= if all > 1000.0 { LEFT_OVER } else { 100.0 } - 0.5, "{all}: {plots}");
        }
        // Collapsed again, that is for the chat, and nothing is kept of it.
        assert_eq!(sides.collapse(true, true), None);
        assert_eq!(widths(&mut sides, 800.0, false, true)[1], crate::inspector::COLLAPSED_W);
        assert!(widths(&mut sides, 800.0, false, false)[1] > 200.0);
        // Where there is room it is a setting as any other.
        widths(&mut sides, 1920.0, false, true);
        assert_eq!(sides.collapse(true, true), Some(true));
        assert_eq!(sides.collapse(false, true), Some(false));
        assert_eq!(sides.gives, Gives::No);
    }

    #[test]
    fn an_edge_that_is_dragged_stops_where_the_plots_would_have_less_than_a_third() {
        let mut sides = Sides::default();
        widths(&mut sides, 1920.0, false, true);
        assert_eq!(sides.files_most(), 1280.0 - 340.0 - 400.0);
        assert_eq!(sides.chat_most(320.0), 1280.0 - 340.0 - 320.0);
        assert_eq!(sides.info_most(320.0, 400.0), 1280.0 - 400.0 - 320.0);
        // And nothing gives way for having been dragged there.
        sides.decide(1920.0, [540.0, 340.0, 400.1], true);
        assert_eq!(sides.gives, Gives::No);
    }

    #[test]
    fn the_files_may_take_two_thirds_where_the_plots_keep_a_third() {
        let mut sides = Sides::default();
        widths(&mut sides, 1920.0, true, false);
        assert_eq!(sides.files_most(), 1280.0 - crate::inspector::COLLAPSED_W);
        widths(&mut sides, 1920.0, false, false);
        assert_eq!(sides.files_most(), 1280.0 - 340.0);
        assert!(sides.files_most() > Sides::most(1920.0));
        assert!(sides.files_most() <= 1920.0 * 2.0 / 3.0 + 0.5);
    }
}
