//! Kit 1.0–1.2 widgets and helpers: GridLayout, LiveRegion, SettingsState,
//! root window global preferences, and 1.2 option parsers.
use super::*;
use gpui_component::grid_layout::{
    GridArea, GridItem, GridLayoutEvent, GridLayoutState, grid_drag_handle, grid_layout,
};
use gpui_component::live_region::LiveRegion;
use gpui_component::setting::SettingsState;
use gpui_kit::base::{
    LayoutDirection, ReduceMotionPreference, set_popups_beyond_window, set_reduce_motion_preference,
};

struct GridSlot {
    state: Entity<GridLayoutState>,
    areas: Vec<GridArea>,
    selected: Option<Option<String>>,
    cols: usize,
    compaction: Option<Axis>,
    draggable: bool,
    resizable: bool,
    prevent_collision: bool,
}

struct SettingsSlot {
    state: Entity<SettingsState>,
    query: Option<String>,
    reveal: Option<String>,
}

#[derive(Default, PartialEq, Eq)]
struct GlobalPrefs {
    layout_direction: Option<String>,
    reduce_motion: Option<String>,
    popups_beyond_window: Option<bool>,
    window_menu: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    grids: HashMap<String, GridSlot>,
    active_grid: Option<(Entity<GridLayoutState>, String)>,
    settings: HashMap<String, SettingsSlot>,
    globals: GlobalPrefs,
}

impl State {
    pub fn prune(&mut self, mounted: &HashMap<String, String>) {
        self.grids
            .retain(|key, _| mounted.get(key).is_some_and(|k| k == "grid-layout"));
        self.settings
            .retain(|key, _| mounted.get(key).is_some_and(|k| k == "settings"));
        self.active_grid = None;
    }

    #[cfg(test)]
    pub fn grid_state(&self, key: &str) -> Option<Entity<GridLayoutState>> {
        self.grids.get(key).map(|slot| slot.state.clone())
    }

    #[cfg(test)]
    pub fn settings_state(&self, key: &str) -> Option<Entity<SettingsState>> {
        self.settings.get(key).map(|slot| slot.state.clone())
    }
}

pub(super) fn is_kind(kind: &str) -> bool {
    matches!(kind, "grid-layout" | "grid-drag-handle" | "live-region")
}

pub(super) fn parse_compaction(value: Option<&str>) -> Option<Axis> {
    match value.map(catalog::normalize).as_deref() {
        Some("horizontal" | "row" | "h") => Some(Axis::Horizontal),
        Some("none" | "off" | "false") => None,
        _ => Some(Axis::Vertical),
    }
}

pub(super) fn parse_time_zone(value: Option<&str>) -> Option<jiff::tz::TimeZone> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.eq_ignore_ascii_case("system") || raw.eq_ignore_ascii_case("local") {
        Some(jiff::tz::TimeZone::system())
    } else if raw.eq_ignore_ascii_case("utc") {
        Some(jiff::tz::TimeZone::UTC)
    } else {
        jiff::tz::TimeZone::get(raw).ok()
    }
}

fn parse_layout_direction(value: Option<&str>) -> LayoutDirection {
    match value.map(catalog::normalize).as_deref() {
        Some("rtl") => LayoutDirection::Rtl,
        Some("ltr") | None => LayoutDirection::Ltr,
        Some("system") => LayoutDirection::system(),
        Some(locale) => LayoutDirection::from_locale(locale),
    }
}

fn parse_reduce_motion(value: Option<&str>) -> ReduceMotionPreference {
    match value.map(catalog::normalize).as_deref() {
        Some("reduce" | "reduced" | "true") => ReduceMotionPreference::Reduce,
        Some("allow" | "no preference" | "none" | "false") => ReduceMotionPreference::Allow,
        _ => ReduceMotionPreference::System,
    }
}

fn item_to_grid_area(item: &Item) -> GridArea {
    let mut area = GridArea::new(item.id_or_label())
        .col(item.col.unwrap_or(0))
        .row(item.row.unwrap_or(0))
        .col_span(item.col_span.unwrap_or(1).max(1))
        .row_span(item.row_span.unwrap_or(1).max(1))
        .locked(item.locked.unwrap_or(false));
    if item.min_col_span.is_some() || item.min_row_span.is_some() {
        area = area.min_span(
            item.min_col_span.unwrap_or(1).max(1),
            item.min_row_span.unwrap_or(1).max(1),
        );
    }
    area.max_col_span = item.max_col_span;
    area.max_row_span = item.max_row_span;
    area
}

fn grid_area_json(area: &GridArea) -> Value {
    json!({
        "id": area.id.as_ref(),
        "col": area.col,
        "row": area.row,
        "col-span": area.col_span,
        "row-span": area.row_span,
        "min-col-span": area.min_col_span,
        "min-row-span": area.min_row_span,
        "max-col-span": area.max_col_span,
        "max-row-span": area.max_row_span,
        "locked": area.locked,
    })
}

impl RootView {
    pub(super) fn sync_window_globals_120(&mut self, tree: &Node, cx: &mut App) {
        let next = GlobalPrefs {
            layout_direction: tree.layout_direction.clone(),
            reduce_motion: tree.reduce_motion.clone(),
            popups_beyond_window: tree.popups_beyond_window,
            window_menu: tree.window_menu.clone(),
        };
        if next.layout_direction != self.release_120.globals.layout_direction {
            parse_layout_direction(next.layout_direction.as_deref()).set_global(cx);
        }
        if next.reduce_motion != self.release_120.globals.reduce_motion {
            set_reduce_motion_preference(parse_reduce_motion(next.reduce_motion.as_deref()), cx);
        }
        if next.popups_beyond_window != self.release_120.globals.popups_beyond_window {
            set_popups_beyond_window(next.popups_beyond_window.unwrap_or(true), cx);
        }
        if next.window_menu != self.release_120.globals.window_menu
            && let Some(name) = next.window_menu.as_deref()
            && !name.is_empty()
        {
            gpui_component::menu::set_window_menu(name, cx);
        }
        self.release_120.globals = next;
    }

    pub(super) fn render_release_120(
        &mut self,
        node: &Node,
        path: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node.kind.as_str() {
            "grid-layout" => self.render_grid_layout(node, path, key, window, cx),
            "grid-drag-handle" => self.render_grid_drag_handle(node, path, key, window, cx),
            "live-region" => render_live_region(node, key, cx),
            _ => div().into_any_element(),
        }
    }

    fn render_grid_layout(
        &mut self,
        node: &Node,
        path: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cols = node.columns.unwrap_or(12).max(1) as usize;
        let compaction = parse_compaction(node.compaction.as_deref());
        let draggable = node.draggable.unwrap_or(true);
        let resizable = node.resizable.unwrap_or(true);
        let prevent_collision = node.prevent_collision.unwrap_or(false);
        let areas: Vec<GridArea> = node.items.iter().map(item_to_grid_area).collect();
        let selected: Option<Option<String>> = node.value.as_ref().map(|v| match v {
            Value::Null => None,
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        });

        let state = if let Some(slot) = self.release_120.grids.get_mut(key) {
            let state = slot.state.clone();
            let cols_changed = slot.cols != cols;
            let compaction_changed = slot.compaction != compaction;
            let draggable_changed = slot.draggable != draggable;
            let resizable_changed = slot.resizable != resizable;
            let collision_changed = slot.prevent_collision != prevent_collision;
            let changed_areas = slot.areas != areas;
            let changed_selected = slot.selected != selected;
            if cols_changed
                || compaction_changed
                || draggable_changed
                || resizable_changed
                || collision_changed
                || changed_areas
                || changed_selected
            {
                state.update(cx, |s, cx| {
                    if cols_changed {
                        s.set_cols(cols, cx);
                    }
                    if compaction_changed {
                        s.set_compaction(compaction, cx);
                    }
                    if draggable_changed {
                        s.set_draggable(draggable, cx);
                    }
                    if resizable_changed {
                        s.set_resizable(resizable, cx);
                    }
                    if collision_changed {
                        s.set_prevent_collision(prevent_collision, cx);
                    }
                    if changed_areas && s.areas() != areas.as_slice() {
                        s.set_areas(areas.clone(), cx);
                    }
                    if changed_selected && let Some(wanted) = &selected {
                        let current = s.selected_item().map(|id| id.as_ref());
                        if current != wanted.as_deref() {
                            s.set_selected_item(
                                wanted.as_ref().map(|id| SharedString::from(id.clone())),
                                cx,
                            );
                        }
                    }
                });
                slot.cols = cols;
                slot.compaction = compaction;
                slot.draggable = draggable;
                slot.resizable = resizable;
                slot.prevent_collision = prevent_collision;
                if changed_areas {
                    slot.areas = areas;
                }
                if changed_selected {
                    slot.selected = selected;
                }
            }
            state
        } else {
            let init_areas = areas.clone();
            let init_selected = selected.clone();
            let state = cx.new(|cx| {
                let mut s = GridLayoutState::new(cx)
                    .cols(cols)
                    .compaction(compaction)
                    .draggable(draggable)
                    .resizable(resizable)
                    .prevent_collision(prevent_collision)
                    .default_areas(init_areas);
                if let Some(Some(sel)) = init_selected {
                    s.set_selected_item(Some(SharedString::from(sel)), cx);
                }
                s
            });
            let owned = key.to_string();
            cx.subscribe(&state, move |this, _, event: &GridLayoutEvent, cx| {
                let queued = match event {
                    GridLayoutEvent::Change(updated) => Some(overlay::QueuedAction::WidgetValue {
                        key: owned.clone(),
                        event: "change".into(),
                        value: Value::Array(updated.iter().map(grid_area_json).collect()),
                    }),
                    GridLayoutEvent::Select(sel) => Some(overlay::QueuedAction::WidgetValue {
                        key: owned.clone(),
                        event: "select".into(),
                        value: match sel {
                            Some(id) => json!(id.as_ref()),
                            None => Value::Null,
                        },
                    }),
                    _ => None,
                };
                if let Some(action) = queued {
                    this.callback_queue.push(action);
                    let entity = cx.entity();
                    cx.defer(move |cx| {
                        entity.update(cx, |this, _| this.flush_callback_queue());
                    });
                }
            })
            .detach();
            self.release_120.grids.insert(
                key.to_string(),
                GridSlot {
                    state: state.clone(),
                    areas,
                    selected,
                    cols,
                    compaction,
                    draggable,
                    resizable,
                    prevent_collision,
                },
            );
            state
        };

        let mut layout = grid_layout(eid(key), &state, cx);
        if let Some(row_h) = node.row_height.filter(|h| h.is_finite() && *h > 0.0) {
            let rem = f32::from(window.rem_size()).max(1.0);
            layout = layout.row_height(gpui::rems(row_h / rem));
        }
        if let Some(reflow) = node.reflow.filter(|&c| c > 0) {
            layout = layout.reflow(reflow);
        }
        if let Some(label) = node.accessibility_label.clone() {
            layout = layout.accessibility_label(label);
        }
        if let Some(aid) = node.accessibility_id.clone() {
            layout = layout.accessibility_id(aid);
        }

        let prev_active = self.release_120.active_grid.take();
        for (idx, item) in node.items.iter().enumerate() {
            let item_id = item.id_or_label();
            let mut grid_item = GridItem::new(item_id.clone());
            if let Some(handle_only) = item.drag_handle_only {
                grid_item = grid_item.drag_handle_only(handle_only);
            }
            if let Some(style_node) = &item.style {
                grid_item = apply_style(grid_item, style_node, cx);
            }
            self.release_120.active_grid = Some((state.clone(), item_id));
            if let Some(content) = &item.content {
                grid_item = grid_item.child(self.render_node(
                    content,
                    &format!("{path}-item-{idx}"),
                    window,
                    cx,
                ));
            } else if !item.children.is_empty() {
                for (ci, child) in item.children.iter().enumerate() {
                    grid_item = grid_item.child(self.render_node(
                        child,
                        &format!("{path}-item-{idx}-{ci}"),
                        window,
                        cx,
                    ));
                }
            } else if let Some(label) = item.label.clone().or_else(|| item.text.clone()) {
                grid_item = grid_item.child(div().child(label));
            }
            layout = layout.item(grid_item);
        }
        self.release_120.active_grid = prev_active;

        apply_style(layout, node, cx).into_any_element()
    }

    fn render_grid_drag_handle(
        &mut self,
        node: &Node,
        path: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let resolved = if let (Some(grid_id), Some(item_id)) = (&node.grid_id, &node.item_id) {
            self.release_120
                .grids
                .get(grid_id)
                .map(|slot| (slot.state.clone(), item_id.clone()))
        } else {
            self.release_120.active_grid.clone()
        };

        let children = self.render_children(node, path, window, cx);
        if let Some((state, item_id)) = resolved {
            let mut handle = grid_drag_handle(&state, item_id);
            if let Some(text) = node.text.clone() {
                handle = handle.child(text);
            }
            handle = handle.children(children);
            apply_style(handle, node, cx).into_any_element()
        } else {
            let mut fallback = div().id(eid(key));
            if let Some(text) = node.text.clone() {
                fallback = fallback.child(text);
            }
            fallback = fallback.children(children);
            apply_style(fallback, node, cx).into_any_element()
        }
    }

    pub(super) fn render_settings_120(
        &mut self,
        node: &Node,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = if let Some(slot) = self.release_120.settings.get_mut(key) {
            let state = slot.state.clone();
            if slot.query != node.query {
                if let Some(query) = &node.query {
                    let q = query.clone();
                    state.update(cx, |s, cx| {
                        if s.query(cx).as_ref() != q.as_str() {
                            s.set_query(q, window, cx);
                        }
                    });
                }
                slot.query = node.query.clone();
            }
            if slot.reveal != node.reveal_item {
                if let Some(target) = &node.reveal_item {
                    let target = target.clone();
                    state.update(cx, |s, cx| {
                        s.reveal_item(SharedString::from(target), cx);
                    });
                }
                slot.reveal = node.reveal_item.clone();
            }
            state
        } else {
            let state = cx.new(|cx| {
                let mut s = SettingsState::new(window, cx);
                if let Some(index) = node.default_selected_index {
                    s.set_selected_index(
                        gpui_component::setting::SelectIndex {
                            page_ix: index,
                            group_ix: None,
                        },
                        cx,
                    );
                }
                if let Some(query) = &node.query {
                    s.set_query(query.clone(), window, cx);
                }
                if let Some(target) = &node.reveal_item {
                    s.reveal_item(SharedString::from(target.clone()), cx);
                }
                s
            });
            self.release_120.settings.insert(
                key.to_string(),
                SettingsSlot {
                    state: state.clone(),
                    query: node.query.clone(),
                    reveal: node.reveal_item.clone(),
                },
            );
            state
        };

        let settings = extra::build_settings(node, key, &self.cmd_tx)
            .state(&state)
            .searchable(node.searchable);
        viewport_sized(settings, node, 360.0, cx)
    }

    #[cfg(test)]
    pub fn test_grid_state(&self, key: &str) -> Option<Entity<GridLayoutState>> {
        self.release_120.grid_state(key)
    }

    #[cfg(test)]
    pub fn test_settings_state(&self, key: &str) -> Option<Entity<SettingsState>> {
        self.release_120.settings_state(key)
    }

    #[cfg(test)]
    pub fn test_table_entity(&self, key: &str) -> Option<Entity<TableState<RowTableDelegate>>> {
        self.tables.get(key).map(|slot| slot.state.clone())
    }

    #[cfg(test)]
    pub fn test_list_entity(&self, key: &str) -> Option<Entity<ListState<RowListDelegate>>> {
        self.lists.get(key).map(|slot| slot.state.clone())
    }

    #[cfg(test)]
    pub fn test_tree_entity(&self, key: &str) -> Option<Entity<TreeState>> {
        self.trees.get(key).map(|slot| slot.state.clone())
    }
}

fn render_live_region(node: &Node, key: &str, cx: &App) -> AnyElement {
    let text = node.text.clone().unwrap_or_default();
    let mut region = LiveRegion::new(eid(key), text);
    if node.assertive == Some(true)
        || node
            .variant
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("assertive"))
    {
        region = region.assertive();
    }
    apply_style(region, node, cx).into_any_element()
}
