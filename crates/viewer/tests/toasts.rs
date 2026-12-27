//! What the viewer says by itself is on cards at the bottom left, which go by themselves or are
//! sent away; and the lowest says what is being done.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::App;

const WINDOW: Vec2 = Vec2::new(1200.0, 800.0);

struct Rig {
    ctx: egui::Context,
    app: App,
    time: f64,
}

impl Rig {
    fn new() -> Rig {
        let mut rig = Rig { ctx: egui::Context::default(), app: App::new(), time: 1.0 };
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    /// Nothing happens for some seconds, and then there is a frame, and as many more as are asked for.
    fn wait(&mut self, seconds: f64) {
        self.time += seconds;
        self.frame(vec![]);
        for _ in 0..3 {
            if self.ctx.has_requested_repaint() {
                self.frame(vec![]);
            }
        }
    }

    fn say(&mut self, text: &str, error: bool) {
        self.app.notify(text, error);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn hover(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![]);
    }

    fn click(&mut self, at: Pos2) {
        self.hover(at);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers }]);
        }
        self.frame(vec![]);
    }

    /// What the cards say, from the top.
    fn says(&self) -> Vec<(&str, usize)> {
        let cards = self.app.toasts.last.cards.iter();
        cards.map(|c| (c.text.as_str(), c.times)).collect()
    }
}

#[test]
fn what_is_said_is_on_a_card_at_the_bottom_left_until_it_has_been_there_long_enough() {
    let mut rig = Rig::new();
    assert!(rig.says().is_empty());
    // However long nothing was drawn before.
    rig.time += 3600.0;
    rig.say("Copied", false);
    rig.say("It cannot be read", true);
    assert_eq!(rig.says(), [("Copied", 1), ("It cannot be read", 1)]);
    let [first, second] = [0, 1].map(|i| rig.app.toasts.last.cards[i].rect);
    assert_eq!((second.left(), second.bottom()), (16.0, WINDOW.y - 16.0));
    assert!(first.bottom() < second.top() && first.left() == second.left());
    // An error stays for longer.
    rig.wait(5.5);
    assert_eq!(rig.says(), [("It cannot be read", 1)]);
    rig.wait(7.0);
    assert!(rig.says().is_empty());
    // They were said all the same.
    assert_eq!(rig.app.notices.len(), 2);
}

#[test]
fn a_card_stays_while_the_pointer_is_on_it_and_goes_by_its_button() {
    let mut rig = Rig::new();
    rig.say("One", true);
    rig.say("Another", true);
    let at = rig.app.toasts.last.cards[0].rect.left_center() + Vec2::new(60.0, 0.0);
    rig.hover(at);
    (0..10).for_each(|_| rig.wait(5.0));
    assert_eq!(rig.says(), [("One", 1), ("Another", 1)]);
    let close = rig.app.toasts.last.cards[0].close.center();
    rig.click(close);
    assert_eq!(rig.says(), [("Another", 1)]);
    // Away from it the time goes on where it was.
    rig.hover(Pos2::new(600.0, 300.0));
    rig.wait(11.0);
    assert_eq!(rig.says(), [("Another", 1)]);
    rig.wait(2.0);
    assert!(rig.says().is_empty());
}

#[test]
fn what_is_said_again_is_on_the_same_card() {
    let mut rig = Rig::new();
    rig.say("It cannot be read", true);
    rig.wait(8.0);
    rig.say("It cannot be read", true);
    rig.say("Copied", false);
    rig.say("It cannot be read", true);
    assert_eq!(rig.says(), [("Copied", 1), ("It cannot be read", 3)]);
    // From the last time on, and at the bottom, where the other one was.
    rig.wait(8.0);
    assert_eq!(rig.says(), [("It cannot be read", 3)]);
    assert_eq!(rig.app.toasts.last.cards[0].rect.bottom(), WINDOW.y - 16.0);
    let close = rig.app.toasts.last.cards[0].close.center();
    rig.click(close);
    assert!(rig.says().is_empty(), "all of them at once");
    rig.say("It cannot be read", true);
    assert_eq!(rig.says(), [("It cannot be read", 1)]);
}

#[test]
fn there_are_no_more_than_have_room() {
    let mut rig = Rig::new();
    let long = "a path that is too long to be read, and that nobody will ever read. ".repeat(40);
    for i in 0..9 {
        rig.say(&format!("{i} {long}"), true);
    }
    let last = &rig.app.toasts.last;
    assert_eq!((last.cards.len(), last.more), (4, 5));
    assert!(last.cards[3].text.starts_with("8 "), "the last ones");
    assert!(last.cards.iter().all(|c| c.rect.top() > 48.0 && c.rect.width() == 320.0), "{last:?}");
    let between = last.cards.windows(2).map(|two| two[1].rect.top() - two[0].rect.bottom());
    assert!(between.into_iter().all(|gap| gap == 8.0));
}

#[test]
fn what_takes_a_while_is_said_until_it_is_done() {
    let mut rig = Rig::new();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    rig.app.jobs.spawn(move |_| {
        let _ = wait.recv();
    });
    rig.wait(0.2);
    assert!(rig.app.toasts.last.working.is_none(), "not of what is done at once");
    rig.wait(0.5);
    rig.frame(vec![]);
    let one = rig.app.toasts.last.working.expect("a card");
    assert_eq!((one.left(), one.bottom()), (16.0, WINDOW.y - 16.0));
    // What is said meanwhile is over it, and goes without it.
    rig.say("Copied", false);
    assert!(
        rig.app.toasts.last.cards[0].rect.bottom() < rig.app.toasts.last.working.unwrap().top()
    );
    rig.wait(20.0);
    assert!(rig.says().is_empty() && rig.app.toasts.last.working.is_some());
    drop(go);
    while rig.app.jobs.busy() > 0 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    rig.wait(1.0);
    assert!(rig.app.toasts.last.working.is_none());
}
