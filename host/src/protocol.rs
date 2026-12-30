use gpui_component::theme::ThemeSet;
use gpui_kit::component as gpui_component;
use serde::Deserialize;
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};

/// A zero port in the ready message means the app does not expose nREPL.
pub fn nrepl_status(port: u16) -> String {
    if port == 0 {
        "nREPL=disabled".into()
    } else {
        format!("nREPL=127.0.0.1:{port}")
    }
}

/// A number, or a linear interpolation of Kit `NavPage::progress()` (`0..=1`).
///
/// `{from, to}` is `from + (to - from) * progress`, the data form of the
/// showcase `1.0 - page.progress()` / `page.progress()` offsets.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum NavScalar {
    Const(f32),
    Lerp { from: f32, to: f32 },
}

impl NavScalar {
    pub fn resolve(&self, progress: f32) -> f32 {
        match self {
            Self::Const(value) => *value,
            Self::Lerp { from, to } => from + (to - from) * progress,
        }
    }
}

/// Styled vocabulary shared with ordinary clj-gpui nodes (`apply_styled`).
/// Flattened onto a NavStack item spec / match arm so recipes do not grow
/// a second paint path. Not a full `Node` (that would recurse through
/// `Node.item`).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, rename_all = "kebab-case")]
pub struct StyledKeys {
    pub gap: Option<f32>,
    pub padding: Option<f32>,
    pub font_size: Option<f32>,
    pub font_family: Option<String>,
    pub font_weight: Option<String>,
    pub color: Option<String>,
    pub bg: Option<String>,
    pub border: Option<String>,
    pub border_bottom: Option<String>,
    /// Omitted vs explicit `false` so a match arm can disable a base `true`.
    pub strikethrough: Option<bool>,
    pub shadow: Option<bool>,
    pub align: Option<String>,
    pub justify: Option<String>,
    /// Flex layout wrapping: wrap, wrap-reverse, or nowrap.
    #[serde(default, rename = "flex-wrap")]
    pub flex_wrap: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub size: Option<f32>,
    pub flex: Option<f32>,
    /// GPUI `truncate()`: overflow hidden + nowrap + end ellipsis.
    /// Not AvatarGroup `:ellipsis`.
    pub truncate: Option<bool>,
    /// GPUI whitespace: `nowrap` / `normal`.
    pub whitespace: Option<String>,
    /// GPUI text overflow: `ellipsis` / `ellipsis-start` / `ellipsis-middle`.
    pub text_overflow: Option<String>,
    /// GPUI `line_clamp`. Also overflow-hidden.
    pub line_clamp: Option<f32>,
    /// CSS-like overflow. `hidden` clips. Same key NavStack already used.
    pub overflow: Option<String>,
    pub overflow_hidden: Option<bool>,
}

impl StyledKeys {
    pub fn to_node(&self) -> Node {
        Node {
            gap: self.gap,
            padding: self.padding,
            font_size: self.font_size,
            font_family: self.font_family.clone(),
            font_weight: self.font_weight.clone(),
            color: self.color.clone(),
            bg: self.bg.clone(),
            border: self.border.clone(),
            border_bottom: self.border_bottom.clone(),
            strikethrough: self.strikethrough.unwrap_or(false),
            shadow: self.shadow.unwrap_or(false),
            align: self.align.clone(),
            justify: self.justify.clone(),
            flex_wrap: self.flex_wrap.clone(),
            width: self.width,
            height: self.height,
            size: self.size,
            flex: self.flex,
            truncate: self.truncate.unwrap_or(false),
            whitespace: self.whitespace.clone(),
            text_overflow: self.text_overflow.clone(),
            line_clamp: self.line_clamp,
            overflow: self.overflow.clone(),
            overflow_hidden: self.overflow_hidden.unwrap_or(false),
            ..Node::default()
        }
    }
}

/// One Kit `item` match arm. Omitted `phase` / `operation` / `index` match
/// any. `operation` is a name (`push` / `pop` / `replace` / `none`) or an
/// array of names. `none` is a settled page (`operation()` is `None`).
/// Remaining keys are the ordinary clj-gpui Styled vocabulary (`padding`,
/// `bg`, `color`, …) applied through `mapping::apply_styled`.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct NavItemCase {
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub operation: Option<Value>,
    #[serde(default)]
    pub index: Option<f32>,
    #[serde(default)]
    pub left: Option<NavScalar>,
    #[serde(default)]
    pub opacity: Option<NavScalar>,
    #[serde(flatten)]
    pub style: StyledKeys,
}

/// Host-side Kit `NavStack::item` recipe. Styled keys on the spec apply to
/// every mounted page; `match` arms overlay the first hit. `left` /
/// `opacity` are relative offset / alpha (number or `{from, to}` lerp by
/// eased `progress()`).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct NavItemSpec {
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub operation: Option<Value>,
    #[serde(default)]
    pub index: Option<f32>,
    #[serde(default)]
    pub left: Option<NavScalar>,
    #[serde(default)]
    pub opacity: Option<NavScalar>,
    #[serde(default, rename = "match")]
    pub cases: Vec<NavItemCase>,
    #[serde(flatten)]
    pub style: StyledKeys,
}

/// Wire `item`: `"slide"`, `false` (dropped Clojure fn), a match-arm array,
/// or a spec object. Presence of this field (including `false` / unknown
/// names) suppresses `transition-style`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum NavItemWire {
    Named(String),
    Flag(bool),
    Cases(Vec<NavItemCase>),
    Spec(Box<NavItemSpec>),
}

pub const PROTOCOL_VERSION: u64 = 11;

/// Host → Clojure `callback` request. `value` is omitted when `None`.
/// JSON `null` is `Some(Value::Null)` so Clojure can call `(f nil)`.
///
/// `defer_render` is set on every item of a multi-callback native action,
/// including the last. Clojure keeps the callback transaction open so an
/// r/atom watch cannot enqueue `request-render` (and reset ids) before
/// the remaining callbacks run — or in the gap before the following
/// `"render"` RPC, which is what clears the hold. Singles omit the flag.
pub fn callback_request(callback_id: impl Into<String>, value: Option<Value>) -> Value {
    callback_rpc(callback_id, value, false)
}

pub fn callback_rpc(
    callback_id: impl Into<String>,
    value: Option<Value>,
    defer_render: bool,
) -> Value {
    let mut request = json!({
        "op": "callback",
        "callback-id": callback_id.into()
    });
    if let Some(value) = value {
        request["value"] = value;
    }
    if defer_render {
        request["defer-render"] = json!(true);
    }
    request
}

/// One Clojure callback captured for a native user action.
#[derive(Debug, Clone, PartialEq)]
pub struct CallbackCall {
    pub id: String,
    pub value: Option<Value>,
}

impl CallbackCall {
    pub fn fire(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            value: None,
        }
    }

    pub fn with_value(id: impl Into<String>, value: Value) -> Self {
        Self {
            id: id.into(),
            value: Some(value),
        }
    }
}

/// `true` on every callback RPC in a multi-callback batch, including the
/// last. A following `"render"` RPC clears Clojure's hold. A single
/// callback keeps the previous one-RPC contract (no `defer-render`).
pub fn defer_render_flags(count: usize) -> Vec<bool> {
    vec![count > 1; count]
}

pub fn send_callbacks(tx: &std::sync::mpsc::Sender<Cmd>, calls: Vec<CallbackCall>) {
    send_callbacks_seq(tx, calls, None);
}

pub fn send_callbacks_seq(
    tx: &std::sync::mpsc::Sender<Cmd>,
    calls: Vec<CallbackCall>,
    seq: Option<u64>,
) {
    let calls: Vec<CallbackCall> = calls
        .into_iter()
        .filter(|call| !call.id.is_empty())
        .collect();
    match calls.len() {
        0 => {}
        1 => {
            let call = calls.into_iter().next().unwrap();
            let _ = tx.send(Cmd::Callback {
                id: call.id,
                value: call.value,
                seq,
            });
        }
        _ => {
            let _ = tx.send(Cmd::CallbackBatch {
                callbacks: calls,
                seq,
            });
        }
    }
}

/// List click / Enter: `:on-change` then `:on-confirm`, same row id.
pub fn list_activation_calls(
    on_change: Option<String>,
    on_confirm: Option<String>,
    row_id: impl Into<String>,
) -> Vec<CallbackCall> {
    let row_id = row_id.into();
    let mut calls = Vec::new();
    if let Some(id) = on_change {
        calls.push(CallbackCall::with_value(id, json!(row_id.clone())));
    }
    if let Some(id) = on_confirm {
        calls.push(CallbackCall::with_value(id, json!(row_id)));
    }
    calls
}

/// Table double-click: `:on-change` then `:on-confirm`, same payload.
/// Row id string, or a cell map `{"row","col"}` when `cell-selectable`.
pub fn table_activation_calls(
    on_change: Option<String>,
    on_confirm: Option<String>,
    payload: impl Into<Value>,
) -> Vec<CallbackCall> {
    let payload = payload.into();
    let mut calls = Vec::new();
    if let Some(id) = on_change {
        calls.push(CallbackCall::with_value(id, payload.clone()));
    }
    if let Some(id) = on_confirm {
        calls.push(CallbackCall::with_value(id, payload));
    }
    calls
}

pub fn table_cell_payload(row_id: impl Into<String>, col_id: impl Into<String>) -> Value {
    json!({"row": row_id.into(), "col": col_id.into()})
}

pub fn table_dump_payload(headers: Vec<String>, rows: Vec<Vec<String>>) -> Value {
    json!({"headers": headers, "rows": rows})
}

/// Combobox pick / popover close: `:on-change` then `:on-confirm`, same
/// payload (one id, a JSON array when `:multiple`, or `null`).
pub fn combobox_activation_calls(
    on_change: Option<String>,
    on_confirm: Option<String>,
    payload: Value,
) -> Vec<CallbackCall> {
    let mut calls = Vec::new();
    if let Some(id) = on_change {
        calls.push(CallbackCall::with_value(id, payload.clone()));
    }
    if let Some(id) = on_confirm {
        calls.push(CallbackCall::with_value(id, payload));
    }
    calls
}

/// Coalesce gpui-component 0.5.1 table `SelectRow` + optional
/// `DoubleClickedRow` from one `on_row_left_click`.
///
/// Crate order in `TableState::on_row_left_click`:
/// `set_selected_row` (always `cx.emit(SelectRow)` then `cx.notify()`),
/// then if `click_count() == 2`, `cx.emit(DoubleClickedRow)`.
/// `Context::emit` only queues `Effect::Emit`; subscribers run later in
/// `flush_effects` FIFO. After that call returns the queue is:
/// `Emit(SelectRow)`, `Notify`, then maybe `Emit(DoubleClickedRow)`.
///
/// The host records the select and schedules `Effect::Defer` (`cx.defer_in`)
/// to flush a lone `:on-change`. Defer is pushed behind those already-queued
/// emits, so a same-click `DoubleClickedRow` runs first, consumes the
/// pending row, and sends one `:on-change` + `:on-confirm` batch. A
/// count-1 click has no second emit; the deferred flush sends `:on-change`.
/// No timers, sleeps, or debounce windows.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TableClickCoalesce {
    pending_row: Option<usize>,
    pending_cell: Option<(usize, usize)>,
    flush_scheduled: bool,
}

impl TableClickCoalesce {
    /// Returns whether the caller should schedule a deferred single-select
    /// flush. `false` when suppressed or a flush is already pending.
    pub fn on_select_row(&mut self, row_ix: usize, suppress: bool) -> bool {
        if suppress {
            self.pending_row = None;
            self.pending_cell = None;
            return false;
        }
        self.pending_cell = None;
        self.pending_row = Some(row_ix);
        if self.flush_scheduled {
            return false;
        }
        self.flush_scheduled = true;
        true
    }

    pub fn on_select_cell(&mut self, row_ix: usize, col_ix: usize, suppress: bool) -> bool {
        if suppress {
            self.pending_row = None;
            self.pending_cell = None;
            return false;
        }
        self.pending_row = None;
        self.pending_cell = Some((row_ix, col_ix));
        if self.flush_scheduled {
            return false;
        }
        self.flush_scheduled = true;
        true
    }

    /// `true` when `SelectRow` for this row is already pending, so the
    /// activation batch should include `:on-change`. Consumes the pending
    /// row so the deferred single-select flush is a no-op. A double-click
    /// for a different row leaves the pending select in place.
    pub fn on_double_clicked_row(&mut self, row_ix: usize) -> bool {
        if self.pending_row == Some(row_ix) {
            self.pending_row = None;
            true
        } else {
            false
        }
    }

    pub fn on_double_clicked_cell(&mut self, row_ix: usize, col_ix: usize) -> bool {
        if self.pending_cell == Some((row_ix, col_ix)) {
            self.pending_cell = None;
            true
        } else {
            false
        }
    }

    /// Pending row or cell from this effect cycle. Prefer cell when both
    /// were recorded (cell click clears the row).
    pub fn take_pending(&mut self) -> Option<TablePendingSelect> {
        self.flush_scheduled = false;
        if let Some((row, col)) = self.pending_cell.take() {
            self.pending_row = None;
            Some(TablePendingSelect::Cell { row, col })
        } else {
            self.pending_row.take().map(TablePendingSelect::Row)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TablePendingSelect {
    Row(usize),
    Cell { row: usize, col: usize },
}

/// Coalesce Kit `ComboboxEvent::Change` + optional `ComboboxEvent::Confirm`
/// from one user action.
///
/// Single-select pick: Kit emits Change then Confirm from the same
/// `toggle` (`should_close = changed && !multiple`). `Context::emit`
/// only queues `Effect::Emit`; subscribers run later in `flush_effects`
/// FIFO. Record Change and schedule `Effect::Defer` (`cx.defer_in`) to
/// flush a lone `:on-change`. Defer is pushed behind those already-queued
/// emits, so a same-action Confirm runs first, consumes the pending
/// payload, and sends one `:on-change` + `:on-confirm` batch. Confirm
/// without Change (dismiss / close) has no pending payload. Multiple
/// mode Change (popover stays open) has no same-tick Confirm; the
/// deferred flush sends `:on-change` alone.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ComboboxActivationCoalesce {
    pending: Option<Value>,
    flush_scheduled: bool,
}

impl ComboboxActivationCoalesce {
    /// Returns whether the caller should schedule a deferred change-only
    /// flush. `false` when a flush is already pending.
    pub fn on_change(&mut self, payload: Value) -> bool {
        self.pending = Some(payload);
        if self.flush_scheduled {
            return false;
        }
        self.flush_scheduled = true;
        true
    }

    /// Consumes a pending Change so the deferred flush is a no-op. The
    /// returned payload (when present) is `:on-change` in the Confirm batch.
    pub fn on_confirm(&mut self) -> Option<Value> {
        self.pending.take()
    }

    pub fn take_pending_change(&mut self) -> Option<Value> {
        self.flush_scheduled = false;
        self.pending.take()
    }
}

/// Coalesce `InputEvent::Change` across one GPUI effect flush **and**
/// across the Clojure callback round-trip.
///
/// gpui-component `InputState::undo` / `redo` applies every history item
/// in a version group, and each `replace_text_in_range` emits `Change`.
/// Fast typing does the same across consecutive frames. Sending one
/// `Cmd::Callback` per emit lets the bridge `export-tree` after the
/// first, so later callbacks are unknown ids (`cb-N` is monotonic).
///
/// Record the latest value, schedule at most one deferred flush, and
/// after that send stay `in_flight` until the next tree assigns a new
/// `:on-change` id. Further edits only update `pending`; the refreshed
/// id flushes the final string. Same idea as `TableClickCoalesce`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InputChangeCoalesce {
    pending: Option<String>,
    flush_scheduled: bool,
    in_flight: bool,
}

impl InputChangeCoalesce {
    /// Returns whether the caller should schedule a deferred flush.
    pub fn on_change(&mut self, value: String) -> bool {
        self.pending = Some(value);
        if self.flush_scheduled || self.in_flight {
            return false;
        }
        self.flush_scheduled = true;
        true
    }

    /// Take the value to send. Marks the slot in-flight so another
    /// callback is not scheduled until `on_ids_refreshed`.
    pub fn take_pending(&mut self) -> Option<String> {
        self.flush_scheduled = false;
        let value = self.pending.take()?;
        self.in_flight = true;
        Some(value)
    }

    /// New export assigned a fresh `:on-change` id. Returns whether to
    /// schedule a flush for edits that arrived during the round-trip.
    pub fn on_ids_refreshed(&mut self) -> bool {
        self.in_flight = false;
        if self.pending.is_some() && !self.flush_scheduled {
            self.flush_scheduled = true;
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.pending = None;
        self.flush_scheduled = false;
        self.in_flight = false;
    }
}

/// Coalesce Kit `SliderEvent::Change` and `Release` within one GPUI effect.
/// Cross-round-trip serialization belongs to `CallbackQueue`, which keeps
/// semantic slider gestures until it can resolve the installed tree's ids.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SliderEventCoalesce {
    pending_change: Option<Value>,
    pending_release: Option<Value>,
    flush_scheduled: bool,
}

impl SliderEventCoalesce {
    /// Returns whether the caller should schedule a deferred flush.
    pub fn on_change(&mut self, payload: Value) -> bool {
        self.pending_change = Some(payload);
        self.schedule_if_idle()
    }

    /// Returns whether the caller should schedule a deferred flush.
    pub fn on_release(&mut self, payload: Value) -> bool {
        self.pending_release = Some(payload);
        self.schedule_if_idle()
    }

    fn schedule_if_idle(&mut self) -> bool {
        if self.flush_scheduled {
            return false;
        }
        self.flush_scheduled = true;
        true
    }

    /// Drain the latest payloads into a semantic queued gesture.
    pub fn take_pending(&mut self) -> (Option<Value>, Option<Value>) {
        self.flush_scheduled = false;
        (self.pending_change.take(), self.pending_release.take())
    }
}

/// Slider `:on-change` then `:on-release` when both fired for one gesture.
pub fn slider_event_calls(
    on_change: Option<String>,
    on_release: Option<String>,
    change: Option<Value>,
    release: Option<Value>,
) -> Vec<CallbackCall> {
    let mut calls = Vec::new();
    if let (Some(id), Some(payload)) = (on_change, change) {
        calls.push(CallbackCall::with_value(id, payload));
    }
    if let (Some(id), Some(payload)) = (on_release, release) {
        calls.push(CallbackCall::with_value(id, payload));
    }
    calls
}

/// Parent selection payload for menus / NativeMenu / Command.
///
/// A one-element path is the leaf id (flat item). Nested submenu /
/// Command-group leaves send the full semantic path so duplicate leaf
/// ids (`file/open` vs `project/open`) round-trip through controlled
/// `:selected` / `:on-select`.
pub fn menu_selection_payload(item_path: &[String]) -> Value {
    match item_path {
        [id] => json!(id),
        path => json!(path),
    }
}

/// Menu row: item `:on-click` (0-arg) then menu `:on-change` (leaf id
/// or nested path; see [`menu_selection_payload`]).
pub fn menu_selection_calls(
    item_click: Option<String>,
    on_change: Option<String>,
    item_path: &[String],
) -> Vec<CallbackCall> {
    let mut calls = Vec::new();
    if let Some(id) = item_click {
        calls.push(CallbackCall::fire(id));
    }
    if let Some(id) = on_change {
        calls.push(CallbackCall::with_value(
            id,
            menu_selection_payload(item_path),
        ));
    }
    calls
}

/// Dialog OK or Cancel chain flushed from `on_close`.
/// OK: on-ok, on-close, on-open-change false.
/// Cancel: on-cancel, on-close, on-open-change false.
///
/// Overlay accumulates the same order from crate `on_ok`/`on_cancel` then
/// `on_close`; this helper is the documented sequence for tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn dialog_action_calls(
    first: Option<String>,
    on_close: Option<String>,
    on_open_change: Option<String>,
) -> Vec<CallbackCall> {
    let mut calls = Vec::new();
    if let Some(id) = first {
        calls.push(CallbackCall::fire(id));
    }
    if let Some(id) = on_close {
        calls.push(CallbackCall::fire(id));
    }
    if let Some(id) = on_open_change {
        calls.push(CallbackCall::with_value(id, json!(false)));
    }
    calls
}

/// One DataTable cell. A JSON string is text; a JSON object is a
/// supported RenderOnce node forwarded to Kit `TableDelegate::render_td`
/// (progress, tag, badge, avatar, stacks, … — not input / editor /
/// list / data-table). Numbers / bools / null stringify so a skipped
/// Clojure helper still deserializes.
#[derive(Debug, Clone, PartialEq)]
pub enum TableCell {
    Text(String),
    Node(Box<Node>),
}

impl Default for TableCell {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl TableCell {
    pub fn text(s: impl Into<String>) -> Self {
        Self::Text(s.into())
    }

    /// Kit `cell_text` / `TableState::dump` payload for this cell.
    pub fn export_text(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Node(n) => table_cell_node_text(n),
        }
    }

    pub fn matches_text(&self, needle: &str) -> bool {
        match self {
            Self::Text(s) => s.contains(needle),
            Self::Node(n) => {
                n.contains_text(needle) || n.string_value().is_some_and(|s| s.contains(needle))
            }
        }
    }

    #[cfg(test)]
    pub fn as_node(&self) -> Option<&Node> {
        match self {
            Self::Node(n) => Some(n),
            Self::Text(_) => None,
        }
    }
}

fn table_cell_node_text(n: &Node) -> String {
    if let Some(text) = n.text.as_deref().filter(|s| !s.is_empty()) {
        return text.to_string();
    }
    if let Some(title) = n.title.as_deref().filter(|s| !s.is_empty()) {
        return title.to_string();
    }
    match n.value.as_ref() {
        Some(Value::String(s)) if !s.is_empty() => return s.clone(),
        Some(Value::Number(num)) => return num.to_string(),
        Some(Value::Bool(b)) => return b.to_string(),
        _ => {}
    }
    n.children
        .iter()
        .map(table_cell_node_text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl From<String> for TableCell {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

impl From<&str> for TableCell {
    fn from(s: &str) -> Self {
        Self::Text(s.to_string())
    }
}

impl Hash for TableCell {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Text(s) => {
                0u8.hash(state);
                s.hash(state);
            }
            Self::Node(n) => {
                1u8.hash(state);
                format!("{n:?}").hash(state);
            }
        }
    }
}

impl<'de> Deserialize<'de> for TableCell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        match value {
            Value::Null => Ok(Self::Text(String::new())),
            Value::String(s) => Ok(Self::Text(s)),
            Value::Number(n) => Ok(Self::Text(n.to_string())),
            Value::Bool(b) => Ok(Self::Text(b.to_string())),
            Value::Array(_) => Ok(Self::Text(value.to_string())),
            Value::Object(_) => serde_json::from_value::<Node>(value)
                .map(|node| Self::Node(Box::new(node)))
                .map_err(serde::de::Error::custom),
        }
    }
}

/// Collection item for radios, select, tabs, breadcrumbs, accordion, etc.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct Item {
    #[serde(default, rename = "tooltip-title")]
    pub tooltip_title: Option<String>,
    #[serde(default, rename = "tooltip-value")]
    pub tooltip_value: Option<Value>,
    #[serde(default, rename = "tooltip-value-color")]
    pub tooltip_value_color: Option<Value>,
    #[serde(default, rename = "tooltip-content")]
    pub tooltip_content: Option<Box<Node>>,
    #[serde(default, rename = "label-color")]
    pub label_color: Option<String>,
    #[serde(default, rename = "accessibility-label")]
    pub accessibility_label: Option<String>,
    #[serde(default, rename = "source-range")]
    pub source_range: Option<[usize; 2]>,
    #[serde(default, rename = "source-pattern")]
    pub source_pattern: Option<String>,
    #[serde(default)]
    pub baseline: Option<f32>,
    #[serde(default)]
    pub href: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub resettable: Option<bool>,
    #[serde(default)]
    pub dirty: Option<bool>,
    #[serde(default)]
    pub scrollable: Option<bool>,
    #[serde(default)]
    pub orientation: Option<String>,
    #[serde(default, rename = "default-value")]
    pub default_value: Option<Value>,
    #[serde(default, rename = "on-reset")]
    pub on_reset: Option<String>,

    #[serde(default, rename = "title-bar")]
    pub title_bar: Option<bool>,
    #[serde(default, rename = "inner-padding")]
    pub inner_padding: Option<bool>,
    #[serde(default, rename = "closable")]
    pub closable: Option<bool>,
    #[serde(default, rename = "zoomable")]
    pub zoomable: Option<bool>,
    #[serde(default, rename = "visible")]
    pub visible: Option<bool>,
    #[serde(default, rename = "tab-name")]
    pub tab_name: Option<String>,
    #[serde(default, rename = "zoom-control")]
    pub zoom_control: Option<String>,

    #[serde(default, rename = "default-open")]
    pub default_open: Option<bool>,
    #[serde(default, rename = "click-to-open")]
    pub click_to_open: Option<bool>,
    #[serde(default, rename = "click-to-toggle")]
    pub click_to_toggle: Option<bool>,
    #[serde(default)]
    pub suffix: Option<Content>,

    #[serde(default, rename = "display-content")]
    pub display_content: Option<Box<Node>>,
    #[serde(default, rename = "title-style")]
    pub title_style: Option<Box<Node>>,
    #[serde(default, rename = "content-style")]
    pub content_style: Option<Box<Node>>,
    #[serde(default, rename = "hover-style")]
    pub hover_style: Option<Box<Node>>,
    #[serde(default, rename = "header")]
    pub header: Option<Box<Node>>,
    #[serde(default, rename = "footer")]
    pub footer: Option<Box<Node>>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    /// Select: string form of `SelectItem::display_title` (custom
    /// `AnyElement` display is not wrapped). Omitted falls back to `label`.
    /// Bar points: Kit `BarChart::label` text; empty/omitted formats the value.
    #[serde(default)]
    pub display: Option<String>,
    #[serde(default)]
    pub children: Vec<Node>,
    #[serde(default)]
    pub content: Option<Box<Node>>,
    #[serde(default, rename = "on-click")]
    pub on_click: Option<String>,
    /// `description-list` item column span. `0` / omitted is 1.
    /// Declarative `table` shorthand columns may still send this; the
    /// Clojure expander copies it onto the header cell only.
    #[serde(default)]
    pub span: u32,
    /// Nested items for menus, trees, and Select `SelectGroup` sections.
    #[serde(default)]
    pub items: Vec<Item>,
    /// Table row cells (string or a supported RenderOnce node per column).
    /// Empty falls back to `label`.
    #[serde(default)]
    pub cells: Vec<TableCell>,
    /// Menu separator row. Also accepted as id `"-"`.
    #[serde(default)]
    pub separator: bool,
    /// Table column width in pixels; tree/menu unused.
    #[serde(default)]
    pub width: Option<f32>,
    /// Table column / cell text alignment (`start` / `center` / `end`).
    #[serde(default)]
    pub align: Option<String>,
    /// DataTable column: Kit `Column::selectable`. Omitted is Kit true.
    #[serde(default)]
    pub selectable: Option<bool>,
    /// DataTable column: Kit `Column::sort` (`default` / `asc` / `desc`).
    /// Omitted is not sortable. `true` / `sortable` is `Default`.
    #[serde(default)]
    pub sort: Option<String>,
    /// DataTable column: Kit `Column::fixed`. `left` / `true` pins left.
    #[serde(default)]
    pub fixed: Option<String>,
    /// DataTable column: Kit `Column::resizable`. Omitted is Kit true.
    #[serde(default)]
    pub resizable: Option<bool>,
    /// DataTable column: Kit `Column::movable`. Omitted is Kit true.
    #[serde(default)]
    pub movable: Option<bool>,
    /// DataTable column: Kit `Column::min_width` in pixels.
    #[serde(default, rename = "min-width")]
    pub min_width: Option<f32>,
    /// DataTable column: Kit `Column::max_width` in pixels.
    #[serde(default, rename = "max-width")]
    pub max_width: Option<f32>,
    /// Menu item check mark; tree unused.
    #[serde(default)]
    pub checked: Option<bool>,
    /// Menu item icon (kebab name).
    #[serde(default)]
    pub icon: Option<String>,
    /// UTF-8 SVG source for item icon slots. Explicit SVG wins over `icon`.
    #[serde(default, rename = "icon-svg")]
    pub icon_svg: Option<String>,
    /// Sidebar menu-item container style using the ordinary node style vocabulary.
    #[serde(default)]
    pub style: Option<Box<Node>>,
    /// Sidebar label-only style, kept separate from the item container.
    #[serde(default, rename = "label-style")]
    pub label_style: Option<Box<Node>>,
    /// Command palette extra search terms (Kit `CommandItem::keywords`).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Tree item expanded on first paint.
    #[serde(default)]
    pub expanded: bool,
    /// Chart y / settings field / numeric cell. JSON number, string, or bool.
    #[serde(default)]
    pub value: Option<Value>,
    /// Virtual-list row height in pixels.
    #[serde(default)]
    pub height: Option<f32>,
    /// Dock panel side: `left`, `right`, `bottom`, `center`.
    #[serde(default)]
    pub side: Option<String>,
    /// Settings field type (`switch`, `input`, `number`, `dropdown`).
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub step: Option<f32>,
    /// Chart item fill (hex). Bar / pie / sankey node.
    #[serde(default)]
    pub color: Option<String>,
    /// Radar series values when a dimension has more than one number.
    /// A JSON array on `value` is also accepted.
    #[serde(default)]
    pub values: Option<Value>,
    /// Candlestick OHLC. Omitted on other items.
    #[serde(default)]
    pub open: Option<f32>,
    #[serde(default)]
    pub high: Option<f32>,
    #[serde(default)]
    pub low: Option<f32>,
    #[serde(default)]
    pub close: Option<f32>,
    /// Sankey link endpoints (node id or label).
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    /// Area / radar series fill (hex string). Bar points may send Kit
    /// `BarChart::fill`: a hex string or `{stops, space, angle}` with
    /// exactly two stops. `angle` is bar-local; `space: chart` ignores it.
    #[serde(default)]
    pub fill: Option<Value>,
    /// Area / radar series stroke (hex). `:color` is the same stroke when `stroke` is omitted.
    #[serde(default)]
    pub stroke: Option<String>,
    /// Line / area series stroke style: `natural`, `linear`, `step-after`.
    #[serde(default, rename = "stroke-style")]
    pub stroke_style: Option<String>,
    /// Pie per-slice inner radius (pixels). Kit `inner_radius_fn` from this value.
    #[serde(default, rename = "inner-radius")]
    pub inner_radius: Option<f32>,
    /// Pie per-slice outer radius (pixels). Kit `outer_radius_fn` from this value.
    #[serde(default, rename = "outer-radius")]
    pub outer_radius: Option<f32>,
    /// Sankey custom label lines. When any node sets this, Kit `.labels()` wins.
    #[serde(default, rename = "label-lines")]
    pub label_lines: Vec<ChartLabelLine>,
    /// ScatterChart x coordinate.
    #[serde(default)]
    pub x: Option<f64>,
    /// GridLayout area geometry (0-based cell coordinates and spans).
    #[serde(default)]
    pub col: Option<usize>,
    #[serde(default)]
    pub row: Option<usize>,
    #[serde(default, rename = "col-span")]
    pub col_span: Option<usize>,
    #[serde(default, rename = "row-span")]
    pub row_span: Option<usize>,
    #[serde(default, rename = "min-col-span")]
    pub min_col_span: Option<usize>,
    #[serde(default, rename = "min-row-span")]
    pub min_row_span: Option<usize>,
    #[serde(default, rename = "max-col-span")]
    pub max_col_span: Option<usize>,
    #[serde(default, rename = "max-row-span")]
    pub max_row_span: Option<usize>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default, rename = "drag-handle-only")]
    pub drag_handle_only: Option<bool>,
    /// PopupMenuItem: destructive action styling.
    #[serde(default)]
    pub danger: Option<bool>,
    /// Settings: optional SettingSection heading for grouping pages.
    #[serde(default)]
    pub section: Option<String>,
}

/// One line of a custom Sankey node label (`SankeyLabel`).
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct ChartLabelLine {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default, rename = "font-size")]
    pub font_size: Option<f32>,
}

impl Item {
    pub fn id_or_label(&self) -> String {
        self.id
            .clone()
            .or_else(|| self.label.clone())
            .or_else(|| self.text.clone())
            .unwrap_or_default()
    }

    pub fn label_or_id(&self) -> String {
        self.label
            .clone()
            .or_else(|| self.text.clone())
            .or_else(|| self.id.clone())
            .unwrap_or_default()
    }

    pub fn is_separator(&self) -> bool {
        self.separator
            || self.id.as_deref() == Some("-")
            || self.label.as_deref() == Some("-")
            || self.text.as_deref() == Some("-")
    }

    /// Area-series hex, or a bar point's solid `fill` string.
    pub fn fill_hex(&self) -> Option<&str> {
        self.fill.as_ref().and_then(Value::as_str)
    }

    pub fn number_value(&self) -> Option<f32> {
        match &self.value {
            Some(Value::Number(n)) => n.as_f64().map(|n| n as f32),
            Some(Value::String(s)) => s.parse().ok(),
            _ => self.text.as_deref().and_then(|s| s.parse().ok()),
        }
    }

    pub fn string_value(&self) -> Option<String> {
        match &self.value {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            Some(Value::Bool(b)) => Some(b.to_string()),
            Some(Value::Null) | None => self.text.clone(),
            Some(other) => Some(other.to_string()),
        }
    }
}

/// Declarative equivalent of Kit's string-or-IntoElement slots.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Content {
    Text(String),
    Node(Box<Node>),
}
impl From<String> for Content {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<&str> for Content {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}
impl std::ops::Deref for Content {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Node(node) => node.text.as_deref().unwrap_or(""),
        }
    }
}
impl Content {
    pub fn at(&self, path: String) -> Self {
        match self {
            Self::Text(_) => self.clone(),
            Self::Node(node) => {
                let mut node = node.clone();
                if node.render_path.is_none() {
                    node.render_path = Some(path);
                }
                Self::Node(node)
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Text(text) if text.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct Node {
    // --- Kit 1.0–1.2 additions ---
    #[serde(default, rename = "accessibility-id")]
    pub accessibility_id: Option<String>,
    #[serde(default, rename = "layout-direction")]
    pub layout_direction: Option<String>,
    #[serde(default, rename = "reduce-motion")]
    pub reduce_motion: Option<String>,
    #[serde(default, rename = "popups-beyond-window")]
    pub popups_beyond_window: Option<bool>,
    #[serde(default, rename = "window-menu")]
    pub window_menu: Option<String>,
    #[serde(default)]
    pub compaction: Option<String>,
    #[serde(default)]
    pub draggable: Option<bool>,
    #[serde(default, rename = "prevent-collision")]
    pub prevent_collision: Option<bool>,
    #[serde(default)]
    pub reflow: Option<usize>,
    #[serde(default, rename = "grid-id")]
    pub grid_id: Option<String>,
    #[serde(default, rename = "item-id")]
    pub item_id: Option<String>,
    #[serde(default)]
    pub assertive: Option<bool>,
    #[serde(default, rename = "start-angle")]
    pub start_angle: Option<f32>,
    #[serde(default, rename = "end-angle")]
    pub end_angle: Option<f32>,
    #[serde(default)]
    pub track: Option<bool>,
    #[serde(default, rename = "x-domain")]
    pub x_domain: Option<[f64; 2]>,
    #[serde(default, rename = "inner-radius-ratio")]
    pub inner_radius_ratio: Option<f32>,
    #[serde(default, rename = "multi-sort")]
    pub multi_sort: Option<bool>,
    #[serde(default, rename = "frozen-rows")]
    pub frozen_rows: Option<usize>,
    #[serde(default, rename = "scrollbar-mode")]
    pub scrollbar_mode: Option<String>,
    #[serde(default, rename = "on-reorder")]
    pub on_reorder: Option<String>,
    #[serde(default)]
    pub indeterminate: Option<bool>,
    #[serde(default)]
    pub single: Option<bool>,
    #[serde(default, rename = "highlight-matches")]
    pub highlight_matches: Option<bool>,
    #[serde(default, rename = "variable-item-height")]
    pub variable_item_height: Option<bool>,
    #[serde(default)]
    pub stepper: Option<bool>,
    #[serde(default, rename = "label-side")]
    pub label_side: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub closable: Option<bool>,
    #[serde(default, rename = "timeout-ms")]
    pub timeout_ms: Option<u64>,
    #[serde(default, rename = "window-controls")]
    pub window_controls: Option<bool>,
    #[serde(default, rename = "match-brackets")]
    pub match_brackets: Option<bool>,
    #[serde(default, rename = "gutter-style")]
    pub gutter_style: Option<Value>,
    #[serde(default, rename = "raw-html")]
    pub raw_html: Option<bool>,
    #[serde(default, rename = "on-task-toggle")]
    pub on_task_toggle: Option<String>,
    #[serde(default, rename = "on-link-hover")]
    pub on_link_hover: Option<String>,
    #[serde(default, rename = "time-zone")]
    pub time_zone: Option<String>,
    #[serde(default, rename = "sticky-header")]
    pub sticky_header: Option<bool>,
    #[serde(default, rename = "split-ratio")]
    pub split_ratio: Option<f32>,
    #[serde(default, rename = "span-highlights")]
    pub span_highlights: Vec<Value>,
    #[serde(default, rename = "on-text-click")]
    pub on_text_click: Option<String>,
    #[serde(default, rename = "on-text-hover")]
    pub on_text_hover: Option<String>,
    #[serde(default, rename = "uniform-item-height")]
    pub uniform_item_height: Option<f32>,
    #[serde(default, rename = "reveal-item")]
    pub reveal_item: Option<String>,
    #[serde(default)]
    pub label: Option<String>,

    #[serde(default, rename = "icon-paths")]
    pub icon_paths: std::collections::HashMap<String, String>,
    #[serde(default, rename = "diff-mode")]
    pub diff_mode: Option<String>,
    #[serde(default, rename = "context-lines")]
    pub context_lines: Option<usize>,
    #[serde(default, rename = "diff-options")]
    pub diff_options: Option<Value>,
    #[serde(default, rename = "diff-action")]
    pub diff_action: Option<Value>,
    #[serde(default, rename = "diff-decorations")]
    pub diff_decorations: Vec<Value>,
    #[serde(default, rename = "speech-id")]
    pub speech_id: Option<String>,
    #[serde(default, rename = "show-when-unsupported")]
    pub show_when_unsupported: Option<bool>,
    #[serde(default, rename = "on-speech")]
    pub on_speech: Option<String>,
    #[serde(default, rename = "on-edits")]
    pub on_edits: Option<String>,
    #[serde(default, rename = "on-token-hover")]
    pub on_token_hover: Option<String>,
    #[serde(default, rename = "on-add-annotation")]
    pub on_add_annotation: Option<String>,
    #[serde(default, rename = "cursor-blink")]
    pub cursor_blink: Option<Value>,
    #[serde(default, rename = "fixed-size")]
    pub fixed_size: Option<bool>,
    #[serde(default, rename = "gutter-decorations")]
    pub gutter_decorations: Vec<Value>,
    #[serde(default, rename = "overview-ruler-decorations")]
    pub overview_ruler_decorations: Vec<Value>,
    #[serde(default, rename = "entrance")]
    pub entrance: Option<String>,
    #[serde(default, rename = "centered")]
    pub centered: Option<bool>,
    #[serde(default, rename = "appear")]
    pub appear: Option<bool>,
    #[serde(default, rename = "appear-key")]
    pub appear_key: Option<String>,

    #[serde(default, rename = "scroll-offset")]
    pub scroll_offset: Option<[f32; 2]>,
    #[serde(default)]
    pub offset: Option<f32>,
    #[serde(default, rename = "time-precision")]
    pub time_precision: Option<String>,
    #[serde(default, rename = "hour-cycle")]
    pub hour_cycle: Option<String>,
    #[serde(default, rename = "default-time")]
    pub default_time: Option<String>,
    #[serde(default, rename = "questions")]
    pub questions: Vec<Value>,
    #[serde(default, rename = "answers")]
    pub answers: Option<Value>,
    #[serde(default, rename = "current-item")]
    pub current_item: Option<String>,
    #[serde(default, rename = "shortcuts")]
    pub shortcuts: Option<String>,
    #[serde(default, rename = "question")]
    pub question: Option<String>,
    #[serde(default, rename = "on-current-change")]
    pub on_current_change: Option<String>,
    #[serde(default, rename = "on-complete")]
    pub on_complete: Option<String>,
    #[serde(default, rename = "on-remove")]
    pub on_remove: Option<String>,
    #[serde(default, rename = "on-retry")]
    pub on_retry: Option<String>,
    #[serde(default, rename = "on-dismiss")]
    pub on_dismiss: Option<String>,
    #[serde(default, rename = "on-token-click")]
    pub on_token_click: Option<String>,
    #[serde(default, rename = "on-content-change")]
    pub on_content_change: Option<String>,
    #[serde(default, rename = "on-reveal")]
    pub on_reveal: Option<String>,
    #[serde(default, rename = "on-text-state")]
    pub on_text_state: Option<String>,
    #[serde(default, rename = "tokens")]
    pub tokens: Vec<Value>,
    #[serde(default, rename = "token-insert")]
    pub token_insert: Option<Value>,
    #[serde(default, rename = "token-style")]
    pub token_style: Option<Box<Node>>,
    #[serde(default, rename = "indicator-style")]
    pub indicator_style: Option<Box<Node>>,
    #[serde(default, rename = "shortcut-style")]
    pub shortcut_style: Option<Box<Node>>,
    #[serde(default, rename = "range-decorations")]
    pub range_decorations: Vec<Value>,
    #[serde(default, rename = "range-highlights")]
    pub range_highlights: Vec<Value>,
    #[serde(default, rename = "reveal-range")]
    pub reveal_range: Option<[usize; 2]>,
    #[serde(default, rename = "reveal-generation")]
    pub reveal_generation: Option<Value>,
    #[serde(default, rename = "questionnaire-action")]
    pub questionnaire_action: Option<Value>,
    #[serde(default, rename = "questionnaire-errors")]
    pub questionnaire_errors: Option<Value>,
    #[serde(default, rename = "progress")]
    pub progress: Option<f32>,
    #[serde(default, rename = "edge-fade")]
    pub edge_fade: Option<String>,
    #[serde(default, rename = "arrow")]
    pub arrow: Option<bool>,
    #[serde(default, rename = "y-axis")]
    pub y_axis: Option<bool>,
    #[serde(default, rename = "grid-dashed")]
    pub grid_dashed: Option<bool>,
    #[serde(default, rename = "y-domain")]
    pub y_domain: Option<[f64; 2]>,
    #[serde(default, rename = "point-count")]
    pub point_count: Option<usize>,
    #[serde(default, rename = "band-count")]
    pub band_count: Option<usize>,
    #[serde(default, rename = "y-tick-count")]
    pub y_tick_count: Option<usize>,
    #[serde(default, rename = "x-tick-count")]
    pub x_tick_count: Option<usize>,
    #[serde(default, rename = "band-tick-count")]
    pub band_tick_count: Option<usize>,
    #[serde(default, rename = "grid-columns")]
    pub grid_columns: Option<usize>,
    #[serde(default, rename = "y-axis-label-placement")]
    pub y_axis_label_placement: Option<String>,
    #[serde(default, rename = "value-axis-label-placement")]
    pub value_axis_label_placement: Option<String>,
    #[serde(default, rename = "y-tick-format")]
    pub y_tick_format: Option<Value>,
    #[serde(default, rename = "value-tick-format")]
    pub value_tick_format: Option<Value>,
    #[serde(default, rename = "reference-lines")]
    pub reference_lines: Vec<f64>,
    #[serde(default, rename = "y-padding")]
    pub y_padding: Option<[f32; 2]>,
    #[serde(default, rename = "padding-inner")]
    pub padding_inner: Option<f32>,
    #[serde(default, rename = "padding-outer")]
    pub padding_outer: Option<f32>,
    #[serde(default, rename = "min-length")]
    pub min_length: Option<f32>,
    #[serde(default, rename = "max-band-width")]
    pub max_band_width: Option<f32>,

    /// Root window's opt-in, application-wide font fallback diagnostics.
    #[serde(default, rename = "on-missing-glyphs")]
    pub on_missing_glyphs: Option<String>,
    #[serde(default, rename = "label-layout")]
    pub label_layout: Option<String>,
    #[serde(default, rename = "initial-content")]
    pub initial_content: Option<Box<Node>>,
    #[serde(default, rename = "icon-transform")]
    pub icon_transform: Option<Value>,
    #[serde(default, rename = "menu-min-w")]
    pub menu_min_w: Option<f32>,
    #[serde(default, rename = "menu-max-w")]
    pub menu_max_w: Option<f32>,
    #[serde(default, rename = "check-side")]
    pub check_side: Option<String>,
    #[serde(default, rename = "external-link-icon")]
    pub external_link_icon: Option<bool>,
    #[serde(default, rename = "dock-layout")]
    pub dock_layout: Option<Value>,
    #[serde(default, rename = "dock-options")]
    pub dock_options: Option<Value>,
    #[serde(default, rename = "on-layout-change")]
    pub on_layout_change: Option<String>,
    #[serde(default, rename = "on-panel-event")]
    pub on_panel_event: Option<String>,
    #[serde(default, rename = "text-style")]
    pub text_style: Option<Value>,
    #[serde(default, rename = "text-motion")]
    pub text_motion: Option<Value>,
    #[serde(default)]
    pub mdx: Option<bool>,
    #[serde(default)]
    pub lsp: Option<Value>,
    #[serde(default, rename = "tooltip-key")]
    pub tooltip_key: Option<String>,
    /// Editor native search session; actions are applied once per generation.
    #[serde(default)]
    pub search: Option<Value>,
    #[serde(default, rename = "on-search")]
    pub on_search: Option<String>,
    #[serde(default, rename = "last-column-content")]
    pub last_column_content: Option<Box<Node>>,
    #[serde(default, rename = "scroll-to-row")]
    pub scroll_to_row: Option<Value>,
    #[serde(default, rename = "scroll-to-column")]
    pub scroll_to_column: Option<Value>,
    #[serde(default, rename = "on-paste")]
    pub on_paste: Option<String>,
    #[serde(default, rename = "paste-policy")]
    pub paste_policy: Option<String>,
    #[serde(default, rename = "on-visible-rows")]
    pub on_visible_rows: Option<String>,
    #[serde(default, rename = "on-visible-columns")]
    pub on_visible_columns: Option<String>,
    #[serde(default, rename = "on-matched-count")]
    pub on_matched_count: Option<String>,
    #[serde(default, rename = "default-open")]
    pub default_open: Option<bool>,
    #[serde(default, rename = "click-to-open")]
    pub click_to_open: Option<bool>,
    #[serde(default, rename = "click-to-toggle")]
    pub click_to_toggle: Option<bool>,

    #[serde(default, rename = "tooltip-content")]
    pub tooltip_content: Option<Box<Node>>,
    #[serde(default, rename = "action")]
    pub action: Option<Box<Node>>,
    #[serde(default, rename = "context-menu")]
    pub context_menu: Vec<Item>,
    #[serde(default, rename = "delivery")]
    pub delivery: Option<String>,
    #[serde(default, rename = "stream-fade")]
    pub stream_fade: Option<bool>,
    #[serde(default, rename = "scrollable")]
    pub scrollable: Option<bool>,
    #[serde(default, rename = "selection-format")]
    pub selection_format: Option<String>,
    #[serde(default, rename = "max-lines")]
    pub max_lines: Option<usize>,
    #[serde(default, rename = "code-block-actions")]
    pub code_block_actions: Option<Box<Node>>,
    #[serde(default, rename = "table-actions")]
    pub table_actions: Option<Box<Node>>,
    #[serde(default, rename = "on-link-click")]
    pub on_link_click: Option<String>,
    #[serde(default, rename = "on-hover")]
    pub on_hover: Option<String>,
    #[serde(skip)]
    pub render_path: Option<String>,
    #[serde(skip)]
    pub source_path: Option<String>,
    #[serde(default, rename = "content")]
    pub content: Option<Box<Node>>,
    #[serde(default, rename = "header")]
    pub header: Option<Box<Node>>,
    #[serde(default, rename = "description")]
    pub description: Option<Content>,
    #[serde(default, rename = "label-content")]
    pub label_content: Option<Box<Node>>,
    #[serde(default, rename = "title-style")]
    pub title_style: Option<Box<Node>>,
    #[serde(default, rename = "header-style")]
    pub header_style: Option<Box<Node>>,
    #[serde(default, rename = "sidebar-style")]
    pub sidebar_style: Option<Box<Node>>,
    #[serde(default, rename = "hover-style")]
    pub hover_style: Option<Box<Node>>,
    #[serde(default, rename = "track-style")]
    pub track_style: Option<Box<Node>>,
    #[serde(default, rename = "loading-content")]
    pub loading_content: Option<Box<Node>>,
    #[serde(default, rename = "trigger-style")]
    pub trigger_style: Option<Box<Node>>,
    #[serde(default, rename = "default-selected-index")]
    pub default_selected_index: Option<usize>,
    #[serde(default, rename = "label-text-size")]
    pub label_text_size: Option<f32>,
    #[serde(default, rename = "col-span")]
    pub col_span: Option<u16>,
    #[serde(default, rename = "col-start")]
    pub col_start: Option<i16>,
    #[serde(default, rename = "col-end")]
    pub col_end: Option<i16>,
    #[serde(default, rename = "looping")]
    pub looping: Option<bool>,
    #[serde(default, rename = "invalid")]
    pub invalid: Option<bool>,
    #[serde(default, rename = "required")]
    pub required: Option<bool>,
    #[serde(default, rename = "label-indent")]
    pub label_indent: Option<bool>,
    #[serde(default, rename = "show-cancel")]
    pub show_cancel: Option<bool>,
    #[serde(default, rename = "margin-top")]
    pub margin_top: Option<f32>,
    #[serde(default, rename = "checked-color")]
    pub checked_color: Option<String>,
    #[serde(default, rename = "mouse-button")]
    pub mouse_button: Option<String>,
    #[serde(default, rename = "date-format")]
    pub date_format: Option<String>,
    #[serde(default, rename = "presets")]
    pub presets: Vec<Item>,
    #[serde(default, rename = "year-range")]
    pub year_range: Option<[i32; 2]>,
    #[serde(default, rename = "disabled-dates")]
    pub disabled_dates: Vec<String>,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub children: Vec<Node>,
    #[serde(default, rename = "on-click")]
    pub on_click: Option<String>,
    #[serde(default, rename = "on-change")]
    pub on_change: Option<String>,
    /// Slider: Kit `SliderEvent::Release` after a real click/drag.
    /// Same payload shape as `on-change`. `set_value` emits neither.
    #[serde(default, rename = "on-release")]
    pub on_release: Option<String>,
    #[serde(default, rename = "on-submit")]
    pub on_submit: Option<String>,
    #[serde(default, rename = "on-double-click")]
    pub on_double_click: Option<String>,
    #[serde(default, rename = "on-blur")]
    pub on_blur: Option<String>,
    #[serde(default, rename = "on-escape")]
    pub on_escape: Option<String>,
    #[serde(default, rename = "on-close")]
    pub on_close: Option<String>,
    #[serde(default, rename = "on-copied")]
    pub on_copied: Option<String>,
    /// DataTable: Kit `TableState::dump` payload (`headers` + `rows`).
    #[serde(default, rename = "on-export")]
    pub on_export: Option<String>,
    /// DataTable: Kit `TableDelegate::perform_sort`. Payload
    /// `{"id": column-id, "sort": "asc"|"desc"|"default"}`.
    #[serde(default, rename = "on-sort")]
    pub on_sort: Option<String>,
    /// DataTable / List: Kit `load_more` when scrolled near the bottom.
    /// 0-arg. Host latches until rows / `has-more` / `loading` change.
    #[serde(default, rename = "on-load-more")]
    pub on_load_more: Option<String>,
    /// Command: search-field text after it actually changes.
    #[serde(default, rename = "on-query")]
    pub on_query: Option<String>,
    /// Command: Kit `on_select` after the highlight changes. Distinct from
    /// confirm. Payload is the original Clojure leaf id.
    #[serde(default, rename = "on-select")]
    pub on_select: Option<String>,
    #[serde(default)]
    pub checked: Option<bool>,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub strikethrough: bool,
    /// GPUI `truncate()`: `overflow_hidden` + `whitespace_nowrap` +
    /// `text_ellipsis`. Layout clip, not a character-count suffix.
    /// Not AvatarGroup `:ellipsis`.
    #[serde(default)]
    pub truncate: bool,
    /// GPUI whitespace: `nowrap` or `normal`.
    #[serde(default)]
    pub whitespace: Option<String>,
    /// GPUI text overflow: `ellipsis`, `ellipsis-start`, `ellipsis-middle`.
    /// Not AvatarGroup `:ellipsis`.
    #[serde(default, rename = "text-overflow")]
    pub text_overflow: Option<String>,
    /// GPUI `line_clamp` (max lines, then clip). Also overflow-hidden.
    #[serde(default, rename = "line-clamp")]
    pub line_clamp: Option<f32>,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub bg: Option<String>,
    #[serde(default)]
    pub border: Option<String>,
    #[serde(default, rename = "border-bottom")]
    pub border_bottom: Option<String>,
    #[serde(default)]
    pub align: Option<String>,
    #[serde(default)]
    pub justify: Option<String>,
    #[serde(default, rename = "flex-wrap")]
    pub flex_wrap: Option<String>,
    #[serde(default)]
    pub gap: Option<f32>,
    #[serde(default)]
    pub padding: Option<f32>,
    #[serde(default, rename = "font-size")]
    pub font_size: Option<f32>,
    #[serde(default, rename = "font-weight")]
    pub font_weight: Option<String>,
    #[serde(default, rename = "font-family")]
    pub font_family: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// Any node: `"system"` (default), `"light"`, `"dark"`, a gpui-component
    /// palette name such as `"Tokyo Night"`, or a custom ThemeSet / variant name.
    #[serde(default)]
    pub theme: Option<String>,
    /// Native window title. Omitted keeps `clj-gpui`.
    /// Also used as the title for `alert` and `group-box`.
    #[serde(default)]
    pub title: Option<String>,
    /// `window` (or any root): `"dev"` (default, nREPL footer + fps HUD)
    /// or `"app"` (no host chrome).
    #[serde(default)]
    pub chrome: Option<String>,
    #[serde(default, rename = "window-width")]
    pub window_width: Option<f32>,
    #[serde(default, rename = "window-height")]
    pub window_height: Option<f32>,
    /// TitleBar: optional macOS traffic-light position, read at window creation.
    /// Omitted leaves GPUI Kit's default unchanged.
    #[serde(default, rename = "traffic-light-position")]
    pub traffic_light_position: Option<[f32; 2]>,
    /// Text input: request keyboard focus when true.
    #[serde(default)]
    pub focus: bool,
    /// Checkbox: `"circle"` for a round toggle. Omitted is the square widget.
    #[serde(default)]
    pub shape: Option<String>,
    /// Textarea visible rows. Omitted is 3.
    #[serde(default)]
    pub rows: Option<u32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub width: Option<f32>,
    /// Pixel size (square). Named control sizes use `control-size`.
    #[serde(default)]
    pub size: Option<f32>,
    #[serde(default)]
    pub flex: Option<f32>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub tooltip: Option<String>,
    /// Native Button tooltip placement (`top`, `right`, `bottom`, `left`).
    /// Omitted keeps Kit auto placement.
    #[serde(default, rename = "tooltip-placement")]
    pub tooltip_placement: Option<String>,
    /// Chart hover tooltip. Kit default is `id: None` (non-interactive). `true` calls `.id(...)`.
    /// Not the string `tooltip` field on any node.
    #[serde(default)]
    pub interactive: Option<bool>,
    /// Selected / numeric / string value. JSON number, string, or bool.
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub step: Option<f32>,
    #[serde(default)]
    pub orientation: Option<String>,
    /// `description-list` grid columns (1–10). Omitted is 1, not the crate's 3.
    #[serde(default)]
    pub columns: Option<u32>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub options: Vec<Item>,
    #[serde(default)]
    pub href: Option<String>,
    /// `icon` widget; Spinner; Button / Alert / Badge; Avatar placeholder;
    /// Select / Combobox trigger chevron.
    #[serde(default)]
    pub icon: Option<String>,
    /// UTF-8 SVG source. Explicit SVG wins over `icon` when both are present.
    #[serde(default, rename = "icon-svg")]
    pub icon_svg: Option<String>,
    #[serde(default, rename = "control-size")]
    pub control_size: Option<String>,
    #[serde(default)]
    pub count: Option<u64>,
    #[serde(default)]
    pub dot: bool,
    #[serde(default)]
    pub dashed: bool,
    /// Tag / Button / DropdownButton. Kbd: Kit `outline()`.
    #[serde(default)]
    pub outline: bool,
    /// Button / dropdown-button Kit `Selectable` chrome. List / table /
    /// tree Clojure `:selected` is rewritten to `value` and is not sent here.
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub searchable: bool,
    /// Command: Kit `filterable`. Omitted is Kit true.
    #[serde(default)]
    pub filterable: Option<bool>,
    /// Select / Combobox / DatePicker: Kit `cleanable` (clear button when
    /// a value is selected). Omitted is Kit false. DatePicker used to
    /// hardcode true; omit now matches Kit.
    #[serde(default)]
    pub cleanable: bool,
    /// Select: Kit `Select::title_prefix`.
    #[serde(default, rename = "title-prefix")]
    pub title_prefix: Option<String>,
    /// Select / Combobox: Kit `menu_width` in pixels. Omitted is Kit `Length::Auto`.
    #[serde(default, rename = "menu-width")]
    pub menu_width: Option<f32>,
    /// Select / Combobox: Kit `menu_max_h` in pixels. Omitted is Kit's 20rem default.
    /// Command: Kit `Command::max_h` in pixels. Omitted is Kit's 18.75rem
    /// (300px) default. Not widget layout `:height`.
    #[serde(default, rename = "menu-max-h")]
    pub menu_max_h: Option<f32>,
    /// Command: Kit `Command::bordered`. Omitted is Kit true.
    /// DataTable: Kit `DataTable::bordered`. Omitted is Kit true.
    #[serde(default)]
    pub bordered: Option<bool>,
    /// Command / Combobox: Kit search text (`CommandState` /
    /// `ComboboxState` `query` / `set_query`). Omitted / JSON null leaves
    /// the native query. Combobox `""` is a controlled clear (`set_query`
    /// empty), not a release. Combobox has no query event (unlike
    /// Command `on_query`).
    #[serde(default)]
    pub query: Option<String>,
    /// Select / Combobox / List: Kit `search_placeholder`.
    #[serde(default, rename = "search-placeholder")]
    pub search_placeholder: Option<String>,
    /// Combobox: Kit `Combobox::check_icon` (selected-row mark). Select
    /// has no analogous builder.
    #[serde(default, rename = "check-icon")]
    pub check_icon: Option<String>,
    /// Select / Combobox / Command / List / DataTable: string form of
    /// Kit `empty` / `render_empty` when there are no rows. Kit accepts
    /// arbitrary `IntoElement`; custom empty widgets are not wrapped yet.
    #[serde(default)]
    pub empty: Option<Content>,
    /// Select / Combobox: Kit `FocusableExt::focus_ring`. Omitted leaves Kit's true.
    #[serde(default, rename = "focus-ring")]
    pub focus_ring: Option<bool>,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub message: Option<String>,
    /// Controlled overlay/popover open flag (`:open?` on the Clojure side).
    /// NativeMenu: a show request; the host materializes a snapshot on the
    /// false→true edge and does not treat checked state as host-owned.
    #[serde(default)]
    pub open: Option<bool>,
    /// NativeMenu show position `[x, y]` in window logical pixels.
    /// Omitted uses the current mouse position.
    #[serde(default)]
    pub position: Option<Vec<f32>>,
    /// StatusBar left region widgets.
    #[serde(default)]
    pub left: Vec<Node>,
    /// StatusBar right region widgets.
    #[serde(default)]
    pub right: Vec<Node>,
    #[serde(default, rename = "on-ok")]
    pub on_ok: Option<String>,
    #[serde(default, rename = "on-cancel")]
    pub on_cancel: Option<String>,
    #[serde(default, rename = "on-confirm")]
    pub on_confirm: Option<String>,
    #[serde(default, rename = "on-open-change")]
    pub on_open_change: Option<String>,
    /// NavStack: Kit `forward_views()` as a JSON array of page ids,
    /// nearest first. Omitted does not notify. Empty after first mount is
    /// not sent; later clears still notify `[]`.
    #[serde(default, rename = "on-forward-change")]
    pub on_forward_change: Option<String>,
    /// Dialog: click the dimmed overlay to dismiss. Default true.
    /// `confirm` dialogs follow Kit (not overlay-closable unless set).
    /// `alert-dialog` never dismisses on backdrop.
    #[serde(default, rename = "overlay-closable")]
    pub overlay_closable: Option<bool>,
    /// Popover / dropdown-menu trigger node (usually a `button`).
    #[serde(default)]
    pub trigger: Option<Box<Node>>,
    /// Sheet slide edge: `left`, `right`, `top`, `bottom`.
    #[serde(default)]
    pub placement: Option<String>,
    /// Notification auto-hide (default true).
    #[serde(default)]
    pub autohide: Option<bool>,
    /// Code editor highlighter language (`rust`, `clojure`, …).
    #[serde(default)]
    pub language: Option<String>,
    /// Editor preference. Omitted preserves Kit's `true` default/current value.
    #[serde(default, rename = "auto-close")]
    pub auto_close: Option<bool>,
    /// Editor preference. Omitted preserves Kit's `true` default/current value.
    #[serde(default, rename = "smart-indent")]
    pub smart_indent: Option<bool>,
    #[serde(default, rename = "soft-wrap")]
    pub soft_wrap: Option<bool>,
    #[serde(default)]
    pub folding: Option<bool>,
    #[serde(default, rename = "line-number")]
    pub line_number: Option<bool>,
    #[serde(default, rename = "indent-guides")]
    pub indent_guides: Option<bool>,
    #[serde(default, rename = "show-whitespaces")]
    pub show_whitespaces: Option<bool>,
    #[serde(default, rename = "hard-tabs")]
    pub hard_tabs: Option<bool>,
    #[serde(default, rename = "tab-size")]
    pub tab_size: Option<usize>,
    #[serde(default, rename = "wrapping-indent")]
    pub wrapping_indent: Option<String>,
    #[serde(default, rename = "scroll-beyond-last-line")]
    pub scroll_beyond_last_line: Option<usize>,
    #[serde(default, rename = "cursor-surrounding-lines")]
    pub cursor_surrounding_lines: Option<usize>,
    #[serde(default, rename = "auto-grow")]
    pub auto_grow: Option<[usize; 2]>,
    #[serde(default, rename = "selected-range")]
    pub selected_range: Option<[usize; 2]>,
    #[serde(default, rename = "selection-generation")]
    pub selection_generation: Option<Value>,
    #[serde(default)]
    pub diagnostics: Vec<Value>,
    #[serde(default)]
    pub decorations: Vec<Value>,
    #[serde(default, rename = "decoration-generation")]
    pub decoration_generation: Option<Value>,
    /// Markdown-only opt-in for YAML frontmatter parsing and structured rendering.
    #[serde(default)]
    pub frontmatter: bool,
    /// OTP masked cells. `input`: Kit `InputState::masked` (applied when
    /// the Clojure value changes, or when `:mask-toggle` is removed, so a
    /// native mask-toggle is not overwritten every frame). Kit `Label`:
    /// mask as bullets (see `secondary` / `highlights`).
    #[serde(default)]
    pub masked: bool,
    /// Kit `Label::secondary`: muted trailing text after the main label.
    #[serde(default)]
    pub secondary: Option<String>,
    /// Kit `Label::highlights` search text. Full match unless
    /// `highlights-match` is `prefix`.
    #[serde(default)]
    pub highlights: Option<String>,
    /// Kit `HighlightsMatch`: `full` (default) or `prefix`.
    #[serde(default, rename = "highlights-match")]
    pub highlights_match: Option<String>,
    /// Input / textarea / editor: Kit `readonly` (focusable, not editable).
    #[serde(default)]
    pub readonly: bool,
    /// Input: Kit `mask_toggle` (show/hide password button).
    #[serde(default, rename = "mask-toggle")]
    pub mask_toggle: bool,
    /// Input: Kit `InputContentType` kebab name (`password`, `email`, …).
    /// Semantic autofill hint; it does not by itself mask the value.
    #[serde(default, rename = "content-type")]
    pub content_type: Option<String>,
    /// Input / number-input: prefix text. When omitted, `icon` is the prefix.
    #[serde(default)]
    pub prefix: Option<Content>,
    /// Input / number-input: suffix text.
    #[serde(default)]
    pub suffix: Option<Content>,
    /// OTP: Kit `groups` (clusters of cells). Omitted is Kit 2.
    /// `0` is forwarded so Kit `resolved_groups` can clamp to 1.
    #[serde(default)]
    pub groups: Option<u32>,
    /// Sidebar collapsed chrome.
    #[serde(default)]
    pub collapsed: bool,
    /// Sidebar / dock side: `left` or `right`.
    #[serde(default)]
    pub side: Option<String>,
    /// Date display format, or markdown vs `html`.
    #[serde(default)]
    pub format: Option<String>,
    /// Date picker range mode. Slider: two thumbs (`true` or a 2-number `value`).
    #[serde(default)]
    pub range: bool,
    /// Sheet footer node.
    #[serde(default)]
    pub footer: Option<Box<Node>>,
    /// `table-head` / `table-cell` Kit `col_span`. `0` / omitted is 1.
    #[serde(default)]
    pub span: u32,
    /// Kit `Table::accessibility_label`. Caption is visible text and is
    /// not used as the accessible name. Button / Progress /
    /// ProgressCircle: Kit `accessibility_label`.
    #[serde(default, rename = "accessibility-label")]
    pub accessibility_label: Option<String>,
    /// `BarChart` alignment: `bottom` (default), `top`, `left`, `right`.
    /// `left` is horizontal bars growing right (ncdu / cljdu).
    #[serde(default)]
    pub alignment: Option<String>,
    /// Chart: show band-axis labels. Default true.
    #[serde(default, rename = "label-axis")]
    pub label_axis: Option<bool>,
    /// Chart: show value-axis tick labels. Default false.
    #[serde(default, rename = "value-axis")]
    pub value_axis: Option<bool>,
    /// Chart: stride over band-axis category labels. Default 1.
    #[serde(default, rename = "tick-margin")]
    pub tick_margin: Option<u32>,
    /// Chart: value-axis intervals. Default 4.
    #[serde(default, rename = "value-tick-count")]
    pub value_tick_count: Option<u32>,
    /// Chart: grid lines. Default true.
    #[serde(default)]
    pub grid: Option<bool>,
    /// Bar chart: paint labels on bars (Kit `BarChart::label`). Default
    /// false. Point `display` is the string; omitted display formats the value.
    #[serde(default)]
    pub labels: Option<bool>,
    /// Bar default `BarChart::fill` when a point omits `fill` / `color`.
    /// Hex or `{stops, space, angle}` with exactly two stops.
    /// Chart-space fills ignore `angle`. `fill-gradient` still wins when set.
    #[serde(default)]
    pub fill: Option<Value>,
    /// Sankey links. Nodes stay on `items`.
    #[serde(default)]
    pub links: Vec<Item>,
    /// Radar / area series names, colors, fills, in value-index order.
    #[serde(default)]
    pub series: Vec<Item>,
    /// Sankey `SankeyAlign`: `justify` (default), `left`, `right`, `center`.
    #[serde(default, rename = "node-align")]
    pub node_align: Option<String>,
    /// Sankey `SankeyValueScale`: `linear` (default) or `sqrt`.
    #[serde(default, rename = "value-scale")]
    pub value_scale: Option<String>,
    /// Chart tooltip series name (`LineChart` / `BarChart` `.name()`).
    #[serde(default)]
    pub name: Option<String>,
    /// Line / area stroke color (hex). Not layout `:color`.
    #[serde(default)]
    pub stroke: Option<String>,
    /// Line / area stroke style: `natural` (default), `linear`, `step-after`.
    #[serde(default, rename = "stroke-style")]
    pub stroke_style: Option<String>,
    /// Line / area / candlestick x-axis. Default true. Not bar `label-axis`.
    #[serde(default, rename = "x-axis")]
    pub x_axis: Option<bool>,
    /// Bar uniform corner radius in pixels. `corner-radii` wins when both set.
    #[serde(default, rename = "corner-radius")]
    pub corner_radius: Option<f32>,
    /// Bar `Corners`: number (uniform) or `{top-left, top-right, bottom-right, bottom-left}`.
    #[serde(default, rename = "corner-radii")]
    pub corner_radii: Option<Value>,
    /// Bar `fill_gradient`: `true` / `"bar"` per-bar, `"chart"` chart-wide, or two stops.
    #[serde(default, rename = "fill-gradient")]
    pub fill_gradient: Option<Value>,
    /// Bar fill-gradient helper when `fill-gradient` is `true`: `bar` (default) or `chart`.
    #[serde(default, rename = "fill-gradient-mode")]
    pub fill_gradient_mode: Option<String>,
    /// Pie inner radius in pixels (donut). Kit default 0.
    #[serde(default, rename = "inner-radius")]
    pub inner_radius: Option<f32>,
    /// Pie / radar outer radius in pixels. Omitted pie paint uses height×0.4
    /// (Kit's layout default; Kit's paint path does not apply that fallback).
    #[serde(default, rename = "outer-radius")]
    pub outer_radius: Option<f32>,
    /// Pie pad angle.
    #[serde(default, rename = "pad-angle")]
    pub pad_angle: Option<f32>,
    /// Pie / radar / sankey label color (hex).
    #[serde(default, rename = "label-color")]
    pub label_color: Option<String>,
    /// Pie label leader-line color (hex).
    #[serde(default, rename = "label-line-color")]
    pub label_line_color: Option<String>,
    /// Pie / radar / sankey label gap in pixels.
    #[serde(default, rename = "label-gap")]
    pub label_gap: Option<f32>,
    /// Radar concentric grid rings. Kit default 4; Kit clamps to ≥1.
    #[serde(default, rename = "grid-levels")]
    pub grid_levels: Option<u32>,
    /// Candlestick body width as a fraction of the band. Kit default 0.8.
    #[serde(default, rename = "body-width-ratio")]
    pub body_width_ratio: Option<f32>,
    /// Sankey node rectangle width. Kit default 10.
    #[serde(default, rename = "node-width")]
    pub node_width: Option<f32>,
    /// Sankey vertical gap between nodes in a column. Kit default 16.
    #[serde(default, rename = "node-padding")]
    pub node_padding: Option<f32>,
    /// Sankey relaxation passes. Kit default 6.
    #[serde(default)]
    pub iterations: Option<u32>,
    /// Sankey node corner radius in pixels. Kit default 0.
    #[serde(default, rename = "node-corner-radius")]
    pub node_corner_radius: Option<f32>,
    /// Sankey link ribbon opacity. Kit default 0.3.
    #[serde(default, rename = "link-opacity")]
    pub link_opacity: Option<f32>,
    /// Sankey minimum ribbon thickness. Kit default 1.
    #[serde(default, rename = "min-link-width")]
    pub min_link_width: Option<f32>,
    /// Sankey name labels. Default true (convenience; Kit draws none unless set).
    #[serde(default, rename = "node-label")]
    pub node_label: Option<bool>,
    /// Sankey value labels. Default true (convenience; Kit draws none unless set).
    #[serde(default, rename = "value-label")]
    pub value_label: Option<bool>,
    /// Pagination total pages. Kit default 1; Kit clamps to ≥1.
    #[serde(default)]
    pub total: Option<f32>,
    /// Pagination visible page buttons. Kit default 5. Omitted leaves Kit's default.
    #[serde(default, rename = "visible-pages")]
    pub visible_pages: Option<f32>,
    /// ProgressCircle / Progress indeterminate animation. When true, Kit
    /// ignores `value`. Button: Kit `Button::loading`. Marker: Kit
    /// `Marker::loading`. Command: `CommandState::set_loading`.
    /// List / DataTable: Kit `ListDelegate` / `TableDelegate` `loading`.
    #[serde(default)]
    pub loading: bool,
    /// ShimmerText sweep duration in seconds. Kit default 2. Omitted leaves Kit's default.
    /// NavStack: Kit `Transition` duration in seconds. Omitted / ≤0 is immediate.
    #[serde(default)]
    pub duration: Option<f32>,
    /// NavStack: Kit `NavMotion`. `immediate` skips the stack transition.
    /// Omitted / `animated` runs the transition when `duration` is set and > 0.
    #[serde(default)]
    pub motion: Option<String>,
    /// NavStack: convenience `item` renderer. `slide` is the showcase slide.
    /// Omitted keeps Kit's default unchanged `NavPage` renderer. Independent
    /// of `duration` / `transition()`. A present `item` field (including
    /// unknown / `false`) suppresses this; it does not fall back to slide.
    #[serde(default, rename = "transition-style")]
    pub transition_style: Option<String>,
    /// NavStack: Kit `NavStack::item` recipe. Evaluated on the host each
    /// animation frame from live `NavPage` `phase` / `operation` / `index` /
    /// eased `progress`. Always Styled-refines the same `NavPage` so the
    /// mounted `view()` stays the child. Not a Clojure callback (`export-tree`
    /// is not per-frame). `slide` is the showcase recipe; an object / array
    /// is match arms (`left` / `opacity` number or `{from, to}` lerp, plus
    /// ordinary Styled keys). `false` is a dropped Clojure fn. A present
    /// `item` (including unknown / `false`) suppresses `transition-style`.
    #[serde(default)]
    pub item: Option<NavItemWire>,
    /// CSS-like overflow. `hidden` clips. NavStack needs this for a slide.
    /// Omitted does not clip. Not AvatarGroup ellipsis and not
    /// `text-overflow`.
    #[serde(default)]
    pub overflow: Option<String>,
    /// Explicit clip opt-in (`overflow_hidden()`). Omitted / false does
    /// not clip. NavStack uses this; any Styled node may too.
    #[serde(default, rename = "overflow-hidden")]
    pub overflow_hidden: bool,
    /// NavStack: when the next page id equals the nearest forward entry,
    /// omitted / true calls Kit `forward()` (retained entity). `false`
    /// forces a fresh `push()` and discards the forward branch.
    #[serde(default, rename = "reuse-forward")]
    pub reuse_forward: Option<bool>,
    /// NavStack: same-id Kit `replace()` token. A changed integer or string
    /// while the current `CljNavPage` entity is unchanged creates a fresh
    /// entity and calls `replace()` (forward is kept). Unchanged across
    /// rerenders is a no-op. Bound to that entity (not the catalog id) so
    /// a later navigation cannot apply a stale bump to a different history
    /// entry, including another instance of the same page id. Unrelated
    /// rerenders do not transfer the binding; the first later token change
    /// on the new entity rebinds, and only the next change may `replace()`.
    #[serde(default, rename = "replace-generation")]
    pub replace_generation: Option<Value>,
    /// ShimmerText relative highlight half-width. Kit default 0.3; Kit clamps 0.05..=1.
    #[serde(default)]
    pub spread: Option<f32>,
    /// ShimmerText absolute highlight half-width in pixels. Wins over `spread` when both set.
    #[serde(default, rename = "spread-px")]
    pub spread_px: Option<f32>,
    /// ShimmerText right-to-left sweep. Slider: fill from thumb to max (single only).
    #[serde(default)]
    pub reverse: bool,
    /// ShimmerText single sweep instead of a loop. Kit default false.
    #[serde(default, rename = "once")]
    pub once: bool,
    /// ShimmerText highlight hex. Omitted follows theme/text color. Not layout `color`.
    #[serde(default, rename = "highlight-color")]
    pub highlight_color: Option<String>,
    /// Avatar image (`ImageSource`: http URL or file path). Empty/omitted is initials or the placeholder icon.
    #[serde(default)]
    pub src: Option<String>,
    /// HoverCard open delay in seconds. Kit default 0.6. Omitted leaves Kit's default.
    #[serde(default, rename = "open-delay")]
    pub open_delay: Option<f32>,
    /// HoverCard close delay in seconds. Kit default 0.3. Omitted leaves Kit's default.
    #[serde(default, rename = "close-delay")]
    pub close_delay: Option<f32>,
    /// HoverCard default popover chrome. Kit default true. Omitted leaves Kit's default.
    /// Select / Combobox: Kit `appearance` (Kit default true).
    /// Kbd: Kit `Kbd::appearance` (Kit default true).
    #[serde(default)]
    pub appearance: Option<bool>,
    /// AvatarGroup overflow ellipsis avatar. Kit default false.
    #[serde(default)]
    pub ellipsis: bool,
    /// AvatarGroup max visible avatars. Kit default 3. Omitted leaves Kit's default.
    #[serde(default)]
    pub limit: Option<f32>,
    /// Slider scale: `linear` (default / omitted) or `logarithmic` (`log`).
    /// Not sankey `value-scale`. Logarithmic needs `min > 0`; otherwise linear.
    #[serde(default)]
    pub scale: Option<String>,
    /// Message header/footer: Kit `content_inset`. Omitted inherits from a
    /// ghost bubble (Kit strips inset). Not sheet `footer`.
    #[serde(default, rename = "content-inset")]
    pub content_inset: Option<bool>,
    /// Attachment lifecycle: `pending`, `uploading`, `processing`, `failed`,
    /// `complete` (default).
    #[serde(default)]
    pub status: Option<String>,
    /// MessageScroller: Kit `scrollbar`. Omitted leaves Kit's true.
    /// List: Kit `List::scrollbar_visible`. DataTable: both axes of
    /// `DataTable::scrollbar_visible`. Omitted leaves Kit's true.
    #[serde(default)]
    pub scrollbar: Option<bool>,
    /// MessageScroller: Kit `jump_button`. Omitted leaves Kit's true.
    #[serde(default, rename = "jump-button")]
    pub jump_button: Option<bool>,
    /// MessageScroller: Kit `with_jump_button_label` (tooltip only).
    /// The Button visible/accessible name is `jump-button-renderer` `text`.
    #[serde(default, rename = "jump-button-label")]
    pub jump_button_label: Option<String>,
    /// MessageScroller: Kit `with_jump_button_transition` in seconds.
    /// Omitted leaves Kit's 200ms. Zero disables the transition.
    #[serde(default, rename = "jump-button-transition")]
    pub jump_button_transition: Option<f32>,
    /// MessageScroller: Kit `with_bottom_fade` hex color.
    #[serde(default, rename = "bottom-fade")]
    pub bottom_fade: Option<String>,
    /// Marker: Kit `MarkerLoadingStyle` (`spinner` default, `shimmer`).
    #[serde(default, rename = "loading-style")]
    pub loading_style: Option<String>,
    /// Marker: Kit `role` (`status`, `alert`, `log`). Takes effect with `id`.
    /// Button: Kit `RoleOverride` (`button`, `link`, `menuitem`, …;
    /// `none` / `presentation` is presentational). Omitted is Kit implicit.
    #[serde(default)]
    pub role: Option<String>,
    /// Message: Kit `with_stack_style`. Nested style map, not a child widget.
    #[serde(default, rename = "stack-style")]
    pub stack_style: Option<Box<Node>>,
    /// AttachmentTitle / Marker: Kit `ShimmerStyle` (duration, highlight, spread).
    #[serde(default, rename = "shimmer-style")]
    pub shimmer_style: Option<Box<Node>>,
    /// Marker: Kit `separator_style`.
    #[serde(default, rename = "separator-style")]
    pub separator_style: Option<Box<Node>>,
    /// MessageScroller: Kit `with_content_style`.
    #[serde(default, rename = "content-style")]
    pub content_style: Option<Box<Node>>,
    /// MessageScroller: Kit `with_list_style`.
    #[serde(default, rename = "list-style")]
    pub list_style: Option<Box<Node>>,
    /// MessageScroller: Kit `with_row_style`.
    #[serde(default, rename = "row-style")]
    pub row_style: Option<Box<Node>>,
    /// MessageScroller: Kit `with_jump_button_style`.
    #[serde(default, rename = "jump-button-style")]
    pub jump_button_style: Option<Box<Node>>,
    /// MessageScroller: Kit `with_jump_button_renderer` chrome.
    /// `text` is Kit `Button::label` (visible / accessible name).
    #[serde(default, rename = "jump-button-renderer")]
    pub jump_button_renderer: Option<Box<Node>>,
    /// MessageScroller: Kit `scroll_to_item`. Opaque row id (not
    /// trimmed) or 0-based index. Empty string / omitted / JSON null
    /// leaves native scroll. Applied after child-list sync. Unresolved
    /// / Kit-rejected items are not marked applied, so the same request
    /// can succeed after append/load. `:scroll-to-end true` wins when
    /// both are set.
    #[serde(default, rename = "scroll-to-item")]
    pub scroll_to_item: Option<Value>,
    /// Keep this descendant's rendered line at the top of MessageScroller.
    /// Pair with scroll-to-item to realize its virtual row after a seek.
    #[serde(default, rename = "follow-child")]
    pub follow_child: Option<String>,
    /// Seconds to suspend following after manual scrolling. Omitted disables suspension.
    #[serde(default, rename = "follow-resume-delay")]
    pub follow_resume_delay: Option<f32>,
    /// An explicit resume token, independent of playback-driven scroll-generation.
    #[serde(default, rename = "follow-generation")]
    pub follow_generation: Option<Value>,
    /// MessageScroller: Kit `scroll_to_end` (resume tail follow).
    /// True applies; omitted / false leaves native scroll.
    #[serde(default, rename = "scroll-to-end")]
    pub scroll_to_end: Option<bool>,
    /// MessageScroller: replay token for `scroll_to_item` / `scroll_to_end`.
    /// Same target with a new token re-applies (click Top twice after the
    /// user scrolled away). Integer or non-empty string. Omitted still
    /// applies the first distinct target.
    #[serde(default, rename = "scroll-generation")]
    pub scroll_generation: Option<Value>,
    /// DataTable: Kit `TableDelegate::group_headers`. Each inner array
    /// is one header row of `{label, span}` groups. Empty is no groups.
    #[serde(default, rename = "header-groups")]
    pub header_groups: Vec<Vec<Item>>,
    /// DataTable: Kit `TableState::cell_selectable`. Omitted is Kit false.
    #[serde(default, rename = "cell-selectable")]
    pub cell_selectable: Option<bool>,
    /// DataTable: Kit `TableState::row_header`. Only effective when
    /// `cell-selectable` is true. Omitted is Kit true.
    #[serde(default, rename = "row-header")]
    pub row_header: Option<bool>,
    /// DataTable: Kit `Size::Size` row height in pixels (`table_row_height`).
    /// Named `:size` / `:control-size` still map to Kit `Sizable`. Viewport
    /// `:height` is the outer wrapper, not the row.
    #[serde(default, rename = "row-height")]
    pub row_height: Option<f32>,
    /// DataTable: replay token for `TableState::dump`. Same shape as
    /// nav-stack `replace-generation`. A new token with `:on-export` dumps
    /// the current native headers/rows (including moved columns).
    #[serde(default, rename = "export-generation")]
    pub export_generation: Option<Value>,
    /// DataTable: Kit `DataTable::stripe`. Omitted is Kit false.
    #[serde(default)]
    pub stripe: Option<bool>,
    /// DataTable: Kit `TableState::sortable`. Omitted is Kit true on
    /// every tree (not "leave the last retained value").
    /// Column `:sort` still has to opt a header into sorting.
    #[serde(default)]
    pub sortable: Option<bool>,
    /// DataTable: Kit `TableState::col_movable`. Omitted is Kit true.
    #[serde(default, rename = "col-movable")]
    pub col_movable: Option<bool>,
    /// DataTable: Kit `TableState::col_resizable`. Omitted is Kit true.
    #[serde(default, rename = "col-resizable")]
    pub col_resizable: Option<bool>,
    /// DataTable: Kit `TableState::col_fixed`. Omitted is Kit true.
    #[serde(default, rename = "col-fixed")]
    pub col_fixed: Option<bool>,
    /// DataTable: Kit `TableState::loop_selection`. Omitted is Kit true.
    #[serde(default, rename = "loop-selection")]
    pub loop_selection: Option<bool>,
    /// DataTable: Kit `TableState::row_selectable`. Omitted is Kit true.
    /// List: Kit `ListState::selectable`. Omitted is Kit true.
    #[serde(default, rename = "row-selectable")]
    pub row_selectable: Option<bool>,
    /// DataTable: Kit `TableState::col_selectable`. Omitted is Kit true.
    #[serde(default, rename = "col-selectable")]
    pub col_selectable: Option<bool>,
    /// List: Kit `ListState::selectable`. Omitted is Kit true.
    /// Prefer this over `row-selectable` for lists.
    #[serde(default)]
    pub selectable: Option<bool>,
    /// DataTable / List: Kit `TableDelegate` / `ListDelegate` `has_more`.
    #[serde(default, rename = "has-more")]
    pub has_more: bool,
    /// DataTable / List: remaining-rows threshold for `load_more`.
    /// Omitted is Kit 20.
    #[serde(default, rename = "load-more-threshold")]
    pub load_more_threshold: Option<f32>,
    /// Button: Kit `ButtonRounded` (`none` / `small` / `medium` / `large`
    /// or a pixel number). Omitted is Kit Medium.
    #[serde(default)]
    pub rounded: Option<Value>,
    /// Button: Kit `dropdown_caret`. JSON `caret` is the same flag.
    #[serde(default, rename = "dropdown-caret", alias = "caret")]
    pub dropdown_caret: bool,
    /// Button: Kit `toggled` (assistive pressed state). Omitted is an
    /// ordinary push button.
    #[serde(default)]
    pub toggled: Option<bool>,
    /// Button: Kit `tab_index`. Omitted is Kit 0.
    #[serde(default, rename = "tab-index")]
    pub tab_index: Option<f32>,
    /// Button: Kit `tab_stop`. Omitted is Kit true.
    #[serde(default, rename = "tab-stop")]
    pub tab_stop: Option<bool>,
    /// Button: Kit `loading_icon` (kebab icon name). Omitted is Kit spinner.
    #[serde(default, rename = "loading-icon")]
    pub loading_icon: Option<String>,
    /// Alert: Kit `banner()`. Omitted is Kit false.
    #[serde(default)]
    pub banner: bool,
    /// Alert: Kit `visible`. Omitted is Kit true.
    #[serde(default)]
    pub visible: Option<bool>,
    /// Dialog / AlertDialog: Kit `DialogButtonProps::ok_text`.
    #[serde(default, rename = "ok-text")]
    pub ok_text: Option<String>,
    /// Dialog / AlertDialog: Kit `DialogButtonProps::cancel_text`.
    #[serde(default, rename = "cancel-text")]
    pub cancel_text: Option<String>,
    /// Dialog / AlertDialog: Kit `DialogButtonProps::ok_variant` (named
    /// ButtonVariants). Custom colors are not used on dialog buttons.
    #[serde(default, rename = "ok-variant")]
    pub ok_variant: Option<String>,
    /// Dialog / AlertDialog: Kit `DialogButtonProps::cancel_variant`.
    #[serde(default, rename = "cancel-variant")]
    pub cancel_variant: Option<String>,
    /// Dialog: Kit `close_button` (omit = Kit true). AlertDialog omit =
    /// Kit false (`AlertDialog::new` already hides it).
    #[serde(default, rename = "close-button")]
    pub close_button: Option<bool>,
    /// Dialog / AlertDialog: Kit `keyboard` (Escape). Omitted is Kit true.
    #[serde(default)]
    pub keyboard: Option<bool>,
    /// Sheet: Kit `Sheet::overlay` (dimmer). Omitted is Kit true.
    /// Not `overlay-closable` (click the dimmer to dismiss).
    #[serde(default)]
    pub overlay: Option<bool>,
    /// Sheet: Kit `Sheet::resizable`. Omitted is Kit true.
    #[serde(default)]
    pub resizable: Option<bool>,
    /// ColorPicker: Kit `featured_colors` (hex list). Omitted (`None`)
    /// keeps Kit default swatches. Explicit `[]` is no featured swatches.
    /// Nested so it is not layout `:color`.
    #[serde(default, rename = "featured-colors")]
    pub featured_colors: Option<Vec<String>>,
    /// DatePicker: Kit `number_of_months` (widget + calendar). Omitted is 1.
    #[serde(default, rename = "number-of-months")]
    pub number_of_months: Option<f32>,
    /// DatePickerState: Kit `first_day_of_week` (`sun`…`sat` or 0–6 from
    /// Sunday). Omitted is Kit Sunday.
    #[serde(default, rename = "first-day-of-week")]
    pub first_day_of_week: Option<Value>,
    /// Tabs: Kit `TabBar::menu` (overflow menu). Omitted is Kit false.
    #[serde(default)]
    pub menu: Option<bool>,
    /// Tabs: Kit `TabBar::max_width` (per-tab label truncation, pixels).
    /// Not generic host layout; `apply_style` does not consume this.
    #[serde(default, rename = "max-width")]
    pub max_width: Option<f32>,
    /// Sidebar: Kit `collapsible` (`true`/`icon`, `false`/`none`,
    /// `offcanvas`). Omitted is Kit `Icon`.
    #[serde(default)]
    pub collapsible: Option<Value>,
    /// Settings: Kit `sidebar_width` in pixels. Omitted is Kit 250.
    /// Not the Settings host wrapper `:width`.
    #[serde(default, rename = "sidebar-width")]
    pub sidebar_width: Option<f32>,
    /// Settings: Kit `sidebar_size_range`. `[min, max]` or `{min, max}`
    /// pixels. Omitted / reversed / negative / non-finite is Kit `160..360`.
    #[serde(default, rename = "sidebar-size-range")]
    pub sidebar_size_range: Option<Value>,
    /// Settings: Kit `with_group_variant` (`normal` / `fill` / `outline`).
    /// Nested so it is not a settings-field `:variant`.
    #[serde(default, rename = "group-variant")]
    pub group_variant: Option<String>,
    /// DescriptionList: Kit `label_width` in pixels. Omitted is Kit 120.
    /// Horizontal layout only. Not the host wrapper `:width`.
    #[serde(default, rename = "label-width")]
    pub label_width: Option<f32>,
    /// ToggleGroup: Kit `segmented()`. Omitted is Kit false.
    #[serde(default)]
    pub segmented: bool,
    /// Button: Kit `ButtonCustomVariant`. Nested so hex fields cannot
    /// become host `text_color` (`:color`) or layout keys.
    #[serde(default, rename = "custom-variant")]
    pub custom_variant: Option<ButtonCustomVariantSpec>,
}

/// Kit `ButtonCustomVariant` on the wire. All fields optional; omitted
/// keys keep `ButtonCustomVariant::new` theme defaults.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, rename_all = "kebab-case")]
pub struct ButtonCustomVariantSpec {
    pub color: Option<String>,
    pub foreground: Option<String>,
    pub hover: Option<String>,
    pub active: Option<String>,
    pub shadow: Option<bool>,
}

impl Node {
    pub fn find_button(&self, text: &str) -> Option<&Node> {
        if self.kind == "button" && self.text.as_deref() == Some(text) {
            return Some(self);
        }
        self.children
            .iter()
            .find_map(|child| child.find_button(text))
    }

    pub fn contains_text(&self, needle: &str) -> bool {
        self.text
            .as_deref()
            .is_some_and(|text| text.contains(needle))
            || self
                .placeholder
                .as_deref()
                .is_some_and(|text| text.contains(needle))
            || self
                .title
                .as_deref()
                .is_some_and(|text| text.contains(needle))
            || self
                .message
                .as_deref()
                .is_some_and(|text| text.contains(needle))
            || self
                .children
                .iter()
                .any(|child| child.contains_text(needle))
            || self.items.iter().any(|item| item_contains(item, needle))
            || self.options.iter().any(|item| item_contains(item, needle))
            || self.links.iter().any(|item| item_contains(item, needle))
            || self.series.iter().any(|item| item_contains(item, needle))
            || self
                .trigger
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .footer
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .stack_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .shimmer_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .separator_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .content_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .list_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .row_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .jump_button_style
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || self
                .jump_button_renderer
                .as_ref()
                .is_some_and(|node| node.contains_text(needle))
            || [
                &self.content,
                &self.header,
                &self.label_content,
                &self.loading_content,
                &self.initial_content,
                &self.tooltip_content,
                &self.action,
                &self.code_block_actions,
                &self.table_actions,
                &self.last_column_content,
            ]
            .into_iter()
            .flatten()
            .any(|node| node.contains_text(needle))
            || [&self.prefix, &self.suffix, &self.empty, &self.description]
                .into_iter()
                .flatten()
                .any(|content| match content {
                    Content::Text(text) => text.contains(needle),
                    Content::Node(node) => node.contains_text(needle),
                })
            || self
                .context_menu
                .iter()
                .any(|item| item_contains(item, needle))
            || self
                .header_groups
                .iter()
                .flatten()
                .any(|item| item_contains(item, needle))
            || self.left.iter().any(|child| child.contains_text(needle))
            || self.right.iter().any(|child| child.contains_text(needle))
    }

    pub fn collection(&self) -> &[Item] {
        if !self.options.is_empty() {
            &self.options
        } else {
            &self.items
        }
    }

    pub fn string_value(&self) -> Option<String> {
        match &self.value {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            Some(Value::Bool(b)) => Some(b.to_string()),
            Some(Value::Null) | None => None,
            Some(other) => Some(other.to_string()),
        }
    }

    /// Selected ids. JSON arrays (accordion `:multiple`) stay as separate
    /// ids; a single string is one id. `null` / omitted is empty.
    pub fn string_values(&self) -> Vec<String> {
        match &self.value {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    Value::Null => None,
                    other => Some(other.to_string()),
                })
                .collect(),
            Some(Value::Null) | None => Vec::new(),
            Some(_) => self.string_value().into_iter().collect(),
        }
    }

    pub fn number_value(&self) -> Option<f32> {
        match &self.value {
            Some(Value::Number(n)) => n.as_f64().map(|n| n as f32),
            Some(Value::String(s)) => s.parse().ok(),
            _ => None,
        }
    }
}

fn item_contains(item: &Item, needle: &str) -> bool {
    item.label
        .as_deref()
        .is_some_and(|text| text.contains(needle))
        || item
            .text
            .as_deref()
            .is_some_and(|text| text.contains(needle))
        || item.id.as_deref().is_some_and(|text| text.contains(needle))
        || item
            .content
            .as_ref()
            .is_some_and(|node| node.contains_text(needle))
        || [
            &item.header,
            &item.footer,
            &item.display_content,
            &item.tooltip_content,
        ]
        .into_iter()
        .flatten()
        .any(|node| node.contains_text(needle))
        || item.suffix.as_ref().is_some_and(|content| match content {
            Content::Text(text) => text.contains(needle),
            Content::Node(node) => node.contains_text(needle),
        })
        || item
            .children
            .iter()
            .any(|child| child.contains_text(needle))
        || item.items.iter().any(|child| item_contains(child, needle))
        || item.cells.iter().any(|cell| cell.matches_text(needle))
        || item.keywords.iter().any(|word| word.contains(needle))
}

#[derive(Debug, Clone)]
pub enum Cmd {
    Provider {
        id: String,
        params: Value,
        response: async_channel::Sender<Result<Value, String>>,
    },
    Render,
    Callback {
        id: String,
        value: Option<Value>,
        /// Set on input submit so the following tree can force-sync that field.
        seq: Option<u64>,
    },
    /// Several callbacks from one native action. The worker invokes them
    /// against the same Clojure registry generation, then fetches one tree.
    CallbackBatch {
        callbacks: Vec<CallbackCall>,
        seq: Option<u64>,
    },
    Reload,
    DirectoryPicked {
        request_id: String,
        path: Option<String>,
        error: Option<String>,
        cancelled: bool,
    },
    PreviewCaptured {
        request_id: String,
        png: Option<String>,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum HostEvent {
    Ready {
        nrepl_port: u16,
        #[allow(dead_code)]
        app: String,
    },
    /// `callback_seq` is `Some` when this tree was fetched right after that submit.
    /// `themes` is Clojure-registered ThemeSets from the render response.
    Tree(Box<Node>, Option<u64>, Vec<ThemeSet>),
    /// Clojure state changed outside a callback. The renderer marks its
    /// semantic callback queue as waiting before asking the worker to export
    /// the replacement registry.
    RenderRequested,
    Error(String),
    PickDirectory {
        request_id: String,
        title: Option<String>,
    },
    RevealPath {
        path: String,
    },
    OpenPath {
        path: String,
    },
    CapturePreview {
        request_id: String,
    },
}

impl HostEvent {
    pub fn tree(node: Node, callback_seq: Option<u64>, themes: Vec<ThemeSet>) -> Self {
        Self::Tree(Box::new(node), callback_seq, themes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_title_bar_with_optional_traffic_light_position() {
        let bar: Node = serde_json::from_value(json!({
            "type": "title-bar",
            "height": 56,
            "traffic-light-position": [10, 19.5],
            "children": [{"type": "label", "text": "App"}]
        }))
        .unwrap();
        assert_eq!(bar.kind, "title-bar");
        assert_eq!(bar.height, Some(56.));
        assert_eq!(bar.traffic_light_position, Some([10., 19.5]));
        assert_eq!(bar.children[0].text.as_deref(), Some("App"));
        for value in [
            json!({"type": "title-bar"}),
            json!({"type": "title-bar", "traffic-light-position": null}),
        ] {
            let bar: Node = serde_json::from_value(value).unwrap();
            assert_eq!(bar.traffic_light_position, None);
        }
        for position in [json!([10]), json!([10, 19, 30]), json!(["10", 19])] {
            assert!(
                serde_json::from_value::<Node>(json!({
                    "type": "title-bar", "traffic-light-position": position
                }))
                .is_err()
            );
        }
    }

    #[test]
    fn decodes_v3_button_node() {
        let node: Node = serde_json::from_value(json!({
            "type": "button",
            "text": "+",
            "on-click": "cb-1",
            "primary": true
        }))
        .unwrap();
        assert_eq!(node.kind, "button");
        assert_eq!(node.text.as_deref(), Some("+"));
        assert_eq!(node.on_click.as_deref(), Some("cb-1"));
        assert!(node.primary);
    }

    #[test]
    fn decodes_button_alert_and_feedback_chrome() {
        let button: Node = serde_json::from_value(json!({
            "type": "button",
            "text": "More",
            "icon": "chevron-down",
            "loading": true,
            "loading-icon": "loader",
            "rounded": "none",
            "dropdown-caret": true,
            "toggled": true,
            "tab-index": 2,
            "tab-stop": false,
            "tooltip": "Open menu",
            "accessibility-label": "More actions",
            "role": "button"
        }))
        .unwrap();
        assert!(button.loading);
        assert_eq!(button.icon.as_deref(), Some("chevron-down"));
        assert_eq!(button.loading_icon.as_deref(), Some("loader"));
        assert_eq!(button.rounded, Some(json!("none")));
        assert!(button.dropdown_caret);
        assert_eq!(button.toggled, Some(true));
        assert_eq!(button.tab_index, Some(2.0));
        assert_eq!(button.tab_stop, Some(false));
        assert_eq!(button.role.as_deref(), Some("button"));

        let custom: Node = serde_json::from_value(json!({
            "type": "button",
            "text": "Delete",
            "variant": "custom",
            "custom-variant": {
                "color": "#b91c1c",
                "foreground": "#f8fafc",
                "hover": "#991b1b",
                "active": "#7f1d1d",
                "shadow": true
            }
        }))
        .unwrap();
        let spec = custom.custom_variant.as_ref().unwrap();
        assert_eq!(spec.color.as_deref(), Some("#b91c1c"));
        assert_eq!(spec.foreground.as_deref(), Some("#f8fafc"));
        assert_eq!(spec.hover.as_deref(), Some("#991b1b"));
        assert_eq!(spec.active.as_deref(), Some("#7f1d1d"));
        assert_eq!(spec.shadow, Some(true));
        assert!(custom.color.is_none());

        let caret: Node = serde_json::from_value(json!({
            "type": "button",
            "caret": true
        }))
        .unwrap();
        assert!(caret.dropdown_caret);
        assert!(
            serde_json::from_value::<Node>(json!({
                "type": "button",
                "caret": true,
                "dropdown-caret": false
            }))
            .is_err(),
            "both alias names on the wire are a Serde duplicate field"
        );

        let alert: Node = serde_json::from_value(json!({
            "type": "alert",
            "text": "Heads up",
            "banner": true,
            "visible": false,
            "icon": "info"
        }))
        .unwrap();
        assert!(alert.banner);
        assert_eq!(alert.visible, Some(false));
        assert_eq!(alert.icon.as_deref(), Some("info"));

        let badge: Node = serde_json::from_value(json!({
            "type": "badge",
            "count": 120,
            "max": 99,
            "color": "#3366ff",
            "icon": "bell"
        }))
        .unwrap();
        assert_eq!(badge.max, Some(99.0));
        assert_eq!(badge.color.as_deref(), Some("#3366ff"));
        assert_eq!(badge.icon.as_deref(), Some("bell"));

        let progress: Node = serde_json::from_value(json!({
            "type": "progress",
            "value": 40,
            "loading": true,
            "color": "#22c55e",
            "accessibility-label": "Upload"
        }))
        .unwrap();
        assert!(progress.loading);
        assert_eq!(progress.accessibility_label.as_deref(), Some("Upload"));

        let skeleton: Node = serde_json::from_value(json!({
            "type": "skeleton",
            "variant": "secondary"
        }))
        .unwrap();
        assert_eq!(skeleton.variant.as_deref(), Some("secondary"));

        let kbd: Node = serde_json::from_value(json!({
            "type": "kbd",
            "text": "ctrl-s",
            "appearance": false,
            "outline": true
        }))
        .unwrap();
        assert_eq!(kbd.appearance, Some(false));
        assert!(kbd.outline);
    }

    #[test]
    fn decodes_slider_and_select_nodes() {
        let slider: Node = serde_json::from_value(json!({
            "type": "slider",
            "value": 42.5,
            "min": 0,
            "max": 100,
            "step": 0.5,
            "on-change": "cb-2",
            "on-release": "cb-3",
            "orientation": "horizontal"
        }))
        .unwrap();
        assert_eq!(slider.kind, "slider");
        assert_eq!(slider.number_value(), Some(42.5));
        assert_eq!(slider.min, Some(0.0));
        assert_eq!(slider.max, Some(100.0));
        assert_eq!(slider.step, Some(0.5));
        assert_eq!(slider.on_release.as_deref(), Some("cb-3"));

        let range: Node = serde_json::from_value(json!({
            "type": "slider",
            "value": [20, 70],
            "range": true,
            "scale": "logarithmic",
            "reverse": true,
            "min": 0.25,
            "max": 4
        }))
        .unwrap();
        assert_eq!(range.value, Some(json!([20, 70])));
        assert!(range.range);
        assert_eq!(range.scale.as_deref(), Some("logarithmic"));
        assert!(range.reverse);

        let select: Node = serde_json::from_value(json!({
            "type": "select",
            "value": "clj",
            "placeholder": "Language",
            "options": [
                {"id": "clj", "label": "Clojure"},
                {"id": "rs", "label": "Rust"}
            ],
            "on-change": "cb-3",
            "searchable": true
        }))
        .unwrap();
        assert_eq!(select.string_value().as_deref(), Some("clj"));
        assert_eq!(select.collection().len(), 2);
        assert_eq!(select.collection()[0].id_or_label(), "clj");
        assert_eq!(select.collection()[1].label_or_id(), "Rust");
        assert!(select.searchable);
        assert_eq!(select.focus_ring, None);

        let grouped: Node = serde_json::from_value(json!({
            "type": "select",
            "value": "rs",
            "searchable": true,
            "cleanable": true,
            "title-prefix": "Lang: ",
            "menu-width": 280,
            "menu-max-h": 240,
            "search-placeholder": "Filter…",
            "empty": "No languages",
            "focus-ring": false,
            "options": [
                {
                    "label": "Lisp",
                    "items": [
                        {"id": "clj", "label": "Clojure"},
                        {"id": "cljs", "label": "ClojureScript", "display": "ClojureScript (cljs)"}
                    ]
                },
                {
                    "label": "Systems",
                    "items": [
                        {"id": "rs", "label": "Rust"},
                        {"id": "go", "label": "Go", "disabled": true}
                    ]
                }
            ]
        }))
        .unwrap();
        assert_eq!(grouped.string_value().as_deref(), Some("rs"));
        assert!(grouped.cleanable);
        assert_eq!(grouped.title_prefix.as_deref(), Some("Lang: "));
        assert_eq!(grouped.menu_width, Some(280.0));
        assert_eq!(grouped.menu_max_h, Some(240.0));
        assert_eq!(grouped.search_placeholder.as_deref(), Some("Filter…"));
        assert_eq!(grouped.empty.as_deref(), Some("No languages"));
        assert_eq!(grouped.focus_ring, Some(false));
        assert_eq!(grouped.collection().len(), 2);
        assert_eq!(grouped.collection()[0].label_or_id(), "Lisp");
        assert_eq!(
            grouped.collection()[0].items[1].display.as_deref(),
            Some("ClojureScript (cljs)")
        );
        assert!(grouped.collection()[1].items[1].disabled);

        let combo: Node = serde_json::from_value(json!({
            "type": "combobox",
            "value": "clj",
            "searchable": true,
            "cleanable": true,
            "menu-width": 280,
            "menu-max-h": 240,
            "search-placeholder": "Filter…",
            "empty": "No languages",
            "focus-ring": false,
            "appearance": false,
            "icon": "search",
            "check-icon": "check",
            "query": "clj",
            "options": [
                {
                    "label": "clj",
                    "items": [{"id": "clj", "label": "Clojure"}]
                }
            ]
        }))
        .unwrap();
        assert_eq!(combo.kind, "combobox");
        assert!(combo.cleanable);
        assert_eq!(combo.menu_width, Some(280.0));
        assert_eq!(combo.menu_max_h, Some(240.0));
        assert_eq!(combo.search_placeholder.as_deref(), Some("Filter…"));
        assert_eq!(combo.empty.as_deref(), Some("No languages"));
        assert_eq!(combo.focus_ring, Some(false));
        assert_eq!(combo.appearance, Some(false));
        assert_eq!(combo.icon.as_deref(), Some("search"));
        assert_eq!(combo.check_icon.as_deref(), Some("check"));
        assert_eq!(combo.query.as_deref(), Some("clj"));
        assert_eq!(combo.collection()[0].label_or_id(), "clj");
        assert_eq!(combo.collection()[0].items[0].id_or_label(), "clj");

        let omitted: Node = serde_json::from_value(json!({
            "type": "combobox",
            "value": "clj"
        }))
        .unwrap();
        assert!(omitted.query.is_none(), "omitted query is uncontrolled");

        let null_query: Node = serde_json::from_value(json!({
            "type": "combobox",
            "query": null
        }))
        .unwrap();
        assert!(
            null_query.query.is_none(),
            "JSON null is the same as omit: leave native query"
        );

        let cleared: Node = serde_json::from_value(json!({
            "type": "combobox",
            "query": ""
        }))
        .unwrap();
        assert_eq!(
            cleared.query.as_deref(),
            Some(""),
            "empty string is a controlled clear, not a release"
        );
    }

    #[test]
    fn decodes_tabs_switch_and_alert() {
        let tabs: Node = serde_json::from_value(json!({
            "type": "tabs",
            "value": "advanced",
            "variant": "underline",
            "items": [
                {"id": "general", "label": "General"},
                {"id": "advanced", "label": "Advanced"}
            ],
            "on-change": "cb-4"
        }))
        .unwrap();
        assert_eq!(tabs.string_value().as_deref(), Some("advanced"));
        assert_eq!(tabs.variant.as_deref(), Some("underline"));

        let switch: Node = serde_json::from_value(json!({
            "type": "switch",
            "checked": true,
            "text": "Notify",
            "on-change": "cb-5",
            "disabled": false,
            "tooltip": "Enable notifications"
        }))
        .unwrap();
        assert_eq!(switch.checked, Some(true));
        assert_eq!(switch.tooltip.as_deref(), Some("Enable notifications"));

        let alert: Node = serde_json::from_value(json!({
            "type": "alert",
            "text": "Saved",
            "title": "Done",
            "variant": "success",
            "on-close": "cb-6"
        }))
        .unwrap();
        assert_eq!(alert.on_close.as_deref(), Some("cb-6"));
        assert_eq!(alert.title.as_deref(), Some("Done"));
    }

    #[test]
    fn callback_request_omits_or_encodes_json_values() {
        let omitted = callback_request("cb-1", None);
        assert_eq!(omitted["op"], "callback");
        assert_eq!(omitted["callback-id"], "cb-1");
        assert!(omitted.get("value").is_none());

        assert_eq!(callback_request("cb-2", Some(json!(true)))["value"], true);
        assert_eq!(callback_request("cb-3", Some(json!(36.5)))["value"], 36.5);
        assert_eq!(callback_request("cb-4", Some(json!("clj")))["value"], "clj");
        assert_eq!(
            callback_request("cb-5", Some(Value::Null))["value"],
            Value::Null
        );
        assert_eq!(
            callback_request("cb-6", Some(json!(["a", "b"])))["value"],
            json!(["a", "b"])
        );
        let deferred = callback_rpc("cb-7", None, true);
        assert_eq!(deferred["defer-render"], true);
        assert!(callback_request("cb-8", None).get("defer-render").is_none());
    }

    #[test]
    fn defer_render_every_item_of_a_multi_callback_batch() {
        assert_eq!(defer_render_flags(0), Vec::<bool>::new());
        assert_eq!(defer_render_flags(1), vec![false]);
        assert_eq!(defer_render_flags(3), vec![true, true, true]);
    }

    #[test]
    fn send_callbacks_batches_multi_and_skips_empty() {
        let (tx, rx) = std::sync::mpsc::channel();
        send_callbacks(&tx, vec![]);
        assert!(rx.try_recv().is_err());

        send_callbacks(&tx, vec![CallbackCall::fire("cb-1")]);
        match rx.recv().unwrap() {
            Cmd::Callback { id, value, seq } => {
                assert_eq!(id, "cb-1");
                assert!(value.is_none());
                assert!(seq.is_none());
            }
            other => panic!("{other:?}"),
        }

        send_callbacks(
            &tx,
            vec![
                CallbackCall::fire("cb-1"),
                CallbackCall::with_value("cb-2", json!(false)),
            ],
        );
        match rx.recv().unwrap() {
            Cmd::CallbackBatch { callbacks, seq } => {
                assert_eq!(callbacks.len(), 2);
                assert!(seq.is_none());
                assert_eq!(callbacks[0], CallbackCall::fire("cb-1"));
                assert_eq!(callbacks[1].value, Some(json!(false)));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn native_action_helpers_preserve_order_and_payloads() {
        let list = list_activation_calls(Some("cb-12".into()), Some("cb-13".into()), "alpha");
        assert_eq!(list[0].id, "cb-12");
        assert_eq!(list[1].id, "cb-13");
        assert_eq!(list[0].value, Some(json!("alpha")));
        assert_eq!(list[1].value, Some(json!("alpha")));

        let ok = dialog_action_calls(
            Some("cb-ok".into()),
            Some("cb-close".into()),
            Some("cb-open".into()),
        );
        assert_eq!(
            ok.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["cb-ok", "cb-close", "cb-open"]
        );
        assert_eq!(ok[2].value, Some(json!(false)));
        assert_eq!(ok[0].value, None);

        let cancel = dialog_action_calls(Some("cb-cancel".into()), Some("cb-close".into()), None);
        assert_eq!(cancel[0].id, "cb-cancel");
        assert_eq!(cancel[1].id, "cb-close");

        let menu = menu_selection_calls(
            Some("cb-item".into()),
            Some("cb-menu".into()),
            &["copy".into()],
        );
        assert_eq!(menu[0], CallbackCall::fire("cb-item"));
        assert_eq!(menu[1], CallbackCall::with_value("cb-menu", json!("copy")));
        let nested = menu_selection_calls(
            None,
            Some("cb-menu".into()),
            &["project".into(), "open".into()],
        );
        assert_eq!(
            nested[0],
            CallbackCall::with_value("cb-menu", json!(["project", "open"]))
        );
        assert_eq!(menu_selection_payload(&["open".into()]), json!("open"));
        assert_eq!(
            menu_selection_payload(&["project".into(), "open".into()]),
            json!(["project", "open"])
        );

        let table = table_activation_calls(Some("cb-12".into()), Some("cb-13".into()), "ada");
        assert_eq!(
            table,
            list_activation_calls(Some("cb-12".into()), Some("cb-13".into()), "ada")
        );
        assert!(table_activation_calls(None, None, "ada").is_empty());
        assert_eq!(
            table_activation_calls(Some("cb-12".into()), None, "ada").len(),
            1
        );
        assert_eq!(
            table_activation_calls(None, Some("cb-13".into()), "ada").len(),
            1
        );

        let combo =
            combobox_activation_calls(Some("cb-12".into()), Some("cb-13".into()), json!("clj"));
        assert_eq!(combo[0].id, "cb-12");
        assert_eq!(combo[1].id, "cb-13");
        assert_eq!(combo[0].value, Some(json!("clj")));
        assert_eq!(combo[1].value, Some(json!("clj")));
        assert!(combobox_activation_calls(None, None, json!("clj")).is_empty());
        assert_eq!(
            combobox_activation_calls(Some("cb-12".into()), None, json!(["clj", "rs"])).len(),
            1
        );
    }

    #[test]
    fn combobox_activation_coalesce_batches_confirm_after_change() {
        let mut c = ComboboxActivationCoalesce::default();
        assert!(c.on_change(json!("clj")));
        assert!(
            !c.on_change(json!("clj")),
            "second Change must not stack another defer"
        );
        let pending = c.on_confirm();
        assert_eq!(pending, Some(json!("clj")));
        assert!(
            c.take_pending_change().is_none(),
            "Confirm consumes Change so the deferred flush is a no-op"
        );

        let mut change_only = ComboboxActivationCoalesce::default();
        assert!(change_only.on_change(json!("rs")));
        assert_eq!(change_only.take_pending_change(), Some(json!("rs")));

        let mut confirm_only = ComboboxActivationCoalesce::default();
        assert!(confirm_only.on_confirm().is_none());
    }

    #[test]
    fn slider_event_coalesce_batches_release_after_change() {
        let mut c = SliderEventCoalesce::default();
        assert!(c.on_change(json!(42.0)));
        assert!(
            !c.on_release(json!(42.0)),
            "same-tick Release must ride the Change defer"
        );
        assert_eq!(c.take_pending(), (Some(json!(42.0)), Some(json!(42.0))));

        let mut drag = SliderEventCoalesce::default();
        assert!(drag.on_change(json!(10.0)));
        assert!(!drag.on_change(json!(11.0)));
        assert_eq!(drag.take_pending(), (Some(json!(11.0)), None));

        let mut late = SliderEventCoalesce::default();
        assert!(late.on_change(json!(1.0)));
        assert_eq!(late.take_pending(), (Some(json!(1.0)), None));
        assert!(
            late.on_release(json!(1.0)),
            "a later effect schedules a semantic Release gesture"
        );
        assert_eq!(late.take_pending(), (None, Some(json!(1.0))));
    }

    #[test]
    fn table_click_coalesce_batches_double_click_not_single_or_suppress() {
        let mut c = TableClickCoalesce::default();
        assert!(c.on_select_row(1, false));
        assert_eq!(c.take_pending(), Some(TablePendingSelect::Row(1)));
        assert!(c.take_pending().is_none());

        assert!(!c.on_select_row(2, true));
        assert!(c.take_pending().is_none());

        assert!(c.on_select_row(0, false));
        assert!(c.on_double_clicked_row(0));
        assert!(c.take_pending().is_none());

        assert!(c.on_select_row(1, false));
        assert!(!c.on_double_clicked_row(2));
        assert_eq!(
            c.take_pending(),
            Some(TablePendingSelect::Row(1)),
            "mismatched DoubleClickedRow must not drop the pending select"
        );

        // A flush that runs before DoubleClickedRow splits one native
        // click into two cmds (the generation-crossing bug). Defer is
        // queued behind the already-pushed DoubleClickedRow emit.
        let mut premature = TableClickCoalesce::default();
        assert!(premature.on_select_row(0, false));
        assert_eq!(premature.take_pending(), Some(TablePendingSelect::Row(0)));
        assert!(
            !premature.on_double_clicked_row(0),
            "too-early flush leaves confirm as a second standalone callback"
        );
        let mut scheduled = TableClickCoalesce::default();
        assert!(scheduled.on_select_row(0, false));
        assert!(
            !scheduled.on_select_row(0, false),
            "second SelectRow before the deferred flush must not stack another callback"
        );
        assert!(scheduled.on_double_clicked_row(0));
        assert!(scheduled.take_pending().is_none());
        assert!(
            scheduled.on_select_row(1, false),
            "deferred flush must clear the schedule so a later click can fire"
        );

        let mut cell = TableClickCoalesce::default();
        assert!(cell.on_select_cell(0, 1, false));
        assert!(cell.on_double_clicked_cell(0, 1));
        assert!(cell.take_pending().is_none());
        assert!(cell.on_select_cell(2, 0, false));
        assert!(!cell.on_double_clicked_cell(2, 1));
        assert_eq!(
            cell.take_pending(),
            Some(TablePendingSelect::Cell { row: 2, col: 0 })
        );
        assert!(!cell.on_select_cell(0, 0, true));

        let (tx, rx) = std::sync::mpsc::channel();
        send_callbacks(
            &tx,
            table_activation_calls(Some("cb-12".into()), Some("cb-13".into()), "grace"),
        );
        match rx.recv().unwrap() {
            Cmd::CallbackBatch { callbacks, .. } => {
                assert_eq!(callbacks[0].id, "cb-12");
                assert_eq!(callbacks[1].id, "cb-13");
                assert_eq!(callbacks[0].value, Some(json!("grace")));
            }
            other => panic!("{other:?}"),
        }
        send_callbacks(
            &tx,
            table_activation_calls(Some("cb-12".into()), None, "grace"),
        );
        match rx.recv().unwrap() {
            Cmd::Callback { id, .. } => assert_eq!(id, "cb-12"),
            other => panic!("{other:?}"),
        }
        send_callbacks(
            &tx,
            table_activation_calls(None, Some("cb-13".into()), "grace"),
        );
        match rx.recv().unwrap() {
            Cmd::Callback { id, .. } => assert_eq!(id, "cb-13"),
            other => panic!("{other:?}"),
        }
        send_callbacks(
            &tx,
            table_activation_calls(
                Some("cb-12".into()),
                Some("cb-13".into()),
                table_cell_payload("ada", "lang"),
            ),
        );
        match rx.recv().unwrap() {
            Cmd::CallbackBatch { callbacks, .. } => {
                assert_eq!(
                    callbacks[0].value,
                    Some(json!({"row": "ada", "col": "lang"}))
                );
                assert_eq!(
                    callbacks[1].value,
                    Some(json!({"row": "ada", "col": "lang"}))
                );
            }
            other => panic!("{other:?}"),
        }
        send_callbacks(&tx, table_activation_calls(None, None, "grace"));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn input_change_coalesce_keeps_latest_value_and_one_flush() {
        let mut c = InputChangeCoalesce::default();
        assert!(c.on_change("a".into()));
        assert!(
            !c.on_change("ab".into()),
            "grouped undo emits one Change per history item; only the first schedules a flush"
        );
        assert!(!c.on_change("".into()));
        assert_eq!(c.take_pending(), Some("".into()));
        assert!(c.take_pending().is_none());
        assert!(
            !c.on_change("x".into()),
            "after send, further Changes wait for a new callback id"
        );
        assert!(
            c.on_ids_refreshed(),
            "tree apply with leftover text schedules one flush on the new id"
        );
        assert_eq!(c.take_pending(), Some("x".into()));
        assert!(
            !c.on_ids_refreshed(),
            "a tree with no pending edits must not emit again"
        );
        assert!(
            c.on_change("y".into()),
            "after ids refresh with no leftover, a later Change can schedule"
        );
        assert_eq!(c.take_pending(), Some("y".into()));
    }

    #[test]
    fn input_change_coalesce_clear_unsticks_in_flight() {
        let mut c = InputChangeCoalesce::default();
        assert!(c.on_change("a".into()));
        assert_eq!(c.take_pending(), Some("a".into()));
        c.clear();
        assert!(
            c.on_change("b".into()),
            "clear drops in-flight so a new edit can flush"
        );
        assert_eq!(c.take_pending(), Some("b".into()));
    }

    #[test]
    fn decodes_accordion_with_nested_content() {
        let node: Node = serde_json::from_value(json!({
            "type": "accordion",
            "value": "audio",
            "items": [{
                "id": "audio",
                "label": "Audio",
                "icon": "check",
                "content": {"type": "label", "text": "Speakers"}
            }]
        }))
        .unwrap();
        assert_eq!(node.string_value().as_deref(), Some("audio"));
        assert_eq!(node.collection()[0].id_or_label(), "audio");
        assert_eq!(node.collection()[0].icon.as_deref(), Some("check"));
        assert!(node.contains_text("Speakers"));
        assert_eq!(PROTOCOL_VERSION, 11);
    }

    #[test]
    fn accordion_multiple_value_is_a_json_array() {
        let node: Node = serde_json::from_value(json!({
            "type": "accordion",
            "value": ["audio", "audio,advanced"],
            "multiple": true,
            "items": [
                {"id": "audio", "label": "Audio"},
                {"id": "audio,advanced", "label": "Mixed"}
            ]
        }))
        .unwrap();
        assert_eq!(
            node.string_values(),
            vec!["audio".to_string(), "audio,advanced".to_string()]
        );
        assert!(node.multiple);
    }

    #[test]
    fn json_null_value_is_not_the_string_null() {
        let node: Node = serde_json::from_value(json!({
            "type": "select",
            "value": null,
            "options": [{"id": "clj", "label": "Clojure"}]
        }))
        .unwrap();
        assert_eq!(node.string_value(), None);
        assert!(node.string_values().is_empty());
    }

    #[test]
    fn decodes_description_list_columns_and_span() {
        let node: Node = serde_json::from_value(json!({
            "type": "description-list",
            "orientation": "horizontal",
            "columns": 2,
            "label-width": 160,
            "items": [
                {"label": "Host", "text": "GPUI", "span": 2},
                {"label": "UI", "text": "clj-gpui"}
            ]
        }))
        .unwrap();
        assert_eq!(node.orientation.as_deref(), Some("horizontal"));
        assert_eq!(node.columns, Some(2));
        assert_eq!(node.label_width, Some(160.0));
        assert_eq!(node.collection()[0].span, 2);
        assert_eq!(node.collection()[1].span, 0);
        let omitted: Node = serde_json::from_value(json!({
            "type": "description-list",
            "items": [{"label": "Host", "text": "GPUI"}]
        }))
        .unwrap();
        assert_eq!(omitted.columns, None);
        assert_eq!(omitted.orientation, None);
        assert_eq!(omitted.collection()[0].span, 0);
    }

    #[test]
    fn decodes_table_cell_span_on_the_node() {
        let node: Node = serde_json::from_value(json!({
            "type": "table-cell",
            "span": 2,
            "align": "end",
            "children": [{"type": "label", "text": "Total"}]
        }))
        .unwrap();
        assert_eq!(node.span, 2);
        assert_eq!(node.align.as_deref(), Some("end"));
        assert_eq!(node.children[0].text.as_deref(), Some("Total"));
        let omitted: Node = serde_json::from_value(json!({
            "type": "table-head",
            "children": [{"type": "label", "text": "Name"}]
        }))
        .unwrap();
        assert_eq!(omitted.span, 0);
    }

    #[test]
    fn decodes_table_accessibility_label() {
        let node: Node = serde_json::from_value(json!({
            "type": "table",
            "accessibility-label": "Recent invoices",
            "children": [{"type": "table-caption", "children": [{"type": "label", "text": "Invoices"}]}]
        }))
        .unwrap();
        assert_eq!(node.accessibility_label.as_deref(), Some("Recent invoices"));
        let omitted: Node = serde_json::from_value(json!({"type": "table"})).unwrap();
        assert_eq!(omitted.accessibility_label, None);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let node: Node = serde_json::from_value(json!({
            "type": "label",
            "text": "Hi",
            "future-field": {"nested": true}
        }))
        .unwrap();
        assert_eq!(node.kind, "label");
        assert_eq!(node.text.as_deref(), Some("Hi"));
    }

    #[test]
    fn decodes_text_clip_and_kit_label_keys() {
        let node: Node = serde_json::from_value(json!({
            "type": "label",
            "text": "Hello World",
            "truncate": true,
            "whitespace": "nowrap",
            "text-overflow": "ellipsis-middle",
            "line-clamp": 2,
            "overflow": "hidden",
            "overflow-hidden": true,
            "secondary": "Lovelace",
            "masked": true,
            "highlights": "Hel",
            "highlights-match": "prefix"
        }))
        .unwrap();
        assert!(node.truncate);
        assert_eq!(node.whitespace.as_deref(), Some("nowrap"));
        assert_eq!(node.text_overflow.as_deref(), Some("ellipsis-middle"));
        assert_eq!(node.line_clamp, Some(2.0));
        assert_eq!(node.overflow.as_deref(), Some("hidden"));
        assert!(node.overflow_hidden);
        assert_eq!(node.secondary.as_deref(), Some("Lovelace"));
        assert!(node.masked);
        assert_eq!(node.highlights.as_deref(), Some("Hel"));
        assert_eq!(node.highlights_match.as_deref(), Some("prefix"));
        let omitted: Node = serde_json::from_value(json!({"type": "label", "text": "Hi"})).unwrap();
        assert!(!omitted.truncate);
        assert!(omitted.whitespace.is_none());
        assert!(omitted.text_overflow.is_none());
        assert!(omitted.secondary.is_none());
        assert!(!omitted.masked);
        assert!(omitted.highlights.is_none());
    }

    #[test]
    fn decodes_input_chrome_keys() {
        let node: Node = serde_json::from_value(json!({
            "type": "input",
            "text": "secret",
            "cleanable": true,
            "appearance": false,
            "bordered": false,
            "focus-ring": false,
            "readonly": true,
            "mask-toggle": true,
            "content-type": "password",
            "prefix": "$",
            "suffix": "USD",
            "masked": true,
            "accessibility-label": "Amount"
        }))
        .unwrap();
        assert!(node.cleanable);
        assert_eq!(node.appearance, Some(false));
        assert_eq!(node.bordered, Some(false));
        assert_eq!(node.focus_ring, Some(false));
        assert!(node.readonly);
        assert!(node.mask_toggle);
        assert_eq!(node.content_type.as_deref(), Some("password"));
        assert_eq!(node.prefix.as_deref(), Some("$"));
        assert_eq!(node.suffix.as_deref(), Some("USD"));
        assert!(node.masked);
        assert_eq!(node.accessibility_label.as_deref(), Some("Amount"));
        let otp: Node = serde_json::from_value(json!({
            "type": "otp-input",
            "groups": 3
        }))
        .unwrap();
        assert_eq!(otp.groups, Some(3));
        let zero: Node = serde_json::from_value(json!({
            "type": "otp-input",
            "groups": 0
        }))
        .unwrap();
        assert_eq!(zero.groups, Some(0));
        let omitted: Node = serde_json::from_value(json!({"type": "input", "text": ""})).unwrap();
        assert!(!omitted.readonly);
        assert!(!omitted.mask_toggle);
        assert!(omitted.content_type.is_none());
        assert!(omitted.groups.is_none());
    }

    #[test]
    fn decodes_v5_overlay_and_row_nodes() {
        let dialog: Node = serde_json::from_value(json!({
            "type": "dialog",
            "open": true,
            "title": "Delete?",
            "variant": "confirm",
            "on-close": "cb-1",
            "on-ok": "cb-2",
            "on-cancel": "cb-3",
            "children": [{"type": "label", "text": "Undo?"}]
        }))
        .unwrap();
        assert_eq!(dialog.kind, "dialog");
        assert_eq!(dialog.open, Some(true));
        assert_eq!(dialog.on_ok.as_deref(), Some("cb-2"));
        assert_eq!(dialog.on_cancel.as_deref(), Some("cb-3"));
        assert_eq!(dialog.overlay_closable, None);
        assert!(dialog.contains_text("Undo?"));

        let chrome: Node = serde_json::from_value(json!({
            "type": "dialog",
            "ok-text": "Delete",
            "cancel-text": "Keep",
            "ok-variant": "danger",
            "cancel-variant": "ghost",
            "close-button": false,
            "keyboard": false
        }))
        .unwrap();
        assert_eq!(chrome.ok_text.as_deref(), Some("Delete"));
        assert_eq!(chrome.cancel_text.as_deref(), Some("Keep"));
        assert_eq!(chrome.ok_variant.as_deref(), Some("danger"));
        assert_eq!(chrome.cancel_variant.as_deref(), Some("ghost"));
        assert_eq!(chrome.close_button, Some(false));
        assert_eq!(chrome.keyboard, Some(false));

        let sheet: Node = serde_json::from_value(json!({
            "type": "sheet",
            "overlay": false,
            "resizable": false
        }))
        .unwrap();
        assert_eq!(sheet.overlay, Some(false));
        assert_eq!(sheet.resizable, Some(false));

        let note: Node = serde_json::from_value(json!({
            "type": "notification",
            "placement": "bottom-right",
            "icon": "bell"
        }))
        .unwrap();
        assert_eq!(note.placement.as_deref(), Some("bottom-right"));
        assert_eq!(note.icon.as_deref(), Some("bell"));

        let picker: Node = serde_json::from_value(json!({
            "type": "date-picker",
            "number-of-months": 2,
            "first-day-of-week": "mon",
            "appearance": false,
            "cleanable": true
        }))
        .unwrap();
        assert_eq!(picker.number_of_months, Some(2.0));
        assert_eq!(
            picker.first_day_of_week.as_ref().and_then(|v| v.as_str()),
            Some("mon")
        );
        assert_eq!(picker.appearance, Some(false));
        assert!(picker.cleanable);

        let colors: Node = serde_json::from_value(json!({
            "type": "color-picker",
            "featured-colors": ["#3366ff", "#22c55e"]
        }))
        .unwrap();
        assert_eq!(
            colors.featured_colors.as_deref(),
            Some(&["#3366ff".to_string(), "#22c55e".to_string()][..])
        );
        let empty_featured: Node = serde_json::from_value(json!({
            "type": "color-picker",
            "featured-colors": []
        }))
        .unwrap();
        assert_eq!(empty_featured.featured_colors.as_deref(), Some(&[][..]));
        let omitted_featured: Node = serde_json::from_value(json!({
            "type": "color-picker"
        }))
        .unwrap();
        assert_eq!(omitted_featured.featured_colors, None);
        let picker_chrome: Node = serde_json::from_value(json!({
            "type": "color-picker",
            "icon": "palette",
            "accessibility-label": "Accent",
            "placement": "bottom-right"
        }))
        .unwrap();
        assert_eq!(picker_chrome.icon.as_deref(), Some("palette"));
        assert_eq!(picker_chrome.accessibility_label.as_deref(), Some("Accent"));
        assert_eq!(picker_chrome.placement.as_deref(), Some("bottom-right"));

        let tabs: Node = serde_json::from_value(json!({
            "type": "tabs",
            "menu": true,
            "max-width": 120
        }))
        .unwrap();
        assert_eq!(tabs.menu, Some(true));
        assert_eq!(tabs.max_width, Some(120.0));

        let group: Node = serde_json::from_value(json!({
            "type": "toggle-group",
            "segmented": true,
            "value": ["bold"],
            "items": [
                {"id": "bold", "label": "Bold", "checked": true},
                {"id": "italic", "label": "Italic"}
            ]
        }))
        .unwrap();
        assert!(group.segmented);
        assert_eq!(group.string_values(), vec!["bold".to_string()]);

        let sidebar: Node = serde_json::from_value(json!({
            "type": "sidebar",
            "collapsible": "offcanvas"
        }))
        .unwrap();
        assert_eq!(
            sidebar.collapsible.as_ref().and_then(|v| v.as_str()),
            Some("offcanvas")
        );

        let settings: Node = serde_json::from_value(json!({
            "type": "settings",
            "sidebar-width": 200,
            "sidebar-size-range": [140, 280],
            "group-variant": "fill"
        }))
        .unwrap();
        assert_eq!(settings.sidebar_width, Some(200.0));
        assert_eq!(settings.sidebar_size_range, Some(json!([140, 280])));
        assert_eq!(settings.group_variant.as_deref(), Some("fill"));

        let md: Node = serde_json::from_value(json!({
            "type": "markdown",
            "selectable": false
        }))
        .unwrap();
        assert_eq!(md.selectable, Some(false));

        let popover: Node = serde_json::from_value(json!({
            "type": "popover",
            "open": false,
            "on-open-change": "cb-4",
            "trigger": {"type": "button", "text": "More"},
            "children": [{"type": "label", "text": "Hint"}]
        }))
        .unwrap();
        assert_eq!(popover.open, Some(false));
        assert_eq!(
            popover.trigger.as_ref().map(|n| n.kind.as_str()),
            Some("button")
        );
        assert!(popover.contains_text("Hint"));
        assert!(popover.contains_text("More"));

        let list: Node = serde_json::from_value(json!({
            "type": "list",
            "value": "alpha",
            "searchable": true,
            "search-placeholder": "Filter…",
            "selectable": false,
            "empty": "No rows",
            "has-more": true,
            "on-load-more": "cb-more",
            "on-change": "cb-5",
            "on-confirm": "cb-6",
            "items": [{"id": "alpha", "label": "Alpha"}, {"id": "beta", "label": "Beta"}]
        }))
        .unwrap();
        assert_eq!(list.string_value().as_deref(), Some("alpha"));
        assert!(list.searchable);
        assert_eq!(list.search_placeholder.as_deref(), Some("Filter…"));
        assert_eq!(list.selectable, Some(false));
        assert_eq!(list.empty.as_deref(), Some("No rows"));
        assert!(list.has_more);
        assert_eq!(list.on_load_more.as_deref(), Some("cb-more"));
        assert_eq!(list.on_confirm.as_deref(), Some("cb-6"));

        let table: Node = serde_json::from_value(json!({
            "type": "data-table",
            "value": "ada",
            "options": [{"id": "name", "label": "Name", "width": 120}],
            "items": [{"id": "ada", "cells": ["Ada", "Clojure"]}]
        }))
        .unwrap();
        assert_eq!(table.options[0].width, Some(120.0));
        assert_eq!(
            table.items[0].cells,
            vec![TableCell::text("Ada"), TableCell::text("Clojure")]
        );
        // `columns` stays the description-list u32; table columns live in `options`.
        assert_eq!(table.columns, None);
        assert!(table.contains_text("Ada"));

        let extras: Node = serde_json::from_value(json!({
            "type": "data-table",
            "value": {"row": "ada", "col": "lang"},
            "cell-selectable": true,
            "row-header": false,
            "row-height": 40,
            "export-generation": 2,
            "on-export": "cb-9",
            "stripe": true,
            "bordered": false,
            "scrollbar": false,
            "sortable": false,
            "col-movable": false,
            "col-resizable": false,
            "col-fixed": false,
            "loop-selection": false,
            "has-more": true,
            "load-more-threshold": 8,
            "on-sort": "cb-sort",
            "on-load-more": "cb-more",
            "empty": "No rows",
            "header-groups": [[{"label": "Identity", "span": 2}]],
            "options": [
                {"id": "name", "label": "Name", "align": "end", "selectable": false, "sort": "asc", "fixed": "left", "min-width": 40},
                {"id": "lang", "label": "Lang", "resizable": false}
            ],
            "items": [{"id": "ada", "cells": ["Ada", "Clojure"]}]
        }))
        .unwrap();
        assert_eq!(extras.cell_selectable, Some(true));
        assert_eq!(extras.row_header, Some(false));
        assert_eq!(extras.row_height, Some(40.0));
        assert_eq!(extras.export_generation, Some(json!(2)));
        assert_eq!(extras.on_export.as_deref(), Some("cb-9"));
        assert_eq!(extras.stripe, Some(true));
        assert_eq!(extras.bordered, Some(false));
        assert_eq!(extras.scrollbar, Some(false));
        assert_eq!(extras.sortable, Some(false));
        assert_eq!(extras.col_movable, Some(false));
        assert_eq!(extras.col_resizable, Some(false));
        assert_eq!(extras.col_fixed, Some(false));
        assert_eq!(extras.loop_selection, Some(false));
        assert!(extras.has_more);
        assert_eq!(extras.load_more_threshold, Some(8.0));
        assert_eq!(extras.on_sort.as_deref(), Some("cb-sort"));
        assert_eq!(extras.on_load_more.as_deref(), Some("cb-more"));
        assert_eq!(extras.empty.as_deref(), Some("No rows"));
        assert_eq!(extras.header_groups[0][0].span, 2);
        assert_eq!(extras.options[0].align.as_deref(), Some("end"));
        assert_eq!(extras.options[0].selectable, Some(false));
        assert_eq!(extras.options[0].sort.as_deref(), Some("asc"));
        assert_eq!(extras.options[0].fixed.as_deref(), Some("left"));
        assert_eq!(extras.options[0].min_width, Some(40.0));
        assert_eq!(extras.options[1].resizable, Some(false));
        assert_eq!(extras.value, Some(json!({"row": "ada", "col": "lang"})));
        assert_eq!(
            table_cell_payload("ada", "lang"),
            json!({"row": "ada", "col": "lang"})
        );
        assert_eq!(
            table_dump_payload(
                vec!["Name".into(), "Lang".into()],
                vec![vec!["Ada".into(), "Clojure".into()]]
            ),
            json!({"headers": ["Name", "Lang"], "rows": [["Ada", "Clojure"]]})
        );

        let widget_row: Node = serde_json::from_value(json!({
            "type": "data-table",
            "items": [{
                "id": "ada",
                "cells": [
                    "Ada",
                    {"type": "progress", "value": 72},
                    {"type": "tag", "text": "stable"}
                ]
            }]
        }))
        .unwrap();
        assert_eq!(widget_row.items[0].cells[0], TableCell::text("Ada"));
        assert_eq!(widget_row.items[0].cells[1].export_text(), "72");
        assert_eq!(
            widget_row.items[0].cells[1]
                .as_node()
                .map(|n| n.kind.as_str()),
            Some("progress")
        );
        assert_eq!(widget_row.items[0].cells[2].export_text(), "stable");
        assert!(widget_row.contains_text("72"));
        assert!(widget_row.contains_text("stable"));
        let scalars: Item = serde_json::from_value(json!({
            "cells": [45, true, null]
        }))
        .unwrap();
        assert_eq!(
            scalars.cells,
            vec![
                TableCell::text("45"),
                TableCell::text("true"),
                TableCell::text("")
            ]
        );

        let tree: Node = serde_json::from_value(json!({
            "type": "tree",
            "value": "lib",
            "items": [{
                "id": "src",
                "label": "src",
                "expanded": true,
                "items": [{"id": "lib", "label": "lib.rs"}]
            }]
        }))
        .unwrap();
        assert!(tree.items[0].expanded);
        assert_eq!(tree.items[0].items[0].id_or_label(), "lib");
        assert!(tree.contains_text("lib.rs"));
        assert_eq!(PROTOCOL_VERSION, 11);
    }

    #[test]
    fn decodes_pagination_progress_circle_shimmer() {
        let pagination: Node = serde_json::from_value(json!({
            "type": "pagination",
            "value": 3,
            "total": 10,
            "visible-pages": 5,
            "compact": true
        }))
        .unwrap();
        assert_eq!(pagination.kind, "pagination");
        assert_eq!(pagination.number_value(), Some(3.0));
        assert_eq!(pagination.total, Some(10.0));
        assert_eq!(pagination.visible_pages, Some(5.0));
        assert!(pagination.compact);

        let circle: Node = serde_json::from_value(json!({
            "type": "progress-circle",
            "value": 45,
            "loading": true,
            "color": "#3366ff",
            "accessibility-label": "Upload progress"
        }))
        .unwrap();
        assert_eq!(circle.kind, "progress-circle");
        assert!(circle.loading);
        assert_eq!(
            circle.accessibility_label.as_deref(),
            Some("Upload progress")
        );

        let shimmer: Node = serde_json::from_value(json!({
            "type": "shimmer",
            "text": "Thinking…",
            "duration": 1.5,
            "spread": 0.4,
            "reverse": true,
            "once": true,
            "highlight-color": "#ffffff"
        }))
        .unwrap();
        assert_eq!(shimmer.kind, "shimmer");
        assert_eq!(shimmer.duration, Some(1.5));
        assert_eq!(shimmer.spread, Some(0.4));
        assert!(shimmer.reverse);
        assert!(shimmer.once);
        assert_eq!(shimmer.highlight_color.as_deref(), Some("#ffffff"));

        let hover: Node = serde_json::from_value(json!({
            "type": "hover-card",
            "id": "hint",
            "open-delay": 0.2,
            "close-delay": 0.1,
            "placement": "bottom-left",
            "appearance": false,
            "on-open-change": "cb-hover",
            "trigger": {"type": "link", "href": "https://example.com", "text": "@ada"},
            "children": [{"type": "label", "text": "Ada Lovelace"}]
        }))
        .unwrap();
        assert_eq!(hover.kind, "hover-card");
        assert_eq!(hover.open_delay, Some(0.2));
        assert_eq!(hover.close_delay, Some(0.1));
        assert_eq!(hover.placement.as_deref(), Some("bottom-left"));
        assert_eq!(hover.appearance, Some(false));
        assert_eq!(hover.on_open_change.as_deref(), Some("cb-hover"));
        assert_eq!(
            hover.trigger.as_ref().map(|n| n.kind.as_str()),
            Some("link")
        );
        assert!(hover.contains_text("Ada Lovelace"));
        assert!(hover.contains_text("@ada"));

        let avatar: Node = serde_json::from_value(json!({
            "type": "avatar",
            "text": "Ada Lovelace",
            "src": "https://example.com/ada.png",
            "icon": "building-2"
        }))
        .unwrap();
        assert_eq!(avatar.src.as_deref(), Some("https://example.com/ada.png"));
        assert_eq!(avatar.icon.as_deref(), Some("building-2"));

        let group: Node = serde_json::from_value(json!({
            "type": "avatar-group",
            "limit": 5,
            "ellipsis": true,
            "children": [
                {"type": "avatar", "text": "Ada"},
                {"type": "avatar", "text": "Grace"}
            ]
        }))
        .unwrap();
        assert_eq!(group.kind, "avatar-group");
        assert_eq!(group.limit, Some(5.0));
        assert!(group.ellipsis);
        assert_eq!(group.children.len(), 2);
        assert_eq!(PROTOCOL_VERSION, 11);

        let message: Node = serde_json::from_value(json!({
            "type": "message",
            "id": "m1",
            "alignment": "end",
            "children": [
                {"type": "message-header", "text": "You", "content-inset": false},
                {"type": "message-content", "children": [
                    {"type": "bubble", "variant": "ghost", "text": "Hi"}
                ]},
                {"type": "message-footer", "text": "Delivered"}
            ]
        }))
        .unwrap();
        assert_eq!(message.kind, "message");
        assert_eq!(message.alignment.as_deref(), Some("end"));
        assert_eq!(message.children[0].content_inset, Some(false));
        assert_eq!(
            message.children[1].children[0].variant.as_deref(),
            Some("ghost")
        );

        let attachment: Node = serde_json::from_value(json!({
            "type": "attachment",
            "id": "file-1",
            "status": "uploading",
            "orientation": "vertical",
            "on-click": "cb-att"
        }))
        .unwrap();
        assert_eq!(attachment.status.as_deref(), Some("uploading"));
        assert_eq!(attachment.on_click.as_deref(), Some("cb-att"));

        let scroller: Node = serde_json::from_value(json!({
            "type": "message-scroller",
            "id": "chat",
            "scrollbar": false,
            "jump-button": false,
            "jump-button-label": "Latest",
            "jump-button-transition": 0.0,
            "bottom-fade": "#1a1b26",
            "height": 400
        }))
        .unwrap();
        assert_eq!(scroller.kind, "message-scroller");
        assert_eq!(scroller.scrollbar, Some(false));
        assert_eq!(scroller.jump_button, Some(false));
        assert_eq!(scroller.jump_button_label.as_deref(), Some("Latest"));
        assert_eq!(scroller.jump_button_transition, Some(0.0));
        assert_eq!(scroller.bottom_fade.as_deref(), Some("#1a1b26"));

        let scrolled: Node = serde_json::from_value(json!({
            "type": "message-scroller",
            "id": "chat",
            "scroll-to-item": "m1",
            "scroll-to-end": true,
            "scroll-generation": 2
        }))
        .unwrap();
        assert_eq!(scrolled.scroll_to_item, Some(json!("m1")));
        assert_eq!(scrolled.scroll_to_end, Some(true));
        assert_eq!(scrolled.scroll_generation, Some(json!(2)));

        let indexed: Node = serde_json::from_value(json!({
            "type": "message-scroller",
            "scroll-to-item": 0
        }))
        .unwrap();
        assert_eq!(indexed.scroll_to_item, Some(json!(0)));
        assert!(indexed.scroll_to_end.is_none());
        assert!(indexed.scroll_generation.is_none());

        let nav: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "id": "nav",
            "value": ["home", "detail"],
            "duration": 0.22,
            "motion": "immediate",
            "transition-style": "slide",
            "overflow": "hidden",
            "overflow-hidden": true,
            "reuse-forward": false,
            "replace-generation": 2,
            "on-forward-change": "cb-forward",
            "item": {
                "match": [
                    {"phase": "entering", "operation": ["push", "replace"],
                     "left": {"from": 1, "to": 0}, "opacity": {"from": 0.35, "to": 1}},
                    {"phase": "exiting", "operation": "pop",
                     "left": {"from": 0, "to": 1}}
                ]
            },
            "height": 180,
            "children": [
                {"type": "nav-page", "id": "home", "children": [{"type": "label", "text": "Home"}]},
                {"type": "nav-page", "id": "detail", "children": [{"type": "button", "text": "Back"}]}
            ]
        }))
        .unwrap();
        assert_eq!(nav.kind, "nav-stack");
        assert_eq!(
            nav.string_values(),
            vec!["home".to_string(), "detail".to_string()]
        );
        assert_eq!(nav.duration, Some(0.22));
        assert_eq!(nav.motion.as_deref(), Some("immediate"));
        assert_eq!(nav.transition_style.as_deref(), Some("slide"));
        assert_eq!(nav.overflow.as_deref(), Some("hidden"));
        assert!(nav.overflow_hidden);
        assert_eq!(nav.reuse_forward, Some(false));
        assert_eq!(nav.replace_generation, Some(json!(2)));
        assert_eq!(nav.on_forward_change.as_deref(), Some("cb-forward"));
        match nav.item.as_ref() {
            Some(NavItemWire::Spec(spec)) => {
                assert_eq!(spec.cases.len(), 2);
                assert_eq!(spec.cases[0].phase.as_deref(), Some("entering"));
                assert_eq!(
                    spec.cases[0].left,
                    Some(NavScalar::Lerp { from: 1.0, to: 0.0 })
                );
                assert_eq!(
                    spec.cases[0].opacity,
                    Some(NavScalar::Lerp {
                        from: 0.35,
                        to: 1.0
                    })
                );
                assert_eq!(spec.cases[1].operation, Some(json!("pop")));
            }
            other => panic!("expected item spec, got {other:?}"),
        }
        let named: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "item": "slide"
        }))
        .unwrap();
        assert_eq!(named.item, Some(NavItemWire::Named("slide".into())));
        let arms: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "item": [{"phase": "present", "left": 0}]
        }))
        .unwrap();
        match arms.item {
            Some(NavItemWire::Cases(cases)) => {
                assert_eq!(cases[0].phase.as_deref(), Some("present"));
                assert_eq!(cases[0].left, Some(NavScalar::Const(0.0)));
            }
            other => panic!("expected item cases, got {other:?}"),
        }
        let dropped: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "item": false,
            "transition-style": "slide"
        }))
        .unwrap();
        assert_eq!(dropped.item, Some(NavItemWire::Flag(false)));
        assert_eq!(dropped.transition_style.as_deref(), Some("slide"));
        let styled: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "item": {"padding": 8, "color": "#eeeeee", "match": []}
        }))
        .unwrap();
        match styled.item {
            Some(NavItemWire::Spec(spec)) => {
                assert_eq!(spec.style.padding, Some(8.0));
                assert_eq!(spec.style.color.as_deref(), Some("#eeeeee"));
                assert!(spec.cases.is_empty());
            }
            other => panic!("expected styled spec, got {other:?}"),
        }
        let bools: Node = serde_json::from_value(json!({
            "type": "nav-stack",
            "item": {
                "shadow": true,
                "strikethrough": true,
                "match": [{"phase": "present", "shadow": false, "strikethrough": false}]
            }
        }))
        .unwrap();
        match bools.item {
            Some(NavItemWire::Spec(spec)) => {
                assert_eq!(spec.style.shadow, Some(true));
                assert_eq!(spec.style.strikethrough, Some(true));
                assert_eq!(spec.cases[0].style.shadow, Some(false));
                assert_eq!(spec.cases[0].style.strikethrough, Some(false));
            }
            other => panic!("expected bool overlay spec, got {other:?}"),
        }
        assert_eq!(nav.children.len(), 2);
        assert_eq!(nav.children[0].kind, "nav-page");
        assert_eq!(nav.children[0].id.as_deref(), Some("home"));

        let marker: Node = serde_json::from_value(json!({
            "type": "marker",
            "text": "Today",
            "variant": "separator",
            "loading": true,
            "loading-style": "shimmer",
            "role": "status",
            "id": "day"
        }))
        .unwrap();
        assert_eq!(marker.loading_style.as_deref(), Some("shimmer"));
        assert_eq!(marker.role.as_deref(), Some("status"));
        assert!(marker.loading);

        let styled: Node = serde_json::from_value(json!({
            "type": "message",
            "stack-style": {"gap": 8, "padding": 4, "bg": "#111111"},
            "children": [{"type": "bubble-content", "bg": "#222222", "text": "hi"}]
        }))
        .unwrap();
        assert_eq!(styled.stack_style.as_ref().unwrap().gap, Some(8.0));
        assert_eq!(styled.stack_style.as_ref().unwrap().padding, Some(4.0));
        assert_eq!(
            styled.stack_style.as_ref().unwrap().bg.as_deref(),
            Some("#111111")
        );
        assert!(styled.stack_style.as_ref().unwrap().kind.is_empty());

        let scroller_styles: Node = serde_json::from_value(json!({
            "type": "message-scroller",
            "jump-button-label": "Jump tooltip",
            "content-style": {"padding": 8},
            "list-style": {"gap": 4},
            "row-style": {"padding": 2},
            "jump-button-style": {"bg": "#1a1b26"},
            "jump-button-renderer": {
                "text": "Latest",
                "variant": "primary",
                "control-size": "small",
                "icon": "arrow-down"
            }
        }))
        .unwrap();
        assert_eq!(
            scroller_styles.jump_button_label.as_deref(),
            Some("Jump tooltip")
        );
        assert_eq!(
            scroller_styles
                .jump_button_renderer
                .as_ref()
                .unwrap()
                .text
                .as_deref(),
            Some("Latest")
        );
        assert_eq!(
            scroller_styles.content_style.as_ref().unwrap().padding,
            Some(8.0)
        );
        assert_eq!(scroller_styles.list_style.as_ref().unwrap().gap, Some(4.0));
        assert_eq!(
            scroller_styles.row_style.as_ref().unwrap().padding,
            Some(2.0)
        );
        assert_eq!(
            scroller_styles
                .jump_button_renderer
                .as_ref()
                .unwrap()
                .control_size
                .as_deref(),
            Some("small")
        );

        let marker_style: Node = serde_json::from_value(json!({
            "type": "marker",
            "shimmer-style": {
                "duration": 1.5,
                "spread": 0.4,
                "reverse": true,
                "once": true,
                "highlight-color": "#ffffff"
            },
            "separator-style": {"color": "#7aa2f7"}
        }))
        .unwrap();
        assert_eq!(
            marker_style.shimmer_style.as_ref().unwrap().duration,
            Some(1.5)
        );
        assert!(marker_style.shimmer_style.as_ref().unwrap().reverse);
        assert_eq!(
            marker_style
                .separator_style
                .as_ref()
                .unwrap()
                .color
                .as_deref(),
            Some("#7aa2f7")
        );
    }

    #[test]
    fn menu_separator_and_nested_items() {
        let node: Node = serde_json::from_value(json!({
            "type": "dropdown-menu",
            "items": [
                {"id": "copy", "label": "Copy"},
                {"separator": true},
                {
                    "id": "more",
                    "label": "More",
                    "items": [{"id": "paste", "label": "Paste"}]
                }
            ]
        }))
        .unwrap();
        assert!(node.items[1].is_separator());
        assert_eq!(node.items[2].items[0].id_or_label(), "paste");

        let split: Node = serde_json::from_value(json!({
            "type": "dropdown-button",
            "items": [{"id": "csv", "label": "CSV"}],
            "trigger": {
                "type": "button",
                "text": "Export",
                "control-size": "small",
                "selected": true,
                "outline": true
            },
            "variant": "warning",
            "selected": true,
            "placement": "bottom-left"
        }))
        .unwrap();
        assert_eq!(split.kind, "dropdown-button");
        assert_eq!(split.items[0].id_or_label(), "csv");
        assert_eq!(
            split.trigger.as_ref().unwrap().text.as_deref(),
            Some("Export")
        );
        assert_eq!(
            split.trigger.as_ref().unwrap().control_size.as_deref(),
            Some("small")
        );
        assert!(split.trigger.as_ref().unwrap().selected);
        assert!(split.trigger.as_ref().unwrap().outline);
        assert_eq!(split.variant.as_deref(), Some("warning"));
        assert!(split.selected);
        assert_eq!(split.placement.as_deref(), Some("bottom-left"));
        assert_eq!(PROTOCOL_VERSION, 11);
    }

    #[test]
    fn decodes_native_menu_command_status_bar() {
        let menu: Node = serde_json::from_value(json!({
            "type": "native-menu",
            "id": "edit-menu",
            "open": true,
            "position": [120, 40],
            "on-change": "cb-menu",
            "on-open-change": "cb-open",
            "items": [
                {"id": "copy", "label": "Copy", "on-click": "cb-copy"},
                {"separator": true},
                {"id": "wrap", "label": "Word wrap", "checked": true, "icon": "check"},
                {"id": "share", "label": "Share", "disabled": true,
                 "items": [{"id": "link", "label": "Copy link"}]}
            ]
        }))
        .unwrap();
        assert_eq!(menu.kind, "native-menu");
        assert_eq!(menu.open, Some(true));
        assert_eq!(menu.position.as_deref(), Some(&[120.0, 40.0][..]));
        assert_eq!(menu.items[2].checked, Some(true));
        assert_eq!(menu.items[2].icon.as_deref(), Some("check"));
        assert!(menu.items[3].disabled);
        assert_eq!(menu.items[3].items[0].id_or_label(), "link");
        assert!(menu.contains_text("Word wrap"));

        let command: Node = serde_json::from_value(json!({
            "type": "command",
            "id": "palette",
            "searchable": true,
            "filterable": false,
            "placeholder": "Type a command…",
            "query": "fi",
            "bordered": false,
            "menu-max-h": 220,
            "on-change": "cb-cmd",
            "on-select": "cb-sel",
            "on-confirm": "cb-confirm",
            "on-query": "cb-query",
            "on-cancel": "cb-cancel",
            "items": [
                {"id": "copy", "label": "Copy", "keywords": ["duplicate"], "icon": "copy"},
                {"label": "Edit", "items": [{"id": "find", "label": "Find"}]}
            ]
        }))
        .unwrap();
        assert_eq!(command.kind, "command");
        assert!(command.searchable);
        assert_eq!(command.filterable, Some(false));
        assert_eq!(command.query.as_deref(), Some("fi"));
        assert_eq!(command.bordered, Some(false));
        assert_eq!(command.menu_max_h, Some(220.0));
        assert_eq!(command.on_select.as_deref(), Some("cb-sel"));
        assert_eq!(command.on_confirm.as_deref(), Some("cb-confirm"));
        assert_eq!(command.on_query.as_deref(), Some("cb-query"));
        assert_eq!(command.items[0].keywords, vec!["duplicate".to_string()]);
        assert_eq!(command.items[1].items[0].id_or_label(), "find");

        let bar: Node = serde_json::from_value(json!({
            "type": "status-bar",
            "left": [{"type": "label", "text": "Ln 1"}],
            "right": [{"type": "label", "text": "UTF-8"}],
            "children": [{"type": "label", "text": "Ready"}]
        }))
        .unwrap();
        assert_eq!(bar.kind, "status-bar");
        assert!(bar.contains_text("Ln 1"));
        assert!(bar.contains_text("UTF-8"));
        assert!(bar.contains_text("Ready"));
        assert_eq!(PROTOCOL_VERSION, 11);
    }

    #[test]
    fn decodes_v6_product_nodes() {
        let sheet: Node = serde_json::from_value(json!({
            "type": "sheet",
            "open": true,
            "placement": "left",
            "title": "Inspect",
            "footer": {"type": "button", "text": "Done"}
        }))
        .unwrap();
        assert_eq!(sheet.placement.as_deref(), Some("left"));
        assert!(sheet.contains_text("Done"));

        let note: Node = serde_json::from_value(json!({
            "type": "notification",
            "variant": "success",
            "title": "Saved",
            "message": "ok",
            "autohide": false
        }))
        .unwrap();
        assert_eq!(note.autohide, Some(false));
        assert_eq!(note.message.as_deref(), Some("ok"));

        let chart: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "line",
            "items": [{"id": "a", "label": "A", "value": 3.5}]
        }))
        .unwrap();
        assert_eq!(chart.items[0].number_value(), Some(3.5));

        let hbar: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "bar",
            "alignment": "left",
            "labels": true,
            "value-axis": true,
            "items": [{"id": "src", "label": "src", "value": 412, "color": "#3366ff"}]
        }))
        .unwrap();
        assert_eq!(hbar.alignment.as_deref(), Some("left"));
        assert_eq!(hbar.labels, Some(true));
        assert_eq!(hbar.value_axis, Some(true));
        assert_eq!(hbar.items[0].color.as_deref(), Some("#3366ff"));

        let candle: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "candlestick",
            "items": [{"label": "Mon", "open": 100, "high": 110, "low": 95, "close": 105}]
        }))
        .unwrap();
        assert_eq!(candle.items[0].open, Some(100.0));
        assert_eq!(candle.items[0].close, Some(105.0));

        let sankey: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "sankey",
            "node-align": "left",
            "value-scale": "sqrt",
            "items": [{"id": "rev", "label": "Revenue"}],
            "links": [{"source": "rev", "target": "cost", "value": 55}]
        }))
        .unwrap();
        assert_eq!(sankey.node_align.as_deref(), Some("left"));
        assert_eq!(sankey.value_scale.as_deref(), Some("sqrt"));
        assert_eq!(sankey.links[0].source.as_deref(), Some("rev"));
        assert_eq!(sankey.links[0].number_value(), Some(55.0));

        let radar: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "radar",
            "items": [{"label": "Speed", "values": [80, 60]}],
            "series": [{"id": "desktop", "label": "Desktop"}]
        }))
        .unwrap();
        assert!(radar.items[0].values.as_ref().unwrap().is_array());
        assert_eq!(radar.series[0].label_or_id(), "Desktop");

        let date: Node = serde_json::from_value(json!({
            "type": "date-picker",
            "value": "2026-09-02",
            "range": true
        }))
        .unwrap();
        assert!(date.range);
        assert_eq!(date.string_value().as_deref(), Some("2026-09-02"));

        let table: Node = serde_json::from_value(json!({
            "type": "table",
            "text": "Invoices",
            "options": [{"label": "Amount", "align": "end", "width": 80.0}],
            "items": [
                {"cells": ["Ada", "$250"]},
                {"cells": ["Total"], "variant": "footer"}
            ]
        }))
        .unwrap();
        assert_eq!(table.text.as_deref(), Some("Invoices"));
        assert_eq!(table.options[0].align.as_deref(), Some("end"));
        assert_eq!(table.items[1].variant.as_deref(), Some("footer"));
    }

    #[test]
    fn decodes_gpui_kit_061_surface_options() {
        let button: Node = serde_json::from_value(json!({
            "type": "button",
            "icon": "accessibility",
            "icon-svg": "<svg><text>λ</text></svg>",
            "tooltip": "Explain",
            "tooltip-placement": "left"
        }))
        .unwrap();
        assert_eq!(button.icon.as_deref(), Some("accessibility"));
        assert_eq!(
            button.icon_svg.as_deref(),
            Some("<svg><text>λ</text></svg>")
        );
        assert_eq!(button.tooltip_placement.as_deref(), Some("left"));

        let editor: Node = serde_json::from_value(json!({
            "type": "editor",
            "auto-close": false,
            "smart-indent": false
        }))
        .unwrap();
        assert_eq!(editor.auto_close, Some(false));
        assert_eq!(editor.smart_indent, Some(false));

        let markdown: Node = serde_json::from_value(json!({
            "type": "markdown",
            "frontmatter": true
        }))
        .unwrap();
        assert!(markdown.frontmatter);

        let sidebar: Node = serde_json::from_value(json!({
            "type": "sidebar",
            "items": [{
                "id": "inbox",
                "label": "Inbox",
                "icon-svg": "<svg><path d='M0 0'/></svg>",
                "style": {"bg": "#112233", "padding": 6},
                "label-style": {"color": "#ffffff", "font-weight": "bold"}
            }]
        }))
        .unwrap();
        let item = &sidebar.items[0];
        assert!(item.icon_svg.as_deref().unwrap().contains("<path"));
        assert_eq!(item.style.as_ref().and_then(|n| n.padding), Some(6.0));
        assert_eq!(
            item.label_style
                .as_ref()
                .and_then(|n| n.font_weight.as_deref()),
            Some("bold")
        );
    }
}
