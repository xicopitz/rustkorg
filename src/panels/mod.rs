pub mod console;
pub mod control;
pub mod graph;
pub mod settings;
pub mod theme;
pub mod visualizer;

use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Window};

/// A dropdown of plain strings whose options and selection follow app state.
pub struct Picker {
    pub state: Entity<SelectState<Vec<SharedString>>>,
    items: Vec<SharedString>,
    _subscription: Subscription,
}

impl Picker {
    pub fn new<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, SharedString, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let state = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let _subscription = cx.subscribe_in(
            &state,
            window,
            move |view, _, event: &SelectEvent<Vec<SharedString>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    on_pick(view, value.clone(), window, cx);
                }
            },
        );
        Self {
            state,
            items: Vec::new(),
            _subscription,
        }
    }

    /// Call while rendering; does nothing unless something differs.
    pub fn sync(
        &mut self,
        items: Vec<SharedString>,
        selected: Option<&str>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        let new_items = self.items != items;
        self.state.update(cx, |state, cx| {
            if new_items {
                state.set_items(items.clone(), window, cx);
            }
            let current = state.selected_value().map(|value| value.as_ref());
            if new_items || current != selected {
                match selected.filter(|s| items.iter().any(|item| item.as_ref() == *s)) {
                    Some(value) => state.set_selected_value(&value.to_string().into(), window, cx),
                    None if current.is_some() => state.set_selected_index(None, window, cx),
                    None => {}
                }
            }
        });
        self.items = items;
    }
}
