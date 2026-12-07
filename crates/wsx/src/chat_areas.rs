//! Where chat mode drew each region in the last frame, and the one map from a point on the screen
//! to the region under it (`Areas::at`). Every screen of chat mode (Home, For you, the sidebar,
//! the chat, the task beside it, the chat's tasks, the overview) fills its own area while it
//! draws; the mouse reads them, so no screen keeps a copy of its layout. ref: docs/tasks.md "TUI"
use ratatui::layout::Rect;
use std::cell::{Cell, RefCell};

/// The region under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// Home's or For you's list, or the sidebar: the row under the point, none on a gap.
    List(Option<usize>),
    /// A folder's heading in the list: the folder's first row.
    Heading(usize),
    /// A line of the chat's messages (an index into the wrapped lines) and the column in it.
    Messages { line: usize, col: usize },
    /// A To check item, an approval or an open question under the messages: its index.
    Item(usize),
    /// An entry of the message line's list (`#`, `@`, `/`).
    Offer(usize),
    /// Elsewhere in the chat (its heading, status, message line).
    Chat,
    /// The task beside the chat.
    Task,
    /// The chat's tasks over the chat: the row under the point, none on the popup's border.
    Tasks(Option<usize>),
    /// The overview, the help or a form: they take the pane and scroll as a whole.
    Overlay,
}

/// The areas of the last frame; each is empty (`Rect::default`) while its region is not drawn.
#[derive(Default)]
pub struct Areas {
    /// The rows of the list, and the line of its body at the top of `list`.
    pub list: Cell<Rect>,
    pub list_offset: Cell<usize>,
    /// The row each line of the list's body belongs to; none for a band's heading or a gap.
    pub owners: RefCell<Vec<Option<usize>>>,
    /// The lines of the list's body that are a folder's heading.
    pub headings: RefCell<Vec<usize>>,
    /// The chat pane, its messages as drawn (the first wrapped line shown is `first`), the
    /// items under them, the task beside the chat and the chat's tasks over it.
    pub chat: Cell<Rect>,
    pub messages: Cell<Rect>,
    pub first: Cell<usize>,
    pub items: Cell<Rect>,
    pub items_offset: Cell<usize>,
    /// The message line's list and the entry at its top.
    pub offers: Cell<Rect>,
    pub offers_offset: Cell<usize>,
    pub task: Cell<Rect>,
    pub tasks: Cell<Rect>,
    /// A region that takes the whole pane: the overview.
    pub overlay: Cell<Rect>,
    /// The lines a typed message or find grows to (`chat.composer_lines`): a setting every frame
    /// reads from the config, kept here with what else the screens share.
    pub composer_lines: Cell<usize>,
    /// The frame of a working lead's mark, session mode's spinner (`App::spinner_frame`).
    pub spinner: Cell<char>,
    /// How many rows beyond the view stay laid out (`chat.window_margin`).
    pub window_margin: Cell<usize>,
    /// The older entries one page reads (`chat.page_entries`).
    pub page_entries: Cell<usize>,
    /// The web links drawn in the last frame, for the terminal's hyperlinks (`hyperlink::emit`).
    pub urls: RefCell<Vec<crate::hyperlink::Run>>,
}

fn inside(area: Rect, col: u16, row: u16) -> bool {
    col >= area.x && col < area.x + area.width && row >= area.y && row < area.y + area.height
}

impl Areas {
    /// Forget the last frame: the next one fills what it draws.
    pub fn clear(&self) {
        let drawn = [
            &self.list,
            &self.chat,
            &self.messages,
            &self.items,
            &self.offers,
            &self.task,
            &self.tasks,
            &self.overlay,
        ];
        drawn.iter().for_each(|area| area.set(Rect::default()));
        self.owners.borrow_mut().clear();
        self.headings.borrow_mut().clear();
        self.urls.borrow_mut().clear();
    }

    /// The region at `(col, row)`: the topmost drawn one first (the overview, the chat's tasks over
    /// the chat), then the task, the messages, the items, the rest of the chat, the list.
    pub fn at(&self, col: u16, row: u16) -> Option<Spot> {
        if inside(self.overlay.get(), col, row) {
            return Some(Spot::Overlay);
        }
        let tasks = self.tasks.get();
        if inside(tasks, col, row) {
            // ^ The popup's first and last rows are its border.
            let inner = row > tasks.y && row + 1 < tasks.y + tasks.height;
            return Some(Spot::Tasks(inner.then(|| usize::from(row - tasks.y) - 1)));
        }
        if inside(self.task.get(), col, row) {
            return Some(Spot::Task);
        }
        let offers = self.offers.get();
        if inside(offers, col, row) {
            return Some(Spot::Offer(
                self.offers_offset.get() + usize::from(row - offers.y),
            ));
        }
        let messages = self.messages.get();
        if inside(messages, col, row) {
            return Some(Spot::Messages {
                line: self.first.get() + usize::from(row - messages.y),
                col: usize::from(col - messages.x),
            });
        }
        let items = self.items.get();
        if inside(items, col, row) {
            return Some(Spot::Item(
                self.items_offset.get() + usize::from(row - items.y),
            ));
        }
        if inside(self.chat.get(), col, row) {
            return Some(Spot::Chat);
        }
        let list = self.list.get();
        if inside(list, col, row) {
            let line = self.list_offset.get() + usize::from(row - list.y);
            let owner = self.owners.borrow().get(line).copied().flatten();
            return Some(match owner {
                Some(row) if self.headings.borrow().contains(&line) => Spot::Heading(row),
                owner => Spot::List(owner),
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, width: u16, height: u16) -> Rect {
        Rect::new(x, y, width, height)
    }

    /// One map from a point to the region drawn there: the topmost region wins, a gap in a list
    /// has no row, and a point outside every area has no region.
    #[test]
    fn a_point_maps_to_the_topmost_region_drawn_there() {
        let areas = Areas::default();
        areas.list.set(rect(0, 1, 30, 10));
        areas.list_offset.set(2);
        *areas.owners.borrow_mut() = vec![Some(0), Some(0), Some(1), None, Some(2)];
        areas.chat.set(rect(31, 0, 60, 20));
        areas.messages.set(rect(32, 2, 58, 10));
        areas.first.set(100);
        areas.items.set(rect(32, 12, 58, 3));
        areas.items_offset.set(0);
        areas.task.set(rect(91, 0, 40, 20));
        assert_eq!(
            areas.at(0, 1),
            Some(Spot::List(Some(1))),
            "line 2 is row 1's"
        );
        assert_eq!(areas.at(0, 2), Some(Spot::List(None)), "a gap has no row");
        assert_eq!(areas.at(35, 3), Some(Spot::Messages { line: 101, col: 3 }));
        assert_eq!(areas.at(40, 13), Some(Spot::Item(1)));
        assert_eq!(areas.at(40, 0), Some(Spot::Chat));
        assert_eq!(areas.at(95, 5), Some(Spot::Task));
        assert_eq!(areas.at(140, 5), None);
        // ^ The chat's tasks over the chat; their first row is the popup's border.
        areas.tasks.set(rect(40, 4, 30, 4));
        assert_eq!(areas.at(41, 5), Some(Spot::Tasks(Some(0))));
        assert_eq!(areas.at(41, 6), Some(Spot::Tasks(Some(1))));
        assert_eq!(
            areas.at(41, 4),
            Some(Spot::Tasks(None)),
            "the top border is no row"
        );
        assert_eq!(
            areas.at(41, 7),
            Some(Spot::Tasks(None)),
            "nor is the bottom one"
        );
        // ^ The overview takes the pane over all of it.
        areas.overlay.set(rect(31, 0, 100, 20));
        assert_eq!(areas.at(35, 3), Some(Spot::Overlay));
        areas.clear();
        assert_eq!(areas.at(35, 3), None, "a cleared frame maps nothing");
    }
}
