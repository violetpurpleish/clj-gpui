//! Product widgets that sit on the v6 protocol: dates, colors, charts,
//! markdown, virtual lists, settings fields, dock panels, and nav stacks.
//!
//! Overlay sheet/notification collection lives in `overlay`. Slot maps and
//! `RootView::render_node` arms stay in `renderer`.

use crate::mapping;
use crate::protocol::{
    self, ChartLabelLine, Cmd, Item, NavItemCase, NavItemSpec, NavItemWire, NavScalar, Node,
    StyledKeys,
};
use gpui::{
    AnyElement, App, Axis, Background, Bounds, Context, Corners, Entity, EntityId, EventEmitter,
    FocusHandle, Focusable, Hsla, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, size,
};
use gpui_component::{
    ActiveTheme as _, Colorize as _, Placement, Side, VirtualListScrollHandle,
    calendar::Date,
    chart::{
        AreaChart, BarChart, CandlestickChart, LineChart, PieChart, RadarChart, RadarLabel,
        RadialBarChart, SankeyChart, SankeyLabel, ScatterChart,
    },
    dock::{Panel as StyledPanel, PanelControl, PanelEvent},
    h_virtual_list,
    input::InputState,
    plot::shape::{BarAlignment, SankeyAlign, SankeyLink, SankeyValueScale},
    setting::{
        NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, SettingSection,
        Settings,
    },
    text::{FrontmatterPlugin, MarkdownExtensions, TextView},
    v_flex, v_virtual_list,
};
use gpui_kit as gpui;
use gpui_kit::component as gpui_component;
use jiff::civil::Date as CivilDate;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::mpsc;

pub fn parse_iso_date(text: &str) -> Option<CivilDate> {
    let text = text.trim();
    CivilDate::strptime("%Y-%m-%d", text)
        .or_else(|_| CivilDate::strptime("%Y/%m/%d", text))
        .ok()
}

pub fn format_iso_date(date: CivilDate) -> String {
    date.strftime("%Y-%m-%d").to_string()
}

pub fn parse_hex_color(text: &str) -> Option<Hsla> {
    Hsla::parse_hex(text.trim()).ok()
}

pub fn format_hex_color(color: Hsla) -> String {
    color.to_hex()
}

pub fn color_from_node(node: &Node) -> Option<Hsla> {
    node.string_value()
        .or_else(|| node.text.clone())
        .and_then(|s| parse_hex_color(&s))
}

pub fn color_event_payload(color: Option<Hsla>) -> Value {
    match color.map(format_hex_color) {
        Some(hex) => json!(hex),
        None => Value::Null,
    }
}

/// How to sync a reused `ColorPickerState` with Clojure's controlled value.
///
/// gpui-component 0.5.1 `set_value` takes a concrete `Hsla` (`update_value`
/// is private). Clearing `Some(color)` → `None` recreates the state entity
/// so we do not fake a transparent/black swatch. Recreate does not emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSync {
    Keep,
    Set,
    RecreateClear,
}

pub fn color_sync(wanted: Option<Hsla>, current: Option<Hsla>) -> ColorSync {
    match (wanted, current) {
        (Some(wanted), Some(current)) if format_hex_color(wanted) == format_hex_color(current) => {
            ColorSync::Keep
        }
        (Some(_), _) => ColorSync::Set,
        (None, None) => ColorSync::Keep,
        (None, Some(_)) => ColorSync::RecreateClear,
    }
}

/// One Kit history operation in a trail-sync plan.
///
/// Clojure owns the trail. The host preserves the longest matching active
/// prefix, then applies native `pop` / `pop_to_root` / `forward` / `push` /
/// `replace`. `Rebuild` (`clear` + immediate pushes) is last resort: empty
/// current, explicit `[]`, or a root id that cannot be `replace`d.
/// `forward` is Kit-internal order: last is nearest. Growing by an id that
/// matches that nearest entry is `Forward` unless `reuse_forward` is false
/// (fresh `Push`, which discards the forward branch). `Replace` does not
/// inspect forward. `Push` and `Rebuild` clear it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavTrailStep {
    Push(String),
    Pop,
    Forward,
    PopToRoot,
    Replace(String),
    Rebuild(Vec<String>),
}

/// Kit operations that take `current` to `desired`. Empty means leave.
pub fn nav_trail_sync(
    current: &[String],
    desired: &[String],
    forward: &[String],
    reuse_forward: bool,
) -> Vec<NavTrailStep> {
    if current == desired {
        return Vec::new();
    }
    if desired.is_empty() {
        return vec![NavTrailStep::Rebuild(Vec::new())];
    }
    if current.is_empty() {
        return vec![NavTrailStep::Rebuild(desired.to_vec())];
    }

    let prefix = current
        .iter()
        .zip(desired.iter())
        .take_while(|(a, b)| a == b)
        .count();

    if current.len() == desired.len() && prefix + 1 == current.len() {
        return vec![NavTrailStep::Replace(desired[prefix].clone())];
    }
    if prefix == 0 {
        return vec![NavTrailStep::Rebuild(desired.to_vec())];
    }

    let mut steps = Vec::new();
    let mut sim_current = current.to_vec();
    let mut sim_forward = forward.to_vec();
    let pops = sim_current.len() - prefix;
    if prefix == 1 && pops > 1 {
        steps.push(NavTrailStep::PopToRoot);
        while sim_current.len() > 1 {
            if let Some(id) = sim_current.pop() {
                sim_forward.push(id);
            }
        }
    } else {
        for _ in 0..pops {
            steps.push(NavTrailStep::Pop);
            if let Some(id) = sim_current.pop() {
                sim_forward.push(id);
            }
        }
    }

    for id in &desired[prefix..] {
        if reuse_forward && sim_forward.last() == Some(id) {
            steps.push(NavTrailStep::Forward);
            sim_current.push(sim_forward.pop().expect("nearest forward id"));
        } else {
            steps.push(NavTrailStep::Push(id.clone()));
            sim_current.push(id.clone());
            sim_forward.clear();
        }
    }
    steps
}

/// Kit `forward_views()` order: nearest first (the id `forward()` restores).
/// `forward` is Kit-internal order (last is nearest).
pub fn nav_forward_view_ids<T>(forward: &[(String, T)]) -> Vec<String> {
    forward.iter().rev().map(|(id, _)| id.clone()).collect()
}

/// Kit `Transition` seconds. `None` / non-finite / ≤0 means no animation.
pub fn nav_transition_secs(duration: Option<f32>) -> Option<f32> {
    duration.filter(|n| n.is_finite() && *n > 0.0)
}

/// Per-op Kit `NavMotion`. A stack without a transition is always immediate.
pub fn nav_motion(duration: Option<f32>, motion: Option<&str>) -> gpui::base::NavMotion {
    if nav_transition_secs(duration).is_none() {
        return gpui::base::NavMotion::Immediate;
    }
    match motion.map(crate::catalog::normalize).as_deref() {
        Some("immediate") => gpui::base::NavMotion::Immediate,
        _ => gpui::base::NavMotion::Animated,
    }
}

pub fn nav_page_id(node: &Node) -> Option<String> {
    if node.kind != "nav-page" {
        return None;
    }
    node.id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

/// Catalog pages in tree order. Only `nav-page` children with an id.
/// Duplicate catalog ids keep both rows; lookup uses the last template.
pub fn nav_catalog(node: &Node) -> Vec<(String, Node)> {
    node.children
        .iter()
        .filter_map(|child| nav_page_id(child).map(|id| (id, child.clone())))
        .collect()
}

/// Catalog ids that appear more than once, sorted. Repeated ids on the
/// active trail are valid (distinct entities); duplicate *templates* share
/// a HashMap key so lookup uses the last row.
pub fn nav_duplicate_catalog_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    use std::collections::HashMap;
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for id in ids {
        *counts.entry(id).or_insert(0) += 1;
    }
    let mut dups: Vec<String> = counts
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(id, _)| id.to_string())
        .collect();
    dups.sort();
    dups
}

/// Controlled trail from Clojure `value`.
///
/// Omitted / null is the first catalog page. Only explicit `[]` clears.
/// An explicit trail that names an unknown page is invalid: the host must
/// leave the native stack unchanged rather than dropping unknown ids
/// (which would turn a typo into Pop or Clear).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavDesired {
    Default,
    Clear,
    Trail(Vec<String>),
    Invalid {
        trail: Vec<String>,
        unknown: Vec<String>,
    },
}

pub fn nav_desired(node: &Node, catalog_ids: &[String]) -> NavDesired {
    let known = |id: &str| catalog_ids.iter().any(|c| c == id);
    match &node.value {
        None | Some(Value::Null) => NavDesired::Default,
        Some(Value::Array(items)) if items.is_empty() => NavDesired::Clear,
        _ => {
            let trail = node.string_values();
            let unknown: Vec<String> = trail.iter().filter(|id| !known(id)).cloned().collect();
            if unknown.is_empty() {
                NavDesired::Trail(trail)
            } else {
                NavDesired::Invalid { trail, unknown }
            }
        }
    }
}

impl NavDesired {
    /// Resolved trail ids. `None` for an invalid controlled trail.
    pub fn ids(self, catalog_ids: &[String]) -> Option<Vec<String>> {
        match self {
            Self::Default => Some(catalog_ids.iter().take(1).cloned().collect()),
            Self::Clear => Some(Vec::new()),
            Self::Trail(ids) => Some(ids),
            Self::Invalid { .. } => None,
        }
    }
}

/// Kit `NavStack::item` convenience. `slide` is opt-in; omitted keeps Kit's
/// default unchanged `NavPage` renderer. Independent of `transition()`.
/// A present `item` field (including unknown / `false`) suppresses this.
pub fn nav_uses_slide(style: Option<&str>) -> bool {
    matches!(
        style.map(crate::catalog::normalize).as_deref(),
        Some("slide")
    )
}

/// Showcase slide offsets: push/replace enter from the right, pop exits
/// the same way, the covered page drifts.
pub fn nav_item_slide_spec() -> NavItemSpec {
    NavItemSpec {
        cases: vec![
            NavItemCase {
                phase: Some("entering".into()),
                operation: Some(json!(["push", "replace"])),
                left: Some(NavScalar::Lerp { from: 1.0, to: 0.0 }),
                ..NavItemCase::default()
            },
            NavItemCase {
                phase: Some("exiting".into()),
                operation: Some(json!("pop")),
                left: Some(NavScalar::Lerp { from: 0.0, to: 1.0 }),
                ..NavItemCase::default()
            },
            NavItemCase {
                phase: Some("exiting".into()),
                operation: Some(json!("push")),
                left: Some(NavScalar::Lerp {
                    from: 0.0,
                    to: -0.3,
                }),
                ..NavItemCase::default()
            },
            NavItemCase {
                phase: Some("entering".into()),
                operation: Some(json!("pop")),
                left: Some(NavScalar::Lerp {
                    from: -0.3,
                    to: 0.0,
                }),
                ..NavItemCase::default()
            },
        ],
        ..NavItemSpec::default()
    }
}

fn nav_item_spec_effective(spec: &NavItemSpec) -> bool {
    spec.left.is_some()
        || spec.opacity.is_some()
        || mapping::has_styled_keys(&spec.style)
        || spec.phase.is_some()
        || spec.operation.is_some()
        || spec.index.is_some()
        || !spec.cases.is_empty()
}

fn nav_item_from_wire(item: &NavItemWire) -> Option<NavItemSpec> {
    match item {
        NavItemWire::Named(name) if nav_uses_slide(Some(name)) => Some(nav_item_slide_spec()),
        NavItemWire::Named(_) | NavItemWire::Flag(_) => None,
        NavItemWire::Cases(cases) if !cases.is_empty() => Some(NavItemSpec {
            cases: cases.clone(),
            ..NavItemSpec::default()
        }),
        NavItemWire::Cases(_) => None,
        NavItemWire::Spec(spec) if nav_item_spec_effective(spec) => Some((**spec).clone()),
        NavItemWire::Spec(_) => None,
    }
}

/// Why a present `item` did not become a recipe. Unknown names and dropped
/// Clojure fns warn once; empty specs are silent. `None` means either
/// omitted or a usable recipe.
pub fn nav_item_reject_reason(item: Option<&NavItemWire>) -> Option<String> {
    let item = item?;
    if nav_item_from_wire(item).is_some() {
        return None;
    }
    match item {
        NavItemWire::Named(name) => {
            Some(format!("unknown \"{name}\"; not \"slide\" or a match spec"))
        }
        NavItemWire::Flag(false) => {
            Some("Clojure :item function is not a per-frame callback".into())
        }
        NavItemWire::Flag(true) => Some("boolean item is not a recipe".into()),
        NavItemWire::Cases(_) | NavItemWire::Spec(_) => None,
    }
}

/// Custom `:item` wins over `:transition-style :slide`. A present `item`
/// (including unknown / `false`) never falls through to slide. Omitted
/// both is Kit's default `NavPage` renderer (`None` here means do not
/// install `NavStack::item`).
pub fn nav_item_spec(node: &Node) -> Option<NavItemSpec> {
    if let Some(item) = &node.item {
        return nav_item_from_wire(item);
    }
    if nav_uses_slide(node.transition_style.as_deref()) {
        Some(nav_item_slide_spec())
    } else {
        None
    }
}

fn nav_phase_name(phase: gpui::base::motion::PresencePhase) -> &'static str {
    use gpui::base::motion::PresencePhase;
    match phase {
        PresencePhase::Entering => "entering",
        PresencePhase::Present => "present",
        PresencePhase::Exiting => "exiting",
        PresencePhase::Absent => "absent",
    }
}

fn nav_operation_name(operation: Option<gpui::base::NavOperation>) -> &'static str {
    use gpui::base::NavOperation;
    match operation {
        None => "none",
        Some(NavOperation::Push) => "push",
        Some(NavOperation::Pop) => "pop",
        Some(NavOperation::Replace) => "replace",
    }
}

fn nav_operation_names(value: &Option<Value>) -> Option<Vec<String>> {
    match value {
        None => None,
        Some(Value::Null) => Some(vec!["none".into()]),
        Some(Value::String(s)) => Some(vec![crate::catalog::normalize(s)]),
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(|v| v.as_str().map(crate::catalog::normalize))
                .collect(),
        ),
        Some(_) => Some(Vec::new()),
    }
}

fn nav_item_case_matches(
    case: &NavItemCase,
    phase: gpui::base::motion::PresencePhase,
    operation: Option<gpui::base::NavOperation>,
    index: usize,
) -> bool {
    if let Some(want) = case.phase.as_deref().filter(|s| !s.is_empty())
        && crate::catalog::normalize(want) != nav_phase_name(phase)
    {
        return false;
    }
    if let Some(names) = nav_operation_names(&case.operation)
        && !names
            .iter()
            .any(|name| name == nav_operation_name(operation))
    {
        return false;
    }
    if let Some(want) = case.index.filter(|n| n.is_finite())
        && want.round() as usize != index
    {
        return false;
    }
    true
}

fn nav_item_implicit_case(spec: &NavItemSpec) -> Option<NavItemCase> {
    if !spec.cases.is_empty() {
        return None;
    }
    if spec.phase.is_none() && spec.operation.is_none() && spec.index.is_none() {
        return None;
    }
    Some(NavItemCase {
        phase: spec.phase.clone(),
        operation: spec.operation.clone(),
        index: spec.index,
        left: spec.left.clone(),
        opacity: spec.opacity.clone(),
        style: spec.style.clone(),
    })
}

/// Resolved Styled refinements for one `NavPage` frame. The host applies
/// these onto the same `NavPage` so `view()` stays the child.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NavPagePaint {
    pub left: Option<f32>,
    pub opacity: Option<f32>,
    pub style: StyledKeys,
}

/// Live `phase` / `operation` / `index` / eased `progress` → Styled keys.
/// First matching `match` arm wins. Base spec keys apply when the spec is
/// not a single implicit case.
pub fn nav_item_paint(
    phase: gpui::base::motion::PresencePhase,
    operation: Option<gpui::base::NavOperation>,
    index: usize,
    progress: f32,
    spec: &NavItemSpec,
) -> NavPagePaint {
    let implicit = nav_item_implicit_case(spec);
    let mut paint = if implicit.is_some() {
        NavPagePaint::default()
    } else {
        NavPagePaint {
            left: spec.left.as_ref().map(|scalar| scalar.resolve(progress)),
            opacity: spec.opacity.as_ref().map(|scalar| scalar.resolve(progress)),
            style: spec.style.clone(),
        }
    };
    let cases: &[NavItemCase] = match &implicit {
        Some(case) => std::slice::from_ref(case),
        None => spec.cases.as_slice(),
    };
    if let Some(case) = cases
        .iter()
        .find(|case| nav_item_case_matches(case, phase, operation, index))
    {
        if let Some(left) = &case.left {
            paint.left = Some(left.resolve(progress));
        }
        if let Some(opacity) = &case.opacity {
            paint.opacity = Some(opacity.resolve(progress));
        }
        paint.style = mapping::overlay_styled(&paint.style, &case.style);
    }
    paint
}

/// Kit `forward()` vs a fresh `push()` when the new id equals the nearest
/// forward entry. Omitted / true reuses the retained entity (default).
/// `false` forces `push` and discards the forward branch, which Kit allows.
pub fn nav_reuse_forward(flag: Option<bool>) -> bool {
    flag.unwrap_or(true)
}

/// Wire `replace-generation`: integer or non-empty string. Omitted / null
/// does not request a same-id `replace()`.
pub fn nav_replace_token(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        }
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Some(i.to_string())
            } else if let Some(u) = n.as_u64() {
                Some(u.to_string())
            } else {
                let f = n.as_f64()?;
                if f.is_finite() && f == f.trunc() {
                    Some((f as i64).to_string())
                } else {
                    None
                }
            }
        }
        Some(_) => None,
    }
}

/// Same-id Kit `replace()`: the trail is unchanged, a token is present, and
/// that token last applied to this same `CljNavPage` entity with a different
/// value. Catalog page ids are not identity — `[detail, detail]` is two
/// entities. The first observation of a token is a latch (no replace). A
/// token last bound to a different entity is not a replace, even when the
/// catalog id matches. Forward is preserved (Kit `replace` keeps it).
pub fn nav_same_id_replace(
    current: &[String],
    desired: &[String],
    current_entity: Option<EntityId>,
    last: Option<&(EntityId, String)>,
    token: Option<&str>,
) -> bool {
    if current != desired || current.is_empty() {
        return false;
    }
    let Some(entity) = current_entity else {
        return false;
    };
    let Some(token) = token else {
        return false;
    };
    matches!(last, Some((id, prev)) if *id == entity && prev != token)
}

/// Bind the observed token to a history-entry entity.
pub fn nav_bind_replace_token(
    entity: Option<EntityId>,
    token: Option<&str>,
) -> Option<(EntityId, String)> {
    Some((entity?, token?.to_string()))
}

/// After the trail plan, bind `:replace-generation` from the existing
/// `(entity, token)` pair and `slot.entries.last()` — never from
/// `before == after`. No previous binding latches the current entity.
/// A successful same-id `Replace` binds the newly created entity. If the
/// current entity already owns the binding, keep it (a changed token on
/// an unchanged trail already produced `Replace`). If the current entity
/// differs and the token is unchanged, keep the old binding across any
/// number of ordinary rerenders. If the current entity differs and the
/// token changed, that first bump rebinds without `Replace` — including
/// when navigation and the bump share a render. An omitted token does
/// not clear the last binding.
pub fn nav_commit_replace_binding(
    replaced: bool,
    current: Option<EntityId>,
    token: Option<&str>,
    last: Option<(EntityId, String)>,
) -> Option<(EntityId, String)> {
    let Some(bound) = nav_bind_replace_token(current, token) else {
        return last;
    };
    if replaced || last.is_none() {
        return Some(bound);
    }
    match last.as_ref() {
        Some((entity, _)) if *entity == bound.0 => last,
        Some((_, prev)) if prev == &bound.1 => last,
        _ => Some(bound),
    }
}

/// Kit clipping is application-owned. Opt in with `overflow: hidden` or
/// `overflow-hidden: true`. Omitted does not clip.
pub fn nav_clip(overflow: Option<&str>, overflow_hidden: bool) -> bool {
    mapping::overflow_clips(overflow, overflow_hidden)
}

/// Path for one stack-entry `CljNavPage`. Index keeps repeated catalog ids
/// on distinct element identities (`[:detail :detail]`).
pub fn nav_page_path(stack_key: &str, index: usize, page_id: &str) -> String {
    format!("{stack_key}/nav-page/{index}/{page_id}")
}

/// Always returns the same `NavPage` after Styled refinements. Kit's
/// `NavPage::render` children `view()`; this wrap does not replace that
/// element with unrelated content. Showcase slide is [`nav_item_slide_spec`].
pub fn nav_stack_item(page: gpui::base::NavPage, spec: &NavItemSpec) -> AnyElement {
    let paint = nav_item_paint(
        page.phase(),
        page.operation(),
        page.index(),
        page.progress(),
        spec,
    );
    let mut page = mapping::apply_styled_keys(page, &paint.style);
    if let Some(left) = paint.left {
        page = page.left(relative(left));
    }
    if let Some(opacity) = paint.opacity {
        page = page.opacity(opacity);
    }
    page.into_any_element()
}

/// Text-field payload vs number-input payload for a reused `InputSlot`.
pub fn input_change_payload(as_number: bool, text: &str) -> Option<Value> {
    if as_number {
        number_from_input(text).map(|n| json!(n))
    } else {
        Some(json!(text))
    }
}

/// Kit `TextareaState` defaults `submit_on_enter` to false: Enter inserts a
/// newline and still emits `PressEnter`. Enable it when Clojure provides
/// `:on-submit` so Enter submits and Shift+Enter inserts a newline.
pub fn textarea_submit_on_enter(on_submit: Option<&str>) -> bool {
    on_submit.is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlign {
    Start,
    Center,
    End,
}

/// Declarative `ui/table` column/cell alignment. `end` / `right` are Kit
/// `text_right`; omitted is start.
pub fn table_align_name(align: Option<&str>) -> TableAlign {
    match align.map(|s| s.to_ascii_lowercase()) {
        Some(s) if s == "end" || s == "right" => TableAlign::End,
        Some(s) if s == "center" => TableAlign::Center,
        _ => TableAlign::Start,
    }
}

pub fn table_align(item: &Item) -> TableAlign {
    table_align_name(item.align.as_deref())
}

pub fn table_align_node(node: &Node) -> TableAlign {
    table_align_name(node.align.as_deref())
}

/// Kit `Table::accessibility_label`. Empty / omitted is unset; a visible
/// `TableCaption` is not used as the accessible name.
pub fn table_accessibility_label(node: &Node) -> Option<&str> {
    node.accessibility_label
        .as_deref()
        .filter(|s| !s.is_empty())
}

/// Last row with `variant: "footer"` is Kit `TableFooter`; the rest is body.
pub fn split_table_footer(items: &[Item]) -> (&[Item], Option<&Item>) {
    match items.split_last() {
        Some((last, rest)) if last.variant.as_deref() == Some("footer") => (rest, Some(last)),
        _ => (items, None),
    }
}

/// Kit `Rating` value is `0..=max`. `:max` omitted is 5.
pub fn rating_max(node: &Node) -> usize {
    node.max.unwrap_or(5.0).round().clamp(1.0, 32.0) as usize
}

pub fn rating_value(node: &Node) -> usize {
    let max = rating_max(node);
    let raw = match &node.value {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as usize,
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    };
    raw.min(max)
}

/// Arguments for `Rating::new().max(max).value(value)`.
///
/// Kit `Rating::value` clamps to the *current* max (default 5). Applying
/// `.value(8).max(10)` stores 5. Host must call `.max` first.
pub fn rating_max_then_value(node: &Node) -> (usize, usize) {
    let max = rating_max(node);
    (max, rating_value(node))
}

fn finite_usize(value: Option<f32>) -> Option<usize> {
    value
        .filter(|n| n.is_finite())
        .map(|n| n.round().max(0.0) as usize)
}

/// Pagination current page. Kit default is 1; Kit clamps to ≥1.
pub fn pagination_current_page(node: &Node) -> usize {
    finite_usize(node.number_value()).unwrap_or(1)
}

/// Pagination total pages. Kit default is 1; Kit clamps to ≥1.
pub fn pagination_total_pages(node: &Node) -> usize {
    finite_usize(node.total).unwrap_or(1)
}

/// Pagination visible page buttons. `None` leaves Kit's default (5).
pub fn pagination_visible_pages(node: &Node) -> Option<usize> {
    finite_usize(node.visible_pages)
}

/// ProgressCircle percentage. Kit `.value()` clamps to 0..=100.
pub fn progress_circle_value(node: &Node) -> f32 {
    node.number_value().filter(|n| n.is_finite()).unwrap_or(0.0)
}

/// ShimmerText duration in seconds. `None` leaves Kit's 2s default.
/// Negative / non-finite values are omitted (`Duration` cannot represent them).
pub fn shimmer_duration_secs(node: &Node) -> Option<f32> {
    node.duration.filter(|n| n.is_finite() && *n >= 0.0)
}

/// HoverCard open/close delay in seconds. `None` leaves Kit's 0.6s / 0.3s.
pub fn hover_card_delay_secs(value: Option<f32>) -> Option<f32> {
    value.filter(|n| n.is_finite() && *n >= 0.0)
}

/// Avatar image source. Empty / omitted is initials or the placeholder icon.
#[cfg(test)]
pub fn avatar_src(node: &Node) -> Option<&str> {
    node.src.as_deref().filter(|s| !s.is_empty())
}

/// AvatarGroup visible count. `None` leaves Kit's 3.
#[cfg(test)]
pub fn avatar_group_limit(node: &Node) -> Option<usize> {
    node.limit
        .filter(|n| n.is_finite())
        .map(|n| n.round().max(0.0) as usize)
}

/// ShimmerText highlight half-width. `spread-px` wins when both are set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShimmerSpreadSpec {
    Relative(f32),
    Absolute(f32),
}

pub fn shimmer_spread(node: &Node) -> Option<ShimmerSpreadSpec> {
    if let Some(px) = node.spread_px.filter(|n| n.is_finite()) {
        Some(ShimmerSpreadSpec::Absolute(px))
    } else {
        node.spread
            .filter(|n| n.is_finite())
            .map(ShimmerSpreadSpec::Relative)
    }
}

/// Stepper selected index from a wire id, falling back to a numeric index.
pub fn stepper_selected_index(items: &[Item], value: Option<&str>) -> usize {
    let Some(value) = value else {
        return 0;
    };
    if let Some(ix) = items.iter().position(|item| item.id_or_label() == value) {
        return ix;
    }
    value
        .parse::<usize>()
        .ok()
        .filter(|ix| *ix < items.len())
        .unwrap_or(0)
}

/// Combobox `:on-change` payload: a JSON array when `:multiple`, else one
/// id or `null`.
pub fn combobox_payload(multiple: bool, values: &[SharedString]) -> Value {
    if multiple {
        json!(values.iter().map(|v| v.to_string()).collect::<Vec<_>>())
    } else {
        values
            .first()
            .map(|v| json!(v.to_string()))
            .unwrap_or(Value::Null)
    }
}

/// Identity of combobox options, including `SelectGroup` children.
pub fn combobox_fingerprint(items: &[Item]) -> u64 {
    select_fingerprint(items)
}

/// Whether a reused combobox slot should push items / selection into Kit.
///
/// `set_items` only replaces the delegate. Kit's cloned selection keeps
/// old labels and dropped ids unless `set_selected_values` rebuilds it,
/// so an item-collection change also sets `set_selected`.
///
/// `set_selected_values` clears the search query. Skip it when neither
/// the collection nor the controlled ids changed. After a native
/// `ComboboxEvent::Change`, the slot cache must already hold those ids
/// so a Clojure echo of the same selection is a no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComboboxSlotSync {
    pub set_items: bool,
    pub set_selected: bool,
}

pub fn combobox_slot_sync(
    prev_fingerprint: u64,
    next_fingerprint: u64,
    prev_selected: &[SharedString],
    next_selected: &[SharedString],
) -> ComboboxSlotSync {
    let set_items = prev_fingerprint != next_fingerprint;
    ComboboxSlotSync {
        set_items,
        set_selected: set_items || prev_selected != next_selected,
    }
}

/// How a live grouped Combobox slot should apply Clojure's next tree.
///
/// Collection changes recreate `ComboboxState` so search query text and
/// matched sections agree (the same Rebuild rule as Select groups).
/// `set_selected_values` clears the query, so an unrelated rerender
/// must Leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComboboxLiveSync {
    Leave,
    SetValues,
    Rebuild,
}

pub fn combobox_live_sync(
    prev_fingerprint: u64,
    next_fingerprint: u64,
    prev_selected: &[SharedString],
    next_selected: &[SharedString],
) -> ComboboxLiveSync {
    let sync = combobox_slot_sync(
        prev_fingerprint,
        next_fingerprint,
        prev_selected,
        next_selected,
    );
    if sync.set_items {
        ComboboxLiveSync::Rebuild
    } else if sync.set_selected {
        ComboboxLiveSync::SetValues
    } else {
        ComboboxLiveSync::Leave
    }
}

/// Controlled Combobox `:query` is Kit `ComboboxState::query` / `set_query`.
///
/// Three cases:
/// - `None` (omitted / JSON null): leave the native search text. Clojure
///   is not driving the query.
/// - `Some("clj")`: programmatically set the filter.
/// - `Some("")`: programmatically clear the filter. This is not the
///   same as `None` — the next tree re-applies empty.
///
/// Kit `ComboboxEvent` has only Change / Confirm — no query event — so
/// this is programmatic: Clojure cannot echo typing the way
/// `Command::on_query` can. `set_selected_values` clears the query;
/// apply this after that write so a controlled filter survives a
/// selection sync.
pub fn should_set_combobox_query(current: &str, desired: Option<&str>) -> bool {
    match desired {
        Some(query) => current != query,
        None => false,
    }
}

/// One selectable row in a Select dropdown.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectLeaf {
    pub content: Option<Box<Node>>,
    pub display_content: Option<Box<Node>>,
    pub id: String,
    pub label: String,
    pub disabled: bool,
    pub display: Option<String>,
}

/// Kit `SelectGroup`: a named section of [`SelectLeaf`] rows.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectSection {
    pub header: Option<Box<Node>>,
    pub title: String,
    pub items: Vec<SelectLeaf>,
}

pub fn select_leaf_from_item(item: &Item) -> SelectLeaf {
    SelectLeaf {
        content: item.content.clone(),
        display_content: item.display_content.clone(),
        id: item.id_or_label(),
        label: item.label_or_id(),
        disabled: item.disabled,
        display: item
            .display
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

/// Nested `:items` on any option means Kit `SearchableVec<SelectGroup<_>>`.
pub fn select_is_grouped(items: &[Item]) -> bool {
    items.iter().any(|item| !item.items.is_empty())
}

/// Build Kit sections. Consecutive ungrouped options share one untitled
/// section so mixed lists still get an `IndexPath` section+row.
pub fn select_sections(items: &[Item]) -> Vec<SelectSection> {
    let mut sections = Vec::new();
    let mut untitled: Vec<SelectLeaf> = Vec::new();
    fn flush(untitled: &mut Vec<SelectLeaf>, sections: &mut Vec<SelectSection>) {
        if !untitled.is_empty() {
            sections.push(SelectSection {
                header: None,
                title: String::new(),
                items: std::mem::take(untitled),
            });
        }
    }
    for item in items {
        if item.items.is_empty() {
            untitled.push(select_leaf_from_item(item));
        } else {
            flush(&mut untitled, &mut sections);
            sections.push(SelectSection {
                header: item.header.clone(),
                title: item.label_or_id(),
                items: item.items.iter().map(select_leaf_from_item).collect(),
            });
        }
    }
    flush(&mut untitled, &mut sections);
    sections
}

fn hash_select_item(hasher: &mut impl std::hash::Hasher, item: &Item) {
    use std::hash::Hash;
    item.id.hash(hasher);
    item.label.hash(hasher);
    item.text.hash(hasher);
    item.display.hash(hasher);
    item.content.is_some().hash(hasher);
    item.display_content.is_some().hash(hasher);
    item.header.is_some().hash(hasher);
    item.disabled.hash(hasher);
    item.items.len().hash(hasher);
    for child in &item.items {
        hash_select_item(hasher, child);
    }
}

/// Identity of select options, including `SelectGroup` children.
pub fn select_fingerprint(items: &[Item]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    items.len().hash(&mut hasher);
    for item in items {
        hash_select_item(&mut hasher, item);
    }
    hasher.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectSlotSync {
    /// Option identity changed. Recreate `SelectState` so the search
    /// input and `matched_items` agree — do not call Kit `set_items`
    /// on a live searchable state (that installs an unfiltered
    /// delegate while leaving the query text).
    pub set_items: bool,
    pub set_selected: bool,
}

/// How a live Select slot should apply Clojure's next tree.
///
/// Unrelated rerenders ([`SelectLiveSync::Leave`]) must not touch Kit
/// state, including after a native Confirm whose echo matches the
/// cached id (`set_selected_value` would clear an in-progress query).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectLiveSync {
    Leave,
    /// Controlled id changed against the same collection. Use Kit
    /// `SelectState::set_selected_value` (or `set_selected_index(None)`
    /// when clearing). Never feed a full-list [`select_index`] into a
    /// filtered `SearchableVec` — matched row/section indexes can
    /// differ from the unfiltered collection.
    SetValue,
    /// Option fingerprint changed. Recreate the `SelectState` entity.
    Rebuild,
}

/// Skip Kit updates when the collection and controlled id are
/// unchanged so an open searchable query survives an unrelated
/// Clojure rerender.
pub fn select_slot_sync(
    prev_fingerprint: u64,
    next_fingerprint: u64,
    prev_selected: Option<&str>,
    next_selected: Option<&str>,
) -> SelectSlotSync {
    let set_items = prev_fingerprint != next_fingerprint;
    SelectSlotSync {
        set_items,
        set_selected: set_items || prev_selected != next_selected,
    }
}

pub fn select_live_sync(
    prev_fingerprint: u64,
    next_fingerprint: u64,
    prev_selected: Option<&str>,
    next_selected: Option<&str>,
) -> SelectLiveSync {
    let sync = select_slot_sync(
        prev_fingerprint,
        next_fingerprint,
        prev_selected,
        next_selected,
    );
    if sync.set_items {
        SelectLiveSync::Rebuild
    } else if sync.set_selected {
        SelectLiveSync::SetValue
    } else {
        SelectLiveSync::Leave
    }
}

/// Full-list Kit `IndexPath` for `SelectState::new` only (no live query).
/// Flat lists stay section 0; grouped lists use section+row from
/// [`select_sections`]. Do not pass this into a filtered delegate —
/// see [`SelectLiveSync::SetValue`].
pub fn select_index(items: &[Item], selected: Option<&str>) -> Option<gpui_component::IndexPath> {
    let id = selected?;
    if select_is_grouped(items) {
        for (section, group) in select_sections(items).iter().enumerate() {
            for (row, leaf) in group.items.iter().enumerate() {
                if leaf.id == id {
                    return Some(
                        gpui_component::IndexPath::default()
                            .section(section)
                            .row(row),
                    );
                }
            }
        }
        None
    } else {
        items
            .iter()
            .position(|item| item.id_or_label() == id)
            .map(|ix| gpui_component::IndexPath::default().row(ix))
    }
}

/// Ids Kit would keep after `SearchableVec<SelectGroup<_>>::perform_search`.
#[cfg(test)]
pub fn select_group_search_ids(sections: &[SelectSection], query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    let mut ids = Vec::new();
    for section in sections {
        let title_hit = section.title.to_lowercase().contains(&q);
        let item_hit = section
            .items
            .iter()
            .any(|item| item.label.to_lowercase().contains(&q));
        if !title_hit && !item_hit {
            continue;
        }
        for item in &section.items {
            if item.label.to_lowercase().contains(&q) {
                ids.push(item.id.clone());
            }
        }
    }
    ids
}

/// Kit `SearchableVec<SelectGroup<_>>::perform_search` section+row for
/// `id` under `query`. Empty sections from a title-only hit still occupy
/// a section index, matching Kit.
#[cfg(test)]
fn select_group_matched_index(
    sections: &[SelectSection],
    id: &str,
    query: &str,
) -> Option<(usize, usize)> {
    let q = query.to_lowercase();
    let mut section_ix = 0usize;
    for section in sections {
        let title_hit = section.title.to_lowercase().contains(&q);
        let item_hit = section
            .items
            .iter()
            .any(|item| item.label.to_lowercase().contains(&q));
        if !title_hit && !item_hit {
            continue;
        }
        if let Some(row) = section
            .items
            .iter()
            .filter(|item| item.label.to_lowercase().contains(&q))
            .position(|item| item.id == id)
        {
            return Some((section_ix, row));
        }
        section_ix += 1;
    }
    None
}

pub fn date_from_value(value: &Option<Value>, range: bool) -> Date {
    match value {
        Some(Value::String(s)) => {
            let date = parse_iso_date(s);
            if range {
                Date::Range(date, None)
            } else {
                Date::Single(date)
            }
        }
        Some(Value::Array(items)) if items.len() >= 2 => {
            let start = items[0].as_str().and_then(parse_iso_date);
            let end = items[1].as_str().and_then(parse_iso_date);
            Date::Range(start, end)
        }
        Some(Value::Object(map)) => {
            let start = map
                .get("start")
                .and_then(|v| v.as_str())
                .and_then(parse_iso_date);
            let end = map
                .get("end")
                .and_then(|v| v.as_str())
                .and_then(parse_iso_date);
            Date::Range(start, end)
        }
        _ => {
            if range {
                Date::Range(None, None)
            } else {
                Date::Single(None)
            }
        }
    }
}

pub fn date_to_value(date: Date) -> Value {
    match date {
        Date::Single(Some(d)) => json!(format_iso_date(d)),
        Date::Single(None) => Value::Null,
        Date::Range(start, end) => json!([start.map(format_iso_date), end.map(format_iso_date)]),
    }
}

/// One chart datum. Series charts use `value` / `values`; candlesticks use
/// OHLC; sankey nodes use `id`/`label`/`color` and links live on the node.
#[derive(Debug, Clone)]
pub struct ChartPoint {
    pub tooltip_title: Option<String>,
    pub tooltip_value: Option<Value>,
    pub tooltip_value_color: Option<Value>,
    pub tooltip_content: Option<Box<Node>>,
    pub label_color: Option<String>,
    pub index: usize,
    pub id: String,
    pub label: String,
    pub x: Option<f64>,
    pub value: Option<f64>,
    pub values: Vec<f64>,
    pub color: Option<String>,
    /// Kit `BarChart::label` string. Empty/omitted formats the value.
    pub display: Option<String>,
    /// Kit `BarChart::fill` wire value (hex or `{stops, space, angle}`).
    pub fill: Option<Value>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: Option<f64>,
    #[allow(dead_code)]
    pub source: Option<String>,
    #[allow(dead_code)]
    pub target: Option<String>,
    pub label_lines: Vec<ChartLabelLine>,
    pub content: Option<Box<Node>>,
    pub inner_radius: Option<f32>,
    pub outer_radius: Option<f32>,
}

impl ChartPoint {
    pub fn from_item(item: &Item) -> Self {
        let values = item_number_list(item);
        let value = item
            .number_value()
            .map(|n| n as f64)
            .or_else(|| values.first().copied());
        Self {
            tooltip_title: item.tooltip_title.clone(),
            tooltip_value: item.tooltip_value.clone(),
            tooltip_value_color: item.tooltip_value_color.clone(),
            tooltip_content: item.tooltip_content.clone(),
            label_color: item.label_color.clone(),
            index: 0,
            id: item.id_or_label(),
            label: item.label_or_id(),
            x: item.x,
            value,
            values,
            color: item.color.clone(),
            display: item.display.clone(),
            fill: item.fill.clone(),
            open: item.open.map(|n| n as f64),
            high: item.high.map(|n| n as f64),
            low: item.low.map(|n| n as f64),
            close: item.close.map(|n| n as f64),
            source: item.source.clone(),
            target: item.target.clone(),
            label_lines: item.label_lines.clone(),
            content: item.content.clone(),
            inner_radius: item.inner_radius,
            outer_radius: item.outer_radius,
        }
    }

    pub fn with_index(mut self, index: usize) -> Self {
        self.index = index;
        self
    }

    pub fn series_y(&self) -> Option<f64> {
        self.value.or_else(|| self.values.first().copied())
    }

    /// Kit `BarChart::label`: point `:display`, else the formatted value.
    pub fn bar_label(&self) -> String {
        self.display
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format_chart_number(self.series_y().unwrap_or(0.0)))
    }

    pub fn has_ohlc(&self) -> bool {
        self.open.is_some() && self.high.is_some() && self.low.is_some() && self.close.is_some()
    }
}

fn json_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn item_number_list(item: &Item) -> Vec<f64> {
    match &item.values {
        Some(Value::Array(xs)) => xs.iter().filter_map(json_f64).collect(),
        _ => match &item.value {
            Some(Value::Array(xs)) => xs.iter().filter_map(json_f64).collect(),
            _ => Vec::new(),
        },
    }
}

pub fn chart_points(node: &Node) -> Vec<ChartPoint> {
    node.collection()
        .iter()
        .map(ChartPoint::from_item)
        .filter(|p| !p.label.is_empty() && p.series_y().is_some())
        .enumerate()
        .map(|(index, point)| point.with_index(index))
        .collect()
}

pub fn chart_kind(node: &Node) -> String {
    node.variant
        .as_deref()
        .map(crate::catalog::normalize)
        .unwrap_or_else(|| "line".into())
}

pub fn bar_alignment(node: &Node) -> BarAlignment {
    match node
        .alignment
        .as_deref()
        .map(crate::catalog::normalize)
        .as_deref()
    {
        Some("top") => BarAlignment::Top,
        Some("left") => BarAlignment::Left,
        Some("right") => BarAlignment::Right,
        _ => BarAlignment::Bottom,
    }
}

pub fn sankey_align(node: &Node) -> Option<SankeyAlign> {
    match node
        .node_align
        .as_deref()
        .map(crate::catalog::normalize)
        .as_deref()
    {
        Some("left") => Some(SankeyAlign::Left),
        Some("right") => Some(SankeyAlign::Right),
        Some("center") => Some(SankeyAlign::Center),
        Some("justify") => Some(SankeyAlign::Justify),
        _ => None,
    }
}

pub fn sankey_value_scale(node: &Node) -> Option<SankeyValueScale> {
    match node
        .value_scale
        .as_deref()
        .map(crate::catalog::normalize)
        .as_deref()
    {
        Some("sqrt") => Some(SankeyValueScale::Sqrt),
        Some("linear") => Some(SankeyValueScale::Linear),
        _ => None,
    }
}

/// Kit's `build_band_labels` / `build_point_x_labels` do `(i + 1) % tick_margin`
/// and do not clamp. Zero panics. The bridge always forwards ≥1.
pub fn chart_tick_margin(node: &Node) -> usize {
    node.tick_margin.unwrap_or(1).max(1) as usize
}

/// Kit hover tooltip is off until `.id(...)` is set. Default follows Kit.
pub fn chart_interactive(node: &Node) -> bool {
    node.interactive.unwrap_or(false)
}

/// Candlestick `body_width_ratio`. Kit's builder does not clamp; neither do we.
pub fn chart_body_width_ratio(node: &Node) -> Option<f32> {
    node.body_width_ratio
}

/// Theme tokens Kit cycles for radar / sankey / line-area series (`chart_1`…`chart_5`).
const CHART_SERIES_TOKENS: [&str; 5] = ["chart_1", "chart_2", "chart_3", "chart_4", "chart_5"];

#[cfg(test)]
pub fn chart_series_token(index: usize) -> &'static str {
    CHART_SERIES_TOKENS[index % CHART_SERIES_TOKENS.len()]
}

fn chart_5_palette(cx: &App) -> [Hsla; 5] {
    [
        cx.theme().chart_1,
        cx.theme().chart_2,
        cx.theme().chart_3,
        cx.theme().chart_4,
        cx.theme().chart_5,
    ]
}

/// Partial Sankey `:color` must not collapse the rest of the graph onto `chart_1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SankeyNodeColorKind {
    Custom(String),
    Palette(usize),
}

pub fn sankey_node_color_kind(index: usize, color: Option<&str>) -> SankeyNodeColorKind {
    match color {
        Some(c) if parse_hex_color(c).is_some() => SankeyNodeColorKind::Custom(c.to_string()),
        _ => SankeyNodeColorKind::Palette(index % CHART_SERIES_TOKENS.len()),
    }
}

/// Custom hex vs Kit's own default when a color builder is omitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChartColorKind {
    Custom(String),
    KitDefault,
}

pub fn chart_color_kind(color: Option<&str>) -> ChartColorKind {
    match color {
        Some(c) if parse_hex_color(c).is_some() => ChartColorKind::Custom(c.to_string()),
        _ => ChartColorKind::KitDefault,
    }
}

/// Area series stroke: custom hex, or Kit `chart_2` when the builder is omitted.
pub fn area_series_stroke_kind(color: Option<&str>) -> ChartColorKind {
    chart_color_kind(color)
}

/// Pie slice color: custom hex, or Kit `chart_2` when `.color(...)` is omitted.
pub fn pie_slice_color_kind(color: Option<&str>) -> ChartColorKind {
    chart_color_kind(color)
}

/// Last index that must receive an explicit builder so Kit's parallel `Vec`s
/// do not assign a later custom value to an earlier unspecified series.
pub fn last_custom_color_index(kinds: &[ChartColorKind]) -> Option<usize> {
    kinds
        .iter()
        .rposition(|kind| matches!(kind, ChartColorKind::Custom(_)))
}

pub fn pie_installs_color_fn(points: &[ChartPoint]) -> bool {
    points.iter().any(|p| {
        matches!(
            pie_slice_color_kind(p.color.as_deref()),
            ChartColorKind::Custom(_)
        )
    })
}

pub fn pie_uses_inner_radius_fn(points: &[ChartPoint]) -> bool {
    points.iter().any(|p| p.inner_radius.is_some())
}

pub fn pie_uses_outer_radius_fn(points: &[ChartPoint]) -> bool {
    points.iter().any(|p| p.outer_radius.is_some())
}

/// A partial per-slice radius function must return a concrete radius for
/// every slice. Preserve the wrapper's viewport fallback for omitted items;
/// ordinary pies use Kit's actual laid-out radius directly as of 0.6.4.
pub fn pie_slice_default_outer_radius(node: &Node) -> f32 {
    node.outer_radius
        .filter(|radius| *radius != 0.0)
        .unwrap_or_else(|| chart_viewport(node).1 * 0.4)
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChartFillGradient {
    PerBar,
    Chart,
    Stops {
        start: String,
        start_at: f32,
        end: String,
        end_at: f32,
    },
}

/// Kit `BarChart::fill` after JSON. `stops` is exactly two entries.
/// `space: chart` remaps those stops through bar/chart pixel bounds
/// along the alignment axis and ignores `angle`.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartBarFill {
    Solid(String),
    Linear {
        start: String,
        start_at: f32,
        end: String,
        end_at: f32,
        space: ChartFillSpace,
        angle: Option<f32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartFillSpace {
    Bar,
    Chart,
}

pub fn parse_chart_bar_fill(value: Option<&Value>) -> Option<ChartBarFill> {
    match value? {
        Value::String(s) if !s.is_empty() => Some(ChartBarFill::Solid(s.clone())),
        Value::Object(map) => {
            if let Some(stops) = map.get("stops").and_then(Value::as_array) {
                // Kit `linear_gradient` is two stops. Extra entries are not a
                // multi-stop gradient; reject so Clojure does not think they apply.
                if stops.len() != 2 {
                    return None;
                }
                let (start, start_at) = gradient_stop(&stops[0])?;
                let (end, end_at) = gradient_stop(&stops[1])?;
                let space = match map
                    .get("space")
                    .and_then(Value::as_str)
                    .map(crate::catalog::normalize)
                    .as_deref()
                {
                    Some("chart") => ChartFillSpace::Chart,
                    _ => ChartFillSpace::Bar,
                };
                // Chart-space remap is along the value axis only. An explicit
                // angle would not be a global diagonal; drop it so paint
                // always uses `BarAlignment::gradient_angle()`.
                let angle = match space {
                    ChartFillSpace::Chart => None,
                    ChartFillSpace::Bar => map.get("angle").and_then(json_f64).map(|n| n as f32),
                };
                Some(ChartBarFill::Linear {
                    start,
                    start_at,
                    end,
                    end_at,
                    space,
                    angle,
                })
            } else {
                let color = map.get("color").and_then(Value::as_str)?;
                if color.is_empty() {
                    None
                } else {
                    Some(ChartBarFill::Solid(color.to_string()))
                }
            }
        }
        _ => None,
    }
}

/// Unflipped gradient-axis ends in pixel space: `(stop 0, stop 1)` for
/// [`BarAlignment::gradient_angle`]. Bottom is frame-bottom → frame-top,
/// independent of value sign, so a chart-space gradient stays continuous
/// across positive and negative bars.
fn gradient_axis_ends(bounds: Bounds<f32>, alignment: BarAlignment) -> (f32, f32) {
    match alignment {
        BarAlignment::Bottom => (bounds.origin.y + bounds.size.height, bounds.origin.y),
        BarAlignment::Top => (bounds.origin.y, bounds.origin.y + bounds.size.height),
        BarAlignment::Left => (bounds.origin.x, bounds.origin.x + bounds.size.width),
        BarAlignment::Right => (bounds.origin.x + bounds.size.width, bounds.origin.x),
    }
}

/// Pixel ends of a painted bar along the value axis: `(base, tip)`.
///
/// Base is the zero edge of the frame; tip is the value end. Kit grows bars
/// away from zero, so a negative value swaps the ends relative to alignment.
#[cfg(test)]
pub fn bar_value_axis_ends(bar: Bounds<f32>, alignment: BarAlignment, value: f64) -> (f32, f32) {
    let (along, against) = gradient_axis_ends(bar, alignment);
    if value < 0.0 {
        (against, along)
    } else {
        (along, against)
    }
}

/// Default `linear_gradient` angle for a bar fill.
///
/// `:space :bar` with no `:angle` uses `BarAlignment::gradient_angle()`,
/// flipped 180° on a negative value so omitted-angle stop 0 is base and
/// stop 1 is the tip. An explicit bar `:angle` is used as given.
/// `:space :chart` always uses the alignment angle (explicit `:angle` is
/// not accepted; a diagonal cannot be a chart-global gradient per quad).
pub fn chart_bar_fill_angle(
    space: ChartFillSpace,
    alignment: BarAlignment,
    value: f64,
    explicit: Option<f32>,
) -> f32 {
    let angle = alignment.gradient_angle();
    match space {
        ChartFillSpace::Chart => angle,
        ChartFillSpace::Bar => match explicit {
            Some(given) => given,
            None if value < 0.0 => (angle + 180.0).rem_euclid(360.0),
            None => angle,
        },
    }
}

/// Chart-space stop `t` (0 = alignment-base edge of the chart, 1 = tip edge)
/// in unflipped bar-local 0..=1 (same axis as [`BarAlignment::gradient_angle`]).
///
/// Does not use per-bar data base/tip. Negative bars occupy the opposite
/// side of zero and receive that slice of the same pixel gradient.
pub fn chart_space_stop_on_bar(
    t: f32,
    bar: Bounds<f32>,
    chart: Bounds<f32>,
    alignment: BarAlignment,
) -> f32 {
    let (c0, c1) = gradient_axis_ends(chart, alignment);
    let (b0, b1) = gradient_axis_ends(bar, alignment);
    let span = b1 - b0;
    if span.abs() < f32::EPSILON {
        return 0.0;
    }
    let pos = c0 + (c1 - c0) * t;
    (pos - b0) / span
}

fn clip_linear_stops(stops: [gpui::LinearColorStop; 2]) -> [gpui::LinearColorStop; 2] {
    let [a, b] = stops;
    let span = b.percentage - a.percentage;
    let sample = |target: f32| -> Hsla {
        if span.abs() < f32::EPSILON {
            a.color
        } else {
            let t = (target - a.percentage) / span;
            Hsla {
                h: a.color.h + (b.color.h - a.color.h) * t,
                s: a.color.s + (b.color.s - a.color.s) * t,
                l: a.color.l + (b.color.l - a.color.l) * t,
                a: a.color.a + (b.color.a - a.color.a) * t,
            }
        }
    };
    let clip = |stop: gpui::LinearColorStop| {
        if (0. ..=1.).contains(&stop.percentage) {
            stop
        } else {
            let p = stop.percentage.clamp(0., 1.);
            linear_color_stop(sample(p), p)
        }
    };
    [clip(a), clip(b)]
}

pub fn chart_bar_background(
    fill: Option<&ChartBarFill>,
    color: Option<&str>,
    fallback: Hsla,
    bar_bounds: Bounds<f32>,
    chart_bounds: Bounds<f32>,
    alignment: BarAlignment,
    value: f64,
) -> Background {
    match fill {
        Some(ChartBarFill::Solid(hex)) => parse_hex_color(hex).unwrap_or(fallback).into(),
        Some(ChartBarFill::Linear {
            start,
            start_at,
            end,
            end_at,
            space,
            angle,
        }) => {
            let start_c = parse_hex_color(start).unwrap_or(fallback);
            let end_c = parse_hex_color(end).unwrap_or(fallback);
            let angle = chart_bar_fill_angle(*space, alignment, value, *angle);
            let stops = match space {
                ChartFillSpace::Bar => [
                    linear_color_stop(start_c, *start_at),
                    linear_color_stop(end_c, *end_at),
                ],
                ChartFillSpace::Chart => {
                    let s0 =
                        chart_space_stop_on_bar(*start_at, bar_bounds, chart_bounds, alignment);
                    let s1 = chart_space_stop_on_bar(*end_at, bar_bounds, chart_bounds, alignment);
                    [linear_color_stop(start_c, s0), linear_color_stop(end_c, s1)]
                }
            };
            let [a, b] = clip_linear_stops(stops);
            linear_gradient(angle, a, b)
        }
        None => parse_hex_color(color.unwrap_or(""))
            .unwrap_or(fallback)
            .into(),
    }
}

fn gradient_stop(value: &Value) -> Option<(String, f32)> {
    match value {
        Value::Object(map) => {
            let color = map.get("color")?.as_str()?.to_string();
            if color.is_empty() {
                return None;
            }
            let at = map.get("at").and_then(json_f64).unwrap_or(0.0) as f32;
            Some((color, at))
        }
        _ => None,
    }
}

pub fn chart_fill_gradient(node: &Node) -> Option<ChartFillGradient> {
    let mode = node
        .fill_gradient_mode
        .as_deref()
        .map(crate::catalog::normalize);
    match &node.fill_gradient {
        Some(Value::Array(stops)) if stops.len() >= 2 => {
            let (start, start_at) = gradient_stop(&stops[0])?;
            let (end, end_at) = gradient_stop(&stops[1])?;
            Some(ChartFillGradient::Stops {
                start,
                start_at,
                end,
                end_at,
            })
        }
        Some(Value::String(s)) => match crate::catalog::normalize(s).as_str() {
            "chart" => Some(ChartFillGradient::Chart),
            "bar" | "per bar" | "true" => Some(ChartFillGradient::PerBar),
            _ => None,
        },
        Some(Value::Bool(true)) => {
            if mode.as_deref() == Some("chart") {
                Some(ChartFillGradient::Chart)
            } else {
                Some(ChartFillGradient::PerBar)
            }
        }
        _ => None,
    }
}

fn json_object_f32(map: &serde_json::Map<String, Value>, key: &str) -> f32 {
    map.get(key).and_then(json_f64).unwrap_or(0.0) as f32
}

pub fn chart_corner_radii(node: &Node) -> Option<Corners<gpui::Pixels>> {
    if let Some(Value::Number(n)) = node.corner_radii.as_ref() {
        return Some(Corners::all(px(n.as_f64()? as f32)));
    }
    if let Some(Value::Object(map)) = node.corner_radii.as_ref() {
        return Some(Corners {
            top_left: px(json_object_f32(map, "top-left")),
            top_right: px(json_object_f32(map, "top-right")),
            bottom_right: px(json_object_f32(map, "bottom-right")),
            bottom_left: px(json_object_f32(map, "bottom-left")),
        });
    }
    node.corner_radius.map(|r| Corners::all(px(r)))
}

fn normalized_opt(value: Option<&str>) -> Option<String> {
    value.map(crate::catalog::normalize)
}

/// Kit `StrokeStyle` name after catalog normalize, if the wire value is known.
pub fn chart_stroke_style_name(value: Option<&str>) -> Option<&'static str> {
    match normalized_opt(value).as_deref() {
        Some("linear") => Some("linear"),
        Some("step after") | Some("stepafter") => Some("step-after"),
        Some("natural") => Some("natural"),
        _ => None,
    }
}

fn ensure_series_values(points: &mut [ChartPoint]) {
    for point in points {
        if point.values.is_empty()
            && let Some(v) = point.value
        {
            point.values = vec![v];
        }
    }
}

struct ChartSeriesMeta {
    name: String,
    stroke: Option<String>,
    fill: Option<String>,
    stroke_style: Option<String>,
}

fn custom_hex(color: Option<&str>) -> Option<String> {
    match chart_color_kind(color) {
        ChartColorKind::Custom(c) => Some(c),
        ChartColorKind::KitDefault => None,
    }
}

fn chart_series_meta(node: &Node) -> Vec<ChartSeriesMeta> {
    node.series
        .iter()
        .map(|item| ChartSeriesMeta {
            name: item.label_or_id(),
            stroke: custom_hex(item.stroke.as_deref().or(item.color.as_deref())),
            fill: custom_hex(item.fill_hex()),
            stroke_style: item.stroke_style.clone(),
        })
        .collect()
}

fn area_stroke_hex<'a>(meta: &'a [ChartSeriesMeta], i: usize, node: &'a Node) -> Option<&'a str> {
    meta.get(i).and_then(|s| s.stroke.as_deref()).or({
        if i == 0 && meta.is_empty() {
            node.stroke.as_deref()
        } else {
            None
        }
    })
}

fn area_fill_hex(meta: &[ChartSeriesMeta], i: usize) -> Option<&str> {
    meta.get(i).and_then(|s| s.fill.as_deref())
}

fn area_style_raw<'a>(meta: &'a [ChartSeriesMeta], i: usize, node: &'a Node) -> Option<&'a str> {
    meta.get(i).and_then(|s| s.stroke_style.as_deref()).or({
        if i == 0 && meta.is_empty() {
            node.stroke_style.as_deref()
        } else {
            None
        }
    })
}

fn radar_dimension_label(point: &ChartPoint) -> RadarLabel {
    if let Some(content) = point.content.as_deref() {
        RadarLabel::Element(crate::overlay::paint_chart_label(
            content,
            &format!("radar-label/{}", point.index),
        ))
    } else {
        RadarLabel::Text(SharedString::from(point.label.clone()))
    }
}

fn sankey_fallback_labels(node: &ChartPoint, value: f64) -> Vec<SankeyLabel> {
    let mut lines = Vec::new();
    lines.push(SankeyLabel::new(format_chart_number(value)));
    if !node.label.is_empty() {
        lines.push(SankeyLabel::new(node.label.clone()));
    }
    lines
}

fn sankey_custom_labels(node: &ChartPoint, value: f64) -> Vec<SankeyLabel> {
    if node.label_lines.is_empty() {
        return sankey_fallback_labels(node, value);
    }
    node.label_lines
        .iter()
        .map(|line| {
            let mut label = SankeyLabel::new(line.text.clone());
            if let Some(color) = line.color.as_deref().and_then(parse_hex_color) {
                label = label.color(color);
            }
            if let Some(size) = line.font_size {
                label = label.font_size(size);
            }
            label
        })
        .collect()
}

pub fn sankey_nodes(node: &Node) -> Vec<ChartPoint> {
    node.collection()
        .iter()
        .map(ChartPoint::from_item)
        .filter(|p| !p.id.is_empty() || !p.label.is_empty())
        .enumerate()
        .map(|(index, point)| point.with_index(index))
        .collect()
}

pub fn sankey_links(nodes: &[ChartPoint], links: &[Item]) -> Vec<SankeyLink> {
    let index_of =
        |key: &str| -> Option<usize> { nodes.iter().position(|n| n.id == key || n.label == key) };
    links
        .iter()
        .filter_map(|link| {
            let src = link.source.as_deref().or(link.id.as_deref())?;
            let tgt = link.target.as_deref()?;
            let value = link.number_value()? as f64;
            Some(SankeyLink::new(index_of(src)?, index_of(tgt)?, value))
        })
        .collect()
}

fn format_chart_number(value: f64) -> String {
    if (value - value.round()).abs() < 0.001 {
        format!("{:.0}", value)
    } else {
        format!("{:.1}", value)
    }
}

fn point_fill(point: &ChartPoint, fallback: Hsla) -> Hsla {
    point
        .color
        .as_deref()
        .and_then(parse_hex_color)
        .unwrap_or(fallback)
}

/// Default chart viewport when Clojure omits `:width` / `:height` / `:size`
/// / `:flex 1`. Outer layout is applied by the caller (`viewport_sized`).
/// Horizontal bar charts grow with category count so cljdu-style
/// directory rows are not clipped at 180px.
pub fn chart_viewport(node: &Node) -> (f32, f32) {
    let width = node.width.or(node.size).unwrap_or(320.0);
    let height = node.height.or(node.size).unwrap_or_else(|| {
        if chart_kind(node) == "bar" && bar_alignment(node).is_horizontal() {
            let n = node.collection().len().max(1) as f32;
            (n * 28.0 + 40.0).max(180.0)
        } else {
            180.0
        }
    });
    (width, height)
}

pub fn paint_chart(node: &Node, key: &str, cx: &App) -> gpui::AnyElement {
    let mut points = chart_points(node);
    let kind = chart_kind(node);
    let stroke = cx.theme().chart_1;
    let tooltip_color = cx.theme().foreground;
    let chart: gpui::AnyElement = match kind.as_str() {
        "bar" => {
            let labels_on = node.labels.unwrap_or(false)
                || points
                    .iter()
                    .any(|p| p.display.as_deref().is_some_and(|s| !s.trim().is_empty()));
            let mut bar = BarChart::new(points)
                .band(|p| p.label.clone())
                .value(|p| p.series_y().unwrap_or(0.0))
                .alignment(bar_alignment(node));
            if chart_interactive(node) {
                bar = bar.id(SharedString::from(format!("{key}/plot")));
            }
            if let Some(name) = node.name.as_ref() {
                bar = bar.name(name.clone());
            }
            match chart_fill_gradient(node) {
                Some(ChartFillGradient::PerBar) => {
                    bar = bar.fill_gradient(move |p, _, _| {
                        let color = point_fill(p, stroke);
                        [
                            linear_color_stop(color.opacity(0.3), 0.0),
                            linear_color_stop(color, 1.0),
                        ]
                    });
                }
                Some(ChartFillGradient::Chart) => {
                    bar = bar.fill_gradient(move |p, range, chart_to_bar| {
                        let color = point_fill(p, stroke);
                        [
                            linear_color_stop(color.opacity(0.3), chart_to_bar(*range.start())),
                            linear_color_stop(color, chart_to_bar(*range.end())),
                        ]
                    });
                }
                Some(ChartFillGradient::Stops {
                    start,
                    start_at,
                    end,
                    end_at,
                }) => {
                    let start_c = parse_hex_color(&start).unwrap_or(stroke);
                    let end_c = parse_hex_color(&end).unwrap_or(stroke);
                    bar = bar.fill_gradient(move |_, _, _| {
                        [
                            linear_color_stop(start_c, start_at),
                            linear_color_stop(end_c, end_at),
                        ]
                    });
                }
                None => {
                    // Kit `fill` (not `fill_gradient`): solid hex or a linear
                    // gradient in bar-local or chart pixel space.
                    let node_fill = parse_chart_bar_fill(node.fill.as_ref());
                    bar = bar.fill(move |p, bar_bounds, chart_bounds, alignment| {
                        chart_bar_background(
                            parse_chart_bar_fill(p.fill.as_ref())
                                .as_ref()
                                .or(node_fill.as_ref()),
                            p.color.as_deref(),
                            stroke,
                            bar_bounds,
                            chart_bounds,
                            alignment,
                            p.series_y().unwrap_or(0.0),
                        )
                    });
                }
            }
            if let Some(corners) = chart_corner_radii(node) {
                bar = bar.corner_radii(corners);
            }
            bar = bar
                .label_axis(node.label_axis.unwrap_or(true))
                .value_axis(node.value_axis.unwrap_or(false))
                .grid(node.grid.unwrap_or(true))
                .tick_margin(chart_tick_margin(node));
            if let Some(ticks) = node.value_tick_count {
                bar = bar.value_tick_count(ticks as usize);
            }
            if labels_on {
                bar = bar.label(|p| p.bar_label());
            }
            bar = bar
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")));
            if let Some(n) = node.band_count {
                bar = bar.band_count(n);
            }
            if let Some(n) = node.band_tick_count {
                bar = bar.band_tick_count(n);
            }
            if let Some(v) = node.grid_dashed {
                bar = bar.grid_dashed(v);
            }
            if let Some(v) = &node.value_axis_label_placement {
                bar = bar.value_axis_label_placement(axis_label_placement(v));
            }
            if let Some(v) = node.value_tick_format.clone() {
                bar = bar.value_tick_format(move |n| format_chart_tick(n, &v));
            }
            if let Some(v) = node.padding_inner {
                bar = bar.padding_inner(v);
            }
            if let Some(v) = node.padding_outer {
                bar = bar.padding_outer(v);
            }
            if let Some(v) = node.min_length {
                bar = bar.min_length(v);
            }
            if let Some(v) = node.max_band_width {
                bar = bar.max_band_width(px(v));
            }
            let label_color = node
                .label_color
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(tooltip_color);
            bar = bar.label_color(move |p| {
                p.label_color
                    .as_deref()
                    .and_then(parse_hex_color)
                    .unwrap_or(label_color)
            });
            bar = bar
                .tooltip_title(chart_tooltip_title)
                .tooltip_value(|p, v| chart_tooltip_value(p, 0, v))
                .tooltip_value_color(move |p, v| chart_tooltip_color(p, 0, v, tooltip_color));
            if node
                .collection()
                .iter()
                .any(|i| i.tooltip_content.is_some())
            {
                bar = bar.tooltip_content(chart_tooltip_content);
            }
            if let Some(label) = node.accessibility_label.clone() {
                bar = bar.accessibility_label(label);
            }
            bar.into_any_element()
        }
        "area" => {
            ensure_series_values(&mut points);
            let n = points
                .iter()
                .map(|p| p.values.len())
                .max()
                .unwrap_or(1)
                .max(1);
            let meta = chart_series_meta(node);
            let stroke_kinds: Vec<ChartColorKind> = (0..n)
                .map(|i| area_series_stroke_kind(area_stroke_hex(&meta, i, node)))
                .collect();
            let fill_kinds: Vec<ChartColorKind> = (0..n)
                .map(|i| chart_color_kind(area_fill_hex(&meta, i)))
                .collect();
            let last_stroke = last_custom_color_index(&stroke_kinds);
            let last_fill = last_custom_color_index(&fill_kinds);
            let last_style = (0..n)
                .rev()
                .find(|&i| chart_stroke_style_name(area_style_raw(&meta, i, node)).is_some());
            let any_name = meta.iter().any(|s| !s.name.is_empty());
            let kit_chart_2 = cx.theme().chart_2;
            let mut chart = AreaChart::new(points).x(|p| p.label.clone());
            if chart_interactive(node) {
                chart = chart.id(SharedString::from(format!("{key}/plot")));
            }
            for i in 0..n {
                chart = chart.y(move |p| p.values.get(i).copied().unwrap_or(0.0));
                if any_name {
                    chart = chart.name(meta.get(i).map(|s| s.name.clone()).unwrap_or_default());
                }
                if last_stroke.is_some_and(|last| i <= last) {
                    let series_stroke = area_stroke_hex(&meta, i, node)
                        .and_then(parse_hex_color)
                        .unwrap_or(kit_chart_2);
                    chart = chart.stroke(series_stroke);
                }
                if last_fill.is_some_and(|last| i <= last) {
                    let series_fill = area_fill_hex(&meta, i)
                        .and_then(parse_hex_color)
                        .unwrap_or(kit_chart_2.opacity(0.4));
                    chart = chart.fill(series_fill);
                }
                if last_style.is_some_and(|last| i <= last) {
                    chart = match chart_stroke_style_name(area_style_raw(&meta, i, node)) {
                        Some("linear") => chart.linear(),
                        Some("step-after") => chart.step_after(),
                        _ => chart.natural(),
                    };
                }
            }
            chart = chart.tick_margin(chart_tick_margin(node));
            if let Some(show) = node.x_axis {
                chart = chart.x_axis(show);
            }
            if let Some(grid) = node.grid {
                chart = chart.grid(grid);
            }
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_title(chart_tooltip_title);
            chart = chart
                .tooltip_value(chart_tooltip_value)
                .tooltip_value_color(move |p, i, v| chart_tooltip_color(p, i, v, tooltip_color));
            if node
                .collection()
                .iter()
                .any(|i| i.tooltip_content.is_some())
            {
                chart = chart.tooltip_content(chart_tooltip_content);
            }
            if let Some([min, max]) = node.y_domain {
                chart = chart.y_domain(min, max);
            }
            if let Some(n) = node.point_count {
                chart = chart.point_count(n);
            }
            if let Some(v) = node.y_axis {
                chart = chart.y_axis(v);
            }
            if let Some(v) = &node.y_axis_label_placement {
                chart = chart.y_axis_label_placement(axis_label_placement(v));
            }
            if let Some(n) = node.y_tick_count {
                chart = chart.y_tick_count(n);
            }
            if let Some(n) = node.x_tick_count {
                chart = chart.x_tick_count(n);
            }
            if let Some(n) = node.grid_columns {
                chart = chart.grid_columns(n);
            }
            if let Some(v) = node.grid_dashed {
                chart = chart.grid_dashed(v);
            }
            if let Some(v) = node.y_tick_format.clone() {
                chart = chart.y_tick_format(move |n| format_chart_tick(n, &v));
            }
            if let Some([top, bottom]) = node.y_padding {
                chart = chart.y_padding(top, bottom);
            }
            for value in &node.reference_lines {
                chart = chart.reference_line(*value);
            }
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
        "pie" => {
            let pie_data: Vec<ChartPoint> = points
                .into_iter()
                .filter(|p| p.series_y().is_some())
                .collect();
            let install_color = pie_installs_color_fn(&pie_data);
            let any_inner = pie_uses_inner_radius_fn(&pie_data);
            let any_outer = pie_uses_outer_radius_fn(&pie_data);
            let node_inner = node.inner_radius.unwrap_or(0.0);
            let kit_chart_2 = cx.theme().chart_2;
            let mut pie = PieChart::new(pie_data).value(|p| p.series_y().unwrap_or(0.0) as f32);
            if install_color {
                pie = pie.color(move |p| {
                    p.color
                        .as_deref()
                        .and_then(parse_hex_color)
                        .unwrap_or(kit_chart_2)
                });
            }
            if any_inner {
                pie = pie.inner_radius_fn(move |arc| arc.data.inner_radius.unwrap_or(node_inner));
            } else if let Some(radius) = node.inner_radius {
                pie = pie.inner_radius(radius);
            }
            if let Some(ratio) = node.inner_radius_ratio {
                pie = pie.inner_radius_ratio(ratio);
            }
            if let Some(radius) = node.outer_radius {
                pie = pie.outer_radius(radius);
            }
            if any_outer {
                let fallback = pie_slice_default_outer_radius(node);
                pie = pie.outer_radius_fn(move |arc| arc.data.outer_radius.unwrap_or(fallback));
            }
            if let Some(angle) = node.pad_angle {
                pie = pie.pad_angle(angle);
            }
            if node.labels.unwrap_or(false) {
                pie = pie.label(|p| SharedString::from(p.label.clone()));
            }
            if let Some(color) = node.label_color.as_deref().and_then(parse_hex_color) {
                pie = pie.label_color(color);
            }
            if let Some(color) = node.label_line_color.as_deref().and_then(parse_hex_color) {
                pie = pie.label_line_color(move |_| color);
            }
            if let Some(gap) = node.label_gap {
                pie = pie.label_gap(gap);
            }
            pie = pie
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_name(chart_tooltip_title)
                .tooltip_value(|p, v, _| chart_tooltip_value(p, 0, v as f64));
            if let Some(label) = node.accessibility_label.clone() {
                pie = pie.accessibility_label(label);
            }
            pie.into_any_element()
        }
        "radar" => {
            ensure_series_values(&mut points);
            let n = points.iter().map(|p| p.values.len()).max().unwrap_or(0);
            let meta = chart_series_meta(node);
            let any_stroke = meta.iter().any(|s| s.stroke.is_some());
            let any_fill = meta.iter().any(|s| s.fill.is_some());
            let any_name = meta.iter().any(|s| !s.name.is_empty());
            let palette = chart_5_palette(cx);
            let mut radar = RadarChart::new(points).label(radar_dimension_label);
            if chart_interactive(node) {
                radar = radar.id(SharedString::from(format!("{key}/plot")));
            }
            if let Some(max) = node.max {
                radar = radar.max_value(max as f64);
            }
            if node.dot {
                radar = radar.dot();
            }
            radar = radar.grid(node.grid.unwrap_or(true));
            if let Some(color) = node.label_color.as_deref().and_then(parse_hex_color) {
                radar = radar.label_color(color);
            }
            if let Some(gap) = node.label_gap {
                radar = radar.label_gap(gap);
            }
            if let Some(radius) = node.outer_radius {
                radar = radar.outer_radius(radius);
            }
            if let Some(levels) = node.grid_levels {
                radar = radar.grid_levels(levels as usize);
            }
            for i in 0..n {
                radar = radar.value(move |p| p.values.get(i).copied().unwrap_or(0.0));
                if any_name {
                    radar = radar.name(meta.get(i).map(|s| s.name.clone()).unwrap_or_default());
                }
                if any_stroke {
                    let series_stroke = meta
                        .get(i)
                        .and_then(|s| s.stroke.as_deref())
                        .and_then(parse_hex_color)
                        .unwrap_or(palette[i % palette.len()]);
                    radar = radar.stroke(series_stroke);
                }
                if any_fill {
                    let series_fill = meta
                        .get(i)
                        .and_then(|s| s.fill.as_deref())
                        .and_then(parse_hex_color)
                        .unwrap_or_else(|| {
                            meta.get(i)
                                .and_then(|s| s.stroke.as_deref())
                                .and_then(parse_hex_color)
                                .unwrap_or(palette[i % palette.len()])
                                .opacity(0.3)
                        });
                    radar = radar.fill(series_fill);
                }
            }
            radar = radar
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_title(chart_tooltip_title)
                .tooltip_value(chart_tooltip_value)
                .tooltip_value_color(move |p, i, v| chart_tooltip_color(p, i, v, tooltip_color));
            if node
                .collection()
                .iter()
                .any(|i| i.tooltip_content.is_some())
            {
                radar = radar.tooltip_content(chart_tooltip_content);
            }
            if let Some(label) = node.accessibility_label.clone() {
                radar = radar.accessibility_label(label);
            }
            radar.into_any_element()
        }
        "candlestick" => {
            let candles: Vec<ChartPoint> = node
                .collection()
                .iter()
                .map(ChartPoint::from_item)
                .filter(|p| !p.label.is_empty() && p.has_ohlc())
                .enumerate()
                .map(|(index, point)| point.with_index(index))
                .collect();
            let mut chart = CandlestickChart::new(candles)
                .x(|p| p.label.clone())
                .open(|p| p.open.unwrap_or(0.0))
                .high(|p| p.high.unwrap_or(0.0))
                .low(|p| p.low.unwrap_or(0.0))
                .close(|p| p.close.unwrap_or(0.0))
                .tick_margin(chart_tick_margin(node))
                .grid(node.grid.unwrap_or(true));
            if let Some(ratio) = chart_body_width_ratio(node) {
                chart = chart.body_width_ratio(ratio);
            }
            if let Some(show) = node.x_axis {
                chart = chart.x_axis(show);
            }
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_title(chart_tooltip_title);
            chart = chart
                .tooltip_value(chart_tooltip_value)
                .tooltip_value_color(move |p, i, v| chart_tooltip_color(p, i, v, tooltip_color));
            if node
                .collection()
                .iter()
                .any(|i| i.tooltip_content.is_some())
            {
                chart = chart.tooltip_content(chart_tooltip_content);
            }
            if let Some(v) = node.max_band_width {
                chart = chart.max_band_width(px(v));
            }
            if let Some(v) = node.y_axis {
                chart = chart.y_axis(v);
            }
            if let Some([min, max]) = node.y_domain {
                chart = chart.y_domain(min, max);
            }
            if let Some(n) = node.y_tick_count {
                chart = chart.y_tick_count(n);
            }
            if let Some(v) = &node.y_axis_label_placement {
                chart = chart.y_axis_label_placement(axis_label_placement(v));
            }
            if let Some(v) = node.y_tick_format.clone() {
                chart = chart.y_tick_format(move |n| format_chart_tick(n, &v));
            }
            if !node.series.is_empty() {
                let palette = chart_5_palette(cx);
                let meta = chart_series_meta(node);
                for (i, series) in meta.iter().enumerate() {
                    let color = series
                        .stroke
                        .as_deref()
                        .or(series.fill.as_deref())
                        .and_then(parse_hex_color)
                        .unwrap_or(palette[i % palette.len()]);
                    chart = chart.line(series.name.clone(), color, move |p| {
                        p.values.get(i).copied()
                    });
                }
            }
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
        "radial bar" | "radialbar" => {
            let radial_data: Vec<ChartPoint> = points
                .into_iter()
                .filter(|p| p.series_y().is_some())
                .collect();
            let palette = chart_5_palette(cx);
            let mut chart = RadialBarChart::new(radial_data).value(|p| p.series_y().unwrap_or(0.0));
            if let Some(max) = node.max {
                chart = chart.max_value(max as f64);
            }
            if let Some(radius) = node.inner_radius {
                chart = chart.inner_radius(radius);
            }
            if let Some(radius) = node.outer_radius {
                chart = chart.outer_radius(radius);
            }
            if let Some(angle) = node.start_angle {
                chart = chart.start_angle(angle);
            }
            if let Some(angle) = node.end_angle {
                chart = chart.end_angle(angle);
            }
            if let Some(track) = node.track {
                chart = chart.track(track);
            }
            chart = chart.color(move |p| {
                p.color
                    .as_deref()
                    .and_then(parse_hex_color)
                    .unwrap_or(palette[p.index % palette.len()])
            });
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_name(chart_tooltip_title)
                .tooltip_value(|p, v| chart_tooltip_value(p, 0, v));
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
        "scatter" => {
            let mut scatter_points: Vec<ChartPoint> = node
                .collection()
                .iter()
                .map(ChartPoint::from_item)
                .filter(|p| p.x.is_some() && (p.series_y().is_some() || !p.values.is_empty()))
                .enumerate()
                .map(|(index, point)| point.with_index(index))
                .collect();
            ensure_series_values(&mut scatter_points);
            let n = scatter_points
                .iter()
                .map(|p| p.values.len())
                .max()
                .unwrap_or(1)
                .max(1);
            let meta = chart_series_meta(node);
            let palette = chart_5_palette(cx);
            let any_name = meta.iter().any(|s| !s.name.is_empty());
            let mut chart = ScatterChart::new(scatter_points).x(|p| p.x.unwrap_or(0.0));
            for i in 0..n {
                chart = chart.y(move |p| p.values.get(i).copied().unwrap_or(0.0));
                if any_name {
                    chart = chart.name(meta.get(i).map(|s| s.name.clone()).unwrap_or_default());
                } else if let Some(name) = node.name.as_ref().filter(|_| n == 1) {
                    chart = chart.name(name.clone());
                }
                let series_fill = meta
                    .get(i)
                    .and_then(|s| s.fill.as_deref().or(s.stroke.as_deref()))
                    .or_else(|| (n == 1).then_some(node.stroke.as_deref()).flatten())
                    .and_then(parse_hex_color)
                    .unwrap_or(palette[i % palette.len()]);
                chart = chart.fill(series_fill);
            }
            if let Some([min, max]) = node.x_domain {
                chart = chart.x_domain(min, max);
            }
            if let Some([min, max]) = node.y_domain {
                chart = chart.y_domain(min, max);
            }
            if let Some(v) = node.y_axis {
                chart = chart.y_axis(v);
            }
            if let Some(v) = node.y_tick_format.clone() {
                chart = chart.y_tick_format(move |n| format_chart_tick(n, &v));
            }
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_title(chart_tooltip_title)
                .tooltip_value(chart_tooltip_value);
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
        "sankey" => {
            let nodes = sankey_nodes(node);
            let links = sankey_links(&nodes, &node.links);
            let palette = chart_5_palette(cx);
            let any_custom = nodes.iter().any(|n| {
                matches!(
                    sankey_node_color_kind(n.index, n.color.as_deref()),
                    SankeyNodeColorKind::Custom(_)
                )
            });
            let custom_labels = nodes.iter().any(|n| !n.label_lines.is_empty());
            let mut chart = SankeyChart::new(nodes, links);
            if custom_labels {
                chart = chart.labels(sankey_custom_labels);
            } else {
                if node.node_label.unwrap_or(true) {
                    chart = chart.node_label(|n| n.label.clone().into());
                }
                if node.value_label.unwrap_or(true) {
                    chart = chart.value_label(|_, v| format_chart_number(v).into());
                }
            }
            if let Some(align) = sankey_align(node) {
                chart = chart.node_align(align);
            }
            if let Some(scale) = sankey_value_scale(node) {
                chart = chart.value_scale(scale);
            }
            if let Some(width) = node.node_width {
                chart = chart.node_width(width);
            }
            if let Some(padding) = node.node_padding {
                chart = chart.node_padding(padding);
            }
            if let Some(iterations) = node.iterations {
                chart = chart.iterations(iterations as usize);
            }
            if let Some(radius) = node.node_corner_radius {
                chart = chart.node_corner_radius(px(radius));
            }
            if let Some(opacity) = node.link_opacity {
                chart = chart.link_opacity(opacity);
            }
            if let Some(width) = node.min_link_width {
                chart = chart.min_link_width(width);
            }
            if let Some(gap) = node.label_gap {
                chart = chart.label_gap(gap);
            }
            if any_custom {
                chart = chart.node_color(move |n| {
                    match sankey_node_color_kind(n.index, n.color.as_deref()) {
                        SankeyNodeColorKind::Custom(color) => {
                            parse_hex_color(&color).unwrap_or(palette[n.index % palette.len()])
                        }
                        SankeyNodeColorKind::Palette(index) => palette[index],
                    }
                });
            }
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")));
            chart = chart
                .tooltip_name(chart_tooltip_title)
                .tooltip_value(|p, v| chart_tooltip_value(p, 0, v));
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
        _ => {
            let mut chart = LineChart::new(points)
                .x(|p| p.label.clone())
                .y(|p| p.series_y().unwrap_or(0.0))
                .tick_margin(chart_tick_margin(node));
            if chart_interactive(node) {
                chart = chart.id(SharedString::from(format!("{key}/plot")));
            }
            if let Some(name) = node.name.as_ref() {
                chart = chart.name(name.clone());
            }
            if let Some(color) = node.stroke.as_deref().and_then(parse_hex_color) {
                chart = chart.stroke(color);
            }
            chart = match chart_stroke_style_name(node.stroke_style.as_deref()) {
                Some("linear") => chart.linear(),
                Some("step-after") => chart.step_after(),
                Some("natural") => chart.natural(),
                _ => chart,
            };
            if node.dot {
                chart = chart.dot();
            }
            if let Some(show) = node.x_axis {
                chart = chart.x_axis(show);
            }
            if let Some(grid) = node.grid {
                chart = chart.grid(grid);
            }
            chart = chart
                .interactive(chart_interactive(node))
                .appear(node.appear.unwrap_or(true))
                .when_some(node.appear_key.clone(), |chart, key| chart.appear_key(key))
                .id(SharedString::from(format!("{key}/plot")))
                .tooltip_title(chart_tooltip_title);
            chart = chart
                .tooltip_value(|p, v| chart_tooltip_value(p, 0, v))
                .tooltip_value_color(move |p, v| chart_tooltip_color(p, 0, v, tooltip_color));
            if node
                .collection()
                .iter()
                .any(|i| i.tooltip_content.is_some())
            {
                chart = chart.tooltip_content(chart_tooltip_content);
            }
            if let Some([min, max]) = node.y_domain {
                chart = chart.y_domain(min, max);
            }
            if let Some(n) = node.point_count {
                chart = chart.point_count(n);
            }
            if let Some(v) = node.y_axis {
                chart = chart.y_axis(v);
            }
            if let Some(v) = &node.y_axis_label_placement {
                chart = chart.y_axis_label_placement(axis_label_placement(v));
            }
            if let Some(n) = node.y_tick_count {
                chart = chart.y_tick_count(n);
            }
            if let Some(n) = node.x_tick_count {
                chart = chart.x_tick_count(n);
            }
            if let Some(n) = node.grid_columns {
                chart = chart.grid_columns(n);
            }
            if let Some(v) = node.grid_dashed {
                chart = chart.grid_dashed(v);
            }
            if let Some(v) = node.y_tick_format.clone() {
                chart = chart.y_tick_format(move |n| format_chart_tick(n, &v));
            }
            if let Some([top, bottom]) = node.y_padding {
                chart = chart.y_padding(top, bottom);
            }
            for value in &node.reference_lines {
                chart = chart.reference_line(*value);
            }
            if let Some(label) = node.accessibility_label.clone() {
                chart = chart.accessibility_label(label);
            }
            chart.into_any_element()
        }
    };
    // Inner chart fills the clj-gpui viewport wrapper (layout/style live
    // on the outer `viewport_sized` / panel wrap, not here).
    v_flex()
        .id(SharedString::from(key.to_string()))
        .size_full()
        .child(chart)
        .into_any_element()
}

pub fn text_view_style(value: &Value) -> gpui_component::text::TextViewStyle {
    use gpui_component::text::TextViewStyle;
    let mut style = TextViewStyle::default();
    if let Some(gap) = value.get("paragraph-gap").and_then(Value::as_f64) {
        style.paragraph_gap = gpui::rems(gap as f32);
    }
    if let Some(size) = value.get("heading-base-font-size").and_then(Value::as_f64) {
        style.heading_base_font_size = px(size as f32);
    }
    if let Some(sizes) = value.get("heading-font-sizes").and_then(Value::as_array) {
        let sizes: Vec<Option<f32>> = sizes.iter().map(|v| v.as_f64().map(|v| v as f32)).collect();
        style = style.heading_font_size(move |level, base| {
            sizes
                .get(level.saturating_sub(1) as usize)
                .and_then(|v| *v)
                .map(px)
                .unwrap_or(base)
        });
    }
    for (key, target) in [
        ("code-block", &mut style.code_block),
        ("table", &mut style.table),
        ("table-head", &mut style.table_head),
        ("table-cell", &mut style.table_cell),
    ] {
        if let Some(node) = value
            .get(key)
            .and_then(|v| serde_json::from_value::<Node>(v.clone()).ok())
        {
            *target = mapping::apply_styled(div(), &node).style().clone();
        }
    }
    if let Some(inline) = value.get("inline-code") {
        style.inline_code.color = inline
            .get("color")
            .and_then(Value::as_str)
            .and_then(parse_hex_color);
        style.inline_code.background_color = inline
            .get("bg")
            .and_then(Value::as_str)
            .and_then(parse_hex_color);
        if inline.get("font-weight").and_then(Value::as_str) == Some("bold") {
            style.inline_code.font_weight = Some(gpui::FontWeight::BOLD);
        }
    }
    if let Some(dark) = value.get("is-dark").and_then(Value::as_bool) {
        style.is_dark = dark;
    }
    style
}

pub fn text_view_motion(value: &Value) -> gpui_component::text::TextViewMotion {
    use gpui_kit::base::motion::Easing;
    let duration = |key| {
        std::time::Duration::try_from_secs_f64(
            value
                .get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.)
                .unwrap_or(0.),
        )
        .unwrap_or_default()
    };
    let easing = match value.get("easing").and_then(Value::as_str) {
        Some("linear") => Easing::Linear,
        Some("ease") => Easing::Ease,
        Some("ease-in") => Easing::EaseIn,
        Some("ease-in-out") => Easing::EaseInOut,
        _ => Easing::EaseOut,
    };
    gpui_component::text::TextViewMotion::default()
        .with_stream_fade(duration("duration"))
        .with_stream_fade_stagger(duration("stagger"))
        .with_stream_fade_easing(easing)
}

/// Declarative Markdown plugin: Clojure computes source matches and widget trees
/// during export; Kit owns AST conversion, inline layout, selection and painting.
struct CljMarkdownPlugin {
    name: String,
    item: Item,
    source_range: Option<[usize; 2]>,
}
impl gpui_component::text::MarkdownPlugin for CljMarkdownPlugin {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_block(&self) -> bool {
        self.item.variant.as_deref() != Some("inline")
    }
    fn parse(
        &self,
        node: &gpui_component::text::markdown_ast::Node,
        cx: &gpui_component::text::MarkdownParseContext<'_>,
    ) -> Option<gpui_component::text::MarkdownNode> {
        let source = cx.node_source(node)?;
        let [start, end] = self.source_range?;
        let range = node.position()?;
        if range.start.offset + cx.offset() != start || range.end.offset + cx.offset() != end {
            return None;
        }
        if self
            .item
            .source
            .as_ref()
            .is_some_and(|expected| source != expected)
        {
            return None;
        }
        let text = self
            .item
            .text
            .clone()
            .or_else(|| self.item.label.clone())
            .unwrap_or_else(|| source.to_string());
        Some(
            gpui_component::text::MarkdownNode::new(self.name.clone(), ())
                .text(text)
                .markdown(source.to_string()),
        )
    }
    fn render(
        &self,
        node: &gpui_component::text::MarkdownNode,
        _: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        self.item
            .content
            .clone()
            .map(crate::protocol::Content::Node)
            .unwrap_or_else(|| node.as_text().into())
            .into_any_element()
    }
    fn render_inline(
        &self,
        node: &gpui_component::text::MarkdownNode,
        _: &gpui_component::text::InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_component::text::InlineElement> {
        // An absent widget deliberately uses Kit's atomic text fallback.
        self.item.content.as_ref()?;
        let mut element = gpui_component::text::InlineElement::new(self.render(node, window, cx));
        if let Some(baseline) = self.item.baseline {
            element = element.with_baseline(px(baseline));
        }
        Some(element)
    }
}

fn markdown_extensions(node: &Node, key: &str) -> MarkdownExtensions {
    use std::hash::{Hash, Hasher};
    let mut extensions = MarkdownExtensions::default();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    node.frontmatter.hash(&mut hash);
    node.mdx.hash(&mut hash);
    node.raw_html.hash(&mut hash);
    if node.frontmatter {
        extensions = extensions.frontmatter().plugin(FrontmatterPlugin::new());
    }
    if node.mdx.unwrap_or(false) {
        extensions = extensions.mdx();
    }
    if let Some(raw_html) = node.raw_html {
        extensions = extensions.raw_html(raw_html);
    }
    for (index, item) in node.items.iter().enumerate() {
        let name = format!("{key}/extension/{index}/{}", item.id_or_label());
        name.hash(&mut hash);
        item.source.hash(&mut hash);
        item.source_range.hash(&mut hash);
        item.source_pattern.hash(&mut hash);
        item.variant.hash(&mut hash);
        item.text.hash(&mut hash);
        item.label.hash(&mut hash);
        let body = node
            .text
            .as_deref()
            .or(node.message.as_deref())
            .unwrap_or("");
        // Each recipe identifies one AST occurrence, so repeated snippets never
        // mount the same stateful widget id twice. Use explicit ranges for repeats.
        let source_range = item.source_range.or_else(|| {
            if let Some(source) = &item.source {
                body.find(source).map(|start| [start, start + source.len()])
            } else {
                let pattern = regex::Regex::new(item.source_pattern.as_ref()?).ok()?;
                pattern.find(body).map(|found| [found.start(), found.end()])
            }
        });
        source_range.hash(&mut hash);
        extensions = extensions.plugin(CljMarkdownPlugin {
            name,
            item: item.clone(),
            source_range,
        });
    }
    // Kit permits renderer-only changes without reparsing the document.
    extensions.parser_revision(hash.finish())
}

pub fn paint_markdown(node: &Node, key: &str) -> gpui::AnyElement {
    paint_markdown_with_state(node, key, None)
}

pub fn paint_markdown_with_state(
    node: &Node,
    key: &str,
    state: Option<&Entity<gpui_component::text::TextViewState>>,
) -> gpui::AnyElement {
    let body = node
        .text
        .clone()
        .or_else(|| node.message.clone())
        .unwrap_or_default();
    let html = node
        .format
        .as_deref()
        .map(crate::catalog::normalize)
        .as_deref()
        == Some("html")
        || node.kind == "html";
    let mut view = if let Some(state) = state {
        TextView::new(state)
    } else if html {
        TextView::html(SharedString::from(key.to_string()), body)
    } else {
        TextView::markdown(SharedString::from(key.to_string()), body)
    };
    if !html {
        view = view.markdown_extensions(markdown_extensions(node, key));
    }
    if let Some(style) = &node.text_style {
        view = view.style(text_view_style(style));
    }
    if let Some(motion) = &node.text_motion {
        view = view.motion(text_view_motion(motion));
    }
    view = view.selectable(node.selectable.unwrap_or(true));
    if node.height.is_some() || node.flex.unwrap_or(0.0) >= 1.0 {
        view = view.scrollable(true);
    }
    if let Some(scrollable) = node.scrollable {
        view = view.scrollable(scrollable);
    }
    if let Some(fade) = node.stream_fade {
        view = view.stream_fade(fade);
    }
    if let Some(lines) = node.max_lines {
        view = view.max_lines(lines);
    }
    if let Some(format) = &node.selection_format {
        view = view.selection_format(if format == "plain" || format == "plain-text" {
            gpui_component::text::SelectionFormat::Plain
        } else if format == "source-across-styles" {
            gpui_component::text::SelectionFormat::SourceAcrossStyles
        } else {
            gpui_component::text::SelectionFormat::Source
        });
    }
    if let Some(actions) = node.code_block_actions.clone() {
        view =
            view.code_block_actions(move |_, _, _| crate::protocol::Content::Node(actions.clone()));
    }
    if let Some(actions) = node.table_actions.clone() {
        view = view.table_actions(move |_, _, _| crate::protocol::Content::Node(actions.clone()));
    }
    if node.on_link_click.is_some() {
        let key = node
            .id
            .clone()
            .or_else(|| node.source_path.clone())
            .unwrap_or_else(|| key.to_string());
        view = view.on_link_click(move |href, _, window, cx| {
            crate::renderer::window_action_emitter(window, cx)(
                crate::overlay::QueuedAction::WidgetValue {
                    key: key.clone(),
                    event: "link-click".into(),
                    value: json!(href.as_str()),
                },
                cx,
            );
        });
    }
    if node.on_link_hover.is_some() {
        let key = node
            .id
            .clone()
            .or_else(|| node.source_path.clone())
            .unwrap_or_else(|| key.to_string());
        view = view.on_link_hover(move |href, window, cx| {
            crate::renderer::window_action_emitter(window, cx)(
                crate::overlay::QueuedAction::WidgetValue {
                    key: key.clone(),
                    event: "link-hover".into(),
                    value: match href {
                        Some(url) => json!(url.as_ref()),
                        None => Value::Null,
                    },
                },
                cx,
            );
        });
    }
    if node.on_task_toggle.is_some() {
        let key = node
            .id
            .clone()
            .or_else(|| node.source_path.clone())
            .unwrap_or_else(|| key.to_string());
        view = view.on_task_toggle(move |ev, window, cx| {
            crate::renderer::window_action_emitter(window, cx)(
                crate::overlay::QueuedAction::WidgetValue {
                    key: key.clone(),
                    event: "task-toggle".into(),
                    value: json!({
                        "checked": ev.checked(),
                        "item-range": [ev.item_range().start, ev.item_range().end],
                        "marker-range": [ev.marker_range().start, ev.marker_range().end],
                    }),
                },
                cx,
            );
        });
    }
    if node.on_reveal.is_some() {
        let key = key.to_string();
        view=view.on_reveal(move |bounds,window,cx| crate::renderer::window_action_emitter(window,cx)(crate::overlay::QueuedAction::WidgetValue {key:key.clone(),event:"reveal".into(),value:json!({"x":f32::from(bounds.origin.x),"y":f32::from(bounds.origin.y),"width":f32::from(bounds.size.width),"height":f32::from(bounds.size.height)})},cx));
    }
    view.into_any_element()
}

#[derive(Clone)]
pub struct VirtualRow {
    pub id: String,
    pub label: String,
    pub content: Option<Box<Node>>,
    pub height: f32,
}

pub struct VirtualListView {
    pub items: Vec<VirtualRow>,
    pub axis: Axis,
    pub selected: Option<String>,
    pub on_change: Option<String>,
    pub cmd_tx: mpsc::Sender<Cmd>,
    pub scroll_handle: VirtualListScrollHandle,
}

impl VirtualListView {
    pub fn from_node(node: &Node, cmd_tx: mpsc::Sender<Cmd>) -> Self {
        let items = node
            .collection()
            .iter()
            .map(|item| VirtualRow {
                id: item.id_or_label(),
                label: item.label_or_id(),
                content: item.content.clone(),
                height: item.height.unwrap_or(36.0).max(18.0),
            })
            .collect();
        Self {
            items,
            axis: mapping::parse_virtual_list_axis(node.orientation.as_deref()),
            selected: node.string_value(),
            on_change: node.on_change.clone(),
            cmd_tx,
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }

    pub fn sync_from_node(&mut self, node: &Node, cmd_tx: mpsc::Sender<Cmd>) {
        let scroll_handle = self.scroll_handle.clone();
        *self = Self::from_node(node, cmd_tx);
        self.scroll_handle = scroll_handle;
    }

    fn paint_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let vertical = self.axis == Axis::Vertical;
        let accent = cx.theme().accent;
        range
            .filter_map(|ix| self.items.get(ix).cloned())
            .map(|row| {
                let selected = self.selected.as_deref() == Some(row.id.as_str());
                let cmd_tx = self.cmd_tx.clone();
                let on_change = self.on_change.clone();
                let id = row.id.clone();
                div()
                    .id(SharedString::from(row.id.clone()))
                    .when(vertical, |this| this.w_full().h(px(row.height)))
                    .when(!vertical, |this| this.h_full().w(px(row.height)))
                    .px_2()
                    .flex()
                    .items_center()
                    .when(selected, |this| {
                        this.font_weight(gpui::FontWeight::SEMIBOLD).bg(accent)
                    })
                    .child(
                        row.content
                            .map(|node| protocol::Content::Node(node).into_any_element())
                            .unwrap_or_else(|| row.label.into_any_element()),
                    )
                    .on_click(move |_, _, _| {
                        if let Some(callback) = on_change.clone() {
                            protocol::send_callbacks(
                                &cmd_tx,
                                vec![protocol::CallbackCall::with_value(
                                    callback,
                                    json!(id.clone()),
                                )],
                            );
                        }
                    })
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for VirtualListView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = Rc::new(
            self.items
                .iter()
                .map(|row| {
                    if self.axis == Axis::Vertical {
                        size(px(0.), px(row.height))
                    } else {
                        size(px(row.height), px(0.))
                    }
                })
                .collect(),
        );
        if self.axis == Axis::Vertical {
            v_virtual_list(cx.entity(), "vlist", sizes, Self::paint_rows)
                .track_scroll(&self.scroll_handle)
                .into_any_element()
        } else {
            h_virtual_list(cx.entity(), "hlist", sizes, Self::paint_rows)
                .track_scroll(&self.scroll_handle)
                .into_any_element()
        }
    }
}

/// Host-owned dock panel. `panel_name` is a stable serialize id; Clojure
/// titles distinguish tabs. Content is painted by `RootView` via a weak ref
/// after `RootView::render` returns, so slot retain has already run — dock
/// bodies use the static overlay painter plus markdown.
pub struct CljPanel {
    pub dock_key: String,
    pub spec: Item,
    pub title: SharedString,
    pub live: Rc<RefCell<Node>>,
    pub path: String,
    pub emit: crate::overlay::ActionEmitter,
    focus: FocusHandle,
}

impl CljPanel {
    pub fn new(
        dock_key: String,
        spec: Item,
        title: impl Into<SharedString>,
        live: Rc<RefCell<Node>>,
        path: String,
        emit: crate::overlay::ActionEmitter,
        focus: FocusHandle,
    ) -> Self {
        Self {
            dock_key,
            spec,
            title: title.into(),
            live,
            path,
            emit,
            focus,
        }
    }
    fn emit_event(&self, event: &str, value: Value, cx: &mut Context<Self>) {
        let emit = self.emit.clone();
        let action = crate::overlay::QueuedAction::WidgetValue {
            key: self.dock_key.clone(),
            event: "panel-event".into(),
            value: json!({"id":self.spec.id_or_label(),"event":event,"value":value}),
        };
        cx.defer(move |cx| emit(action, cx));
    }
}

impl EventEmitter<PanelEvent> for CljPanel {}

impl Focusable for CljPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CljPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let node = self.live.borrow().clone();
        paint_panel_body(&node, &self.path, self.emit.clone(), window, cx)
    }
}

pub fn paint_panel_body(
    node: &Node,
    path: &str,
    emit: crate::overlay::ActionEmitter,
    _window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    if let Some(element) = crate::renderer::embedded_node(node, path, Some(cx), None) {
        return element;
    }
    match node.kind.as_str() {
        "markdown" | "html" => paint_markdown(node, path),
        "chart" => {
            let (width, height) = chart_viewport(node);
            v_flex()
                .w(px(width))
                .h(px(height))
                .min_h_0()
                .child(paint_chart(node, path, cx))
                .into_any_element()
        }
        _ if !node.children.is_empty() => {
            crate::overlay::paint_static(&node.children, emit, path, Some(cx))
        }
        _ => crate::overlay::paint_static(std::slice::from_ref(node), emit, path, Some(cx)),
    }
}

impl gpui::base::dock::Panel for CljPanel {
    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.emit_event("active", json!(active), cx);
    }
    fn set_zoomed(&mut self, zoomed: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.emit_event("zoomed", json!(zoomed), cx);
    }
    fn on_added_to(
        &mut self,
        _: gpui::WeakEntity<gpui::base::dock::TabGroup>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.emit_event("added", Value::Null, cx);
    }
    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.emit_event("removed", Value::Null, cx);
    }
    fn dump(&self, _: &App) -> gpui::base::dock::PanelState {
        let mut state = gpui::base::dock::PanelState::new("clj-gpui-panel");
        state.info = gpui::base::dock::PanelInfo::panel(json!({"id": self.spec.id_or_label()}));
        state
    }
    fn panel_name(&self) -> &'static str {
        "clj-gpui-panel"
    }
    fn closable(&self, _: &App) -> bool {
        self.spec.closable.unwrap_or(false)
    }
    fn zoomable(&self, _: &App) -> bool {
        self.spec.zoomable.unwrap_or(false)
    }
    fn visible(&self, _: &App) -> bool {
        self.spec.visible.unwrap_or(true)
    }
}
impl StyledPanel for CljPanel {
    fn toolbar_buttons(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<gpui_component::button::Button>> {
        if self.spec.children.is_empty() {
            return None;
        }
        Some(
            self.spec
                .children
                .iter()
                .enumerate()
                .filter(|(_, node)| node.kind == "button")
                .map(|(i, node)| {
                    let key = node
                        .id
                        .clone()
                        .or_else(|| node.source_path.clone())
                        .unwrap_or_else(|| format!("{}-toolbar-{i}", self.path));
                    let mut button = crate::overlay::apply_button_chrome(
                        gpui_component::button::Button::new(SharedString::from(key.clone())),
                        node,
                        Some(cx),
                    );
                    if let Some(text) = &node.text {
                        button = button.label(text.clone());
                    }
                    button = button.children(
                        node.children
                            .iter()
                            .cloned()
                            .map(|child| protocol::Content::Node(Box::new(child))),
                    );
                    if node.on_click.is_some() {
                        let emit = self.emit.clone();
                        button = button.on_click(move |_, _, cx| {
                            emit(
                                crate::overlay::QueuedAction::ButtonClick { key: key.clone() },
                                cx,
                            )
                        });
                    }
                    mapping::apply_styled(button, node)
                })
                .collect(),
        )
    }
    fn dropdown_menu(
        &mut self,
        menu: gpui_component::menu::PopupMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_component::menu::PopupMenu {
        crate::overlay::fill_popup_menu(
            menu,
            &self.spec.items,
            &self.dock_key,
            &[self.spec.id_or_label()],
            self.emit.clone(),
            window,
            cx,
        )
    }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.spec
            .header
            .clone()
            .map(|node| protocol::Content::Node(node).into_any_element())
            .unwrap_or_else(|| self.title.clone().into_any_element())
    }
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        self.spec.tab_name.clone().map(Into::into)
    }
    fn title_style(&self, _: &App) -> Option<gpui_component::dock::TitleStyle> {
        let style = self.spec.title_style.as_ref()?;
        Some(gpui_component::dock::TitleStyle {
            background: parse_hex_color(style.bg.as_deref()?)?,
            foreground: parse_hex_color(style.color.as_deref()?)?,
        })
    }
    fn title_suffix(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<impl IntoElement> {
        self.spec.suffix.clone()
    }
    fn title_bar(&self, _: &App) -> bool {
        self.spec.title_bar.unwrap_or(true)
    }
    fn inner_padding(&self, _: &App) -> bool {
        self.spec.inner_padding.unwrap_or(true)
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        if !self.spec.zoomable.unwrap_or(false) {
            return None;
        }
        match self.spec.zoom_control.as_deref() {
            Some("none") => None,
            Some("toolbar") => Some(PanelControl::Toolbar),
            Some("both") => Some(PanelControl::Both),
            _ => Some(PanelControl::Menu),
        }
    }
}

/// Live `nav-page` view. Reads a RefCell so callback ids stay current
/// without rebuilding the Kit stack. Deferred production rendering runs after
/// the native page entity has released its render borrow.
pub struct CljNavPage {
    pub live: Rc<RefCell<Node>>,
    pub path: String,
    cmd_tx: mpsc::Sender<Cmd>,
}

impl CljNavPage {
    pub fn new(live: Rc<RefCell<Node>>, path: String, cmd_tx: mpsc::Sender<Cmd>) -> Self {
        Self { live, path, cmd_tx }
    }

    /// Replace the live catalog template. Must `notify` so GPUI re-renders
    /// with the current export-tree callback ids (an unchanged trail can
    /// still receive `cb-42` in place of the painted `cb-17`). Forward-branch
    /// pages get the same update so a later `forward()` cannot restore a
    /// stale callback id.
    pub fn replace_live(&mut self, node: Node, cx: &mut Context<Self>) {
        *self.live.borrow_mut() = node;
        cx.notify();
    }
}

impl Render for CljNavPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let node = self.live.borrow().clone();
        crate::overlay::paint_scroller_tree(&node, &self.path, &self.cmd_tx, Some(cx))
    }
}

pub fn dock_side(item: &Item) -> &'static str {
    match item
        .side
        .as_deref()
        .map(crate::catalog::normalize)
        .as_deref()
    {
        Some("left") => "left",
        Some("right") => "right",
        Some("bottom") => "bottom",
        _ => "center",
    }
}

pub fn is_settings_field(item: &Item) -> bool {
    matches!(
        item.variant
            .as_deref()
            .map(crate::catalog::normalize)
            .as_deref(),
        Some("switch" | "checkbox" | "number" | "dropdown" | "select" | "input")
    )
}

/// Group wrapper: nested `:items` and no field `:variant`.
///
/// A `:variant :dropdown` / `:select` field also has option `:items`; that
/// stays a field. Do not treat `(seq :items)` alone as a group.
pub fn is_settings_group(item: &Item) -> bool {
    !item.items.is_empty() && !is_settings_field(item)
}

pub fn settings_groups(page: &Item) -> Vec<Item> {
    if page.items.iter().any(is_settings_group) {
        page.items
            .iter()
            .map(|row| {
                if is_settings_group(row) {
                    row.clone()
                } else {
                    Item {
                        items: vec![row.clone()],
                        ..Item::default()
                    }
                }
            })
            .collect()
    } else {
        vec![Item {
            label: Some(page.label_or_id()),
            items: page.items.clone(),
            ..Item::default()
        }]
    }
}

pub fn settings_pages(node: &Node, cmd_tx: &mpsc::Sender<Cmd>) -> Vec<SettingPage> {
    node.collection()
        .iter()
        .map(|page| {
            let title = page.label_or_id();
            let mut setting_page = SettingPage::new(title)
                .resettable(page.resettable.unwrap_or(true))
                .default_open(page.default_open.unwrap_or(false));
            if let Some(icon) =
                mapping::icon_from_parts(page.icon.as_deref(), page.icon_svg.as_deref())
            {
                setting_page = setting_page.icon(icon);
            }
            if let Some(description) = &page.description {
                setting_page = setting_page.description(description.clone());
            }
            if let Some(style) = &page.title_style {
                setting_page =
                    setting_page.header_style(mapping::apply_styled(div(), style).style());
            }
            if let Some(suffix) = &page.suffix {
                let suffix = suffix.clone();
                setting_page = setting_page.title_suffix(move |_, _| suffix.clone());
            }
            for group in settings_groups(page) {
                let mut setting_group = SettingGroup::new();
                if let Some(label) = group.label.clone() {
                    setting_group = setting_group.title(label);
                }
                if let Some(description) = &group.description {
                    setting_group = setting_group.description(description.clone());
                }
                if let Some(variant) = &group.variant {
                    setting_group =
                        setting_group.variant(mapping::parse_group_variant(Some(variant)));
                }
                if let Some(footer) = &group.footer {
                    let footer = footer.clone();
                    setting_group =
                        setting_group.footer(move |_, _| protocol::Content::Node(footer.clone()));
                }
                for field in group.items {
                    setting_group = setting_group.item(settings_field(&field, cmd_tx, node));
                }
                setting_page = setting_page.group(setting_group);
            }
            setting_page
        })
        .collect()
}

fn settings_field(field: &Item, cmd_tx: &mpsc::Sender<Cmd>, node: &Node) -> SettingItem {
    let title = field.label_or_id();
    let id = field.id_or_label();
    let kind = field
        .variant
        .as_deref()
        .map(crate::catalog::normalize)
        .unwrap_or_else(|| infer_settings_kind(field));
    let on_change = node.on_change.clone();
    let tx = cmd_tx.clone();
    let emit = move |value: Value| {
        if let Some(callback) = on_change.clone() {
            protocol::send_callbacks(
                &tx,
                vec![protocol::CallbackCall::with_value(
                    callback,
                    json!({"id": id.clone(), "value": value}),
                )],
            );
        }
    };
    let mut item = if let Some(content) = field.content.clone() {
        let disabled = field.disabled;
        let mut item = SettingItem::render(move |_, _, _| {
            crate::renderer::content_element(protocol::Content::Node(content.clone()), disabled)
        });
        if let Some(callback) = field.on_reset.clone() {
            let tx = cmd_tx.clone();
            let dirty = field.dirty.unwrap_or(false);
            item = item.on_reset(
                move |_| dirty,
                move |_, _| {
                    protocol::send_callbacks(
                        &tx,
                        vec![protocol::CallbackCall::fire(callback.clone())],
                    )
                },
            );
        }
        item
    } else {
        match kind.as_str() {
            "switch" | "checkbox" => {
                let checked = field.checked.unwrap_or(false);
                let control = if kind == "checkbox" {
                    SettingField::checkbox(move |_| checked, move |v, _| emit(json!(v)))
                } else {
                    SettingField::switch(move |_| checked, move |v, _| emit(json!(v)))
                };
                SettingItem::new(
                    title,
                    setting_field_options(
                        control,
                        field,
                        field.default_value.as_ref().and_then(Value::as_bool),
                        cmd_tx,
                    ),
                )
            }
            "number" => {
                let n = field.number_value().unwrap_or(0.0) as f64;
                let options = NumberFieldOptions {
                    min: field.min.unwrap_or(f32::MIN) as f64,
                    max: field.max.unwrap_or(f32::MAX) as f64,
                    step: field.step.unwrap_or(1.0).max(0.000_001) as f64,
                };
                let control =
                    SettingField::number_input(options, move |_| n, move |v, _| emit(json!(v)));
                SettingItem::new(
                    title,
                    setting_field_options(
                        control,
                        field,
                        field.default_value.as_ref().and_then(Value::as_f64),
                        cmd_tx,
                    ),
                )
            }
            "dropdown" | "select" => {
                let selected: SharedString = field.string_value().unwrap_or_default().into();
                let options: Vec<(SharedString, SharedString)> = field
                    .items
                    .iter()
                    .map(|opt| (opt.id_or_label().into(), opt.label_or_id().into()))
                    .collect();
                let control = if field.scrollable.unwrap_or(false) {
                    SettingField::scrollable_dropdown(
                        options,
                        move |_| selected.clone(),
                        move |v, _| emit(json!(v.to_string())),
                    )
                } else {
                    SettingField::dropdown(
                        options,
                        move |_| selected.clone(),
                        move |v, _| emit(json!(v.to_string())),
                    )
                };
                SettingItem::new(
                    title,
                    setting_field_options(control, field, setting_string_default(field), cmd_tx),
                )
            }
            _ => {
                let text: SharedString = field
                    .text
                    .clone()
                    .or_else(|| field.string_value())
                    .unwrap_or_default()
                    .into();
                let control = SettingField::input(
                    move |_| text.clone(),
                    move |v, _| emit(json!(v.to_string())),
                );
                SettingItem::new(
                    title,
                    setting_field_options(control, field, setting_string_default(field), cmd_tx),
                )
            }
        }
    };
    item = item
        .disabled(field.disabled)
        .keywords(field.keywords.clone());
    if let Some(description) = &field.description {
        item = item.description(description.clone());
    }
    if let Some(orientation) = &field.orientation {
        item = item.layout(if orientation == "vertical" {
            gpui::Axis::Vertical
        } else {
            gpui::Axis::Horizontal
        });
    }
    item
}

fn setting_string_default(field: &Item) -> Option<SharedString> {
    field
        .default_value
        .as_ref()
        .and_then(Value::as_str)
        .map(|s| SharedString::from(s.to_string()))
}

fn setting_field_options<T>(
    mut control: SettingField<T>,
    field: &Item,
    default: Option<T>,
    tx: &mpsc::Sender<Cmd>,
) -> SettingField<T> {
    if let Some(default) = default {
        control = control.default_value(default);
    }
    if let Some(style) = &field.style {
        control = mapping::apply_styled(control, style);
    }
    if let Some(callback) = field.on_reset.clone() {
        let tx = tx.clone();
        let dirty = field.dirty.unwrap_or(false);
        control = control.on_reset(
            move |_| dirty,
            move |_, _| {
                protocol::send_callbacks(&tx, vec![protocol::CallbackCall::fire(callback.clone())])
            },
        );
    }
    control
}

fn infer_settings_kind(field: &Item) -> String {
    if field.checked.is_some() {
        "switch".into()
    } else if !field.items.is_empty() {
        "dropdown".into()
    } else if field.number_value().is_some() && field.text.is_none() {
        "number".into()
    } else {
        "input".into()
    }
}

pub fn build_settings(node: &Node, key: &str, cmd_tx: &mpsc::Sender<Cmd>) -> Settings {
    let mut settings = Settings::new(SharedString::from(key.to_string()));
    let items = node.collection();
    let pages = settings_pages(node, cmd_tx);
    let mut current_section: Option<(String, Vec<SettingPage>)> = None;
    for (item, page) in items.iter().zip(pages) {
        match item.section.as_deref().filter(|s| !s.is_empty()) {
            Some(heading) => match &mut current_section {
                Some((cur, list)) if cur == heading => list.push(page),
                _ => {
                    if let Some((cur, list)) = current_section.take() {
                        settings = settings.section(SettingSection::new(cur).pages(list));
                    }
                    current_section = Some((heading.to_string(), vec![page]));
                }
            },
            None => {
                if let Some((cur, list)) = current_section.take() {
                    settings = settings.section(SettingSection::new(cur).pages(list));
                }
                settings = settings.page(page);
            }
        }
    }
    if let Some((cur, list)) = current_section {
        settings = settings.section(SettingSection::new(cur).pages(list));
    }
    if let Some(width) = node.sidebar_width.filter(|n| n.is_finite() && *n > 0.0) {
        settings = settings.sidebar_width(px(width));
    }
    if let Some(range) = mapping::sidebar_size_range(node) {
        settings = settings.sidebar_size_range(range);
    }
    if let Some(name) = node.group_variant.as_deref().filter(|s| !s.is_empty()) {
        settings = settings.with_group_variant(mapping::parse_group_variant(Some(name)));
    }
    if let Some(style) = &node.sidebar_style {
        settings = settings.sidebar_style(mapping::apply_styled(div(), style).style());
    }
    if let Some(style) = &node.header_style {
        settings = settings.header_style(mapping::apply_styled(div(), style).style());
    }
    if let Some(index) = node.default_selected_index {
        settings = settings.default_selected_index(gpui_component::setting::SelectIndex {
            page_ix: index,
            group_ix: None,
        });
    }
    settings
}

pub fn parse_sheet_placement(node: &Node) -> Placement {
    mapping::parse_placement(
        node.placement
            .as_deref()
            .or(node.side.as_deref())
            .or(node.orientation.as_deref()),
        Placement::Right,
    )
}

pub fn parse_sidebar_side(node: &Node) -> Side {
    mapping::parse_side(
        node.side.as_deref().or(node.placement.as_deref()),
        Side::Left,
    )
}

pub fn otp_length(node: &Node) -> usize {
    let n = node.count.unwrap_or(0) as usize;
    if n == 0 { 6 } else { n.clamp(1, 12) }
}

pub fn editor_language(node: &Node) -> String {
    node.language
        .clone()
        .or_else(|| node.variant.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "text".into())
}

pub fn number_from_input(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

pub fn apply_number_step(current: f64, increment: bool, node: &Node) -> f64 {
    let step = node.step.unwrap_or(1.0).max(0.0) as f64;
    let min = node.min.map(|n| n as f64).unwrap_or(f64::MIN);
    let max = node.max.map(|n| n as f64).unwrap_or(f64::MAX);
    let next = if increment {
        current + step
    } else {
        current - step
    };
    next.clamp(min.min(max), min.max(max))
}

#[allow(dead_code)]
pub fn sync_input_text(
    state: &Entity<InputState>,
    wanted: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let current = state.read(cx).value().to_string();
    if current != wanted {
        state.update(cx, |input, cx| {
            input.set_value(wanted.to_string(), window, cx);
        });
    }
}

fn axis_label_placement(value: &str) -> gpui_component::plot::AxisLabelPlacement {
    if value == "inside" {
        gpui_component::plot::AxisLabelPlacement::Inside
    } else {
        gpui_component::plot::AxisLabelPlacement::Outside
    }
}
fn format_chart_tick(value: f64, format: &Value) -> String {
    let precision = format
        .get("precision")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(12) as usize;
    let scale = format
        .get("scale")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(1.);
    format!(
        "{}{:.*}{}",
        format.get("prefix").and_then(Value::as_str).unwrap_or(""),
        precision,
        value * scale,
        format.get("suffix").and_then(Value::as_str).unwrap_or("")
    )
}
fn chart_tooltip_title(point: &ChartPoint) -> SharedString {
    point
        .tooltip_title
        .clone()
        .unwrap_or_else(|| point.label.clone())
        .into()
}
fn tooltip_row(value: Option<&Value>, index: usize) -> Option<&str> {
    value
        .and_then(|v| if v.is_array() { v.get(index) } else { Some(v) })
        .and_then(Value::as_str)
}
fn chart_tooltip_value(point: &ChartPoint, index: usize, value: f64) -> SharedString {
    tooltip_row(point.tooltip_value.as_ref(), index)
        .map(str::to_string)
        .unwrap_or_else(|| format_chart_number(value))
        .into()
}
fn chart_tooltip_color(point: &ChartPoint, index: usize, _: f64, fallback: Hsla) -> Hsla {
    tooltip_row(point.tooltip_value_color.as_ref(), index)
        .and_then(parse_hex_color)
        .unwrap_or(fallback)
}
fn chart_tooltip_content(point: &ChartPoint, _: &mut Window, _: &mut App) -> AnyElement {
    point
        .tooltip_content
        .as_ref()
        .map(|n| protocol::Content::Node(n.clone()).into_any_element())
        .unwrap_or_else(|| div().child(chart_tooltip_title(point)).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, EntityId, Point, Size};
    use gpui_component::plot::shape::{BarAlignment, SankeyAlign, SankeyValueScale};
    use serde_json::{Value, json};

    #[test]
    fn iso_dates_round_trip() {
        let d = parse_iso_date("2026-09-02").unwrap();
        assert_eq!(format_iso_date(d), "2026-09-02");
        assert!(parse_iso_date("2026/09/02").is_some());
        assert!(parse_iso_date("nope").is_none());
    }

    #[test]
    fn textarea_submit_on_enter_follows_on_submit() {
        assert!(!textarea_submit_on_enter(None));
        assert!(textarea_submit_on_enter(Some("cb-submit")));
    }

    #[test]
    fn table_align_and_footer_split() {
        assert_eq!(
            table_align(&Item {
                align: Some("end".into()),
                ..Item::default()
            }),
            TableAlign::End
        );
        assert_eq!(
            table_align(&Item {
                align: Some("right".into()),
                ..Item::default()
            }),
            TableAlign::End
        );
        assert_eq!(
            table_align(&Item {
                align: Some("center".into()),
                ..Item::default()
            }),
            TableAlign::Center
        );
        assert_eq!(
            table_align_node(&Node {
                align: Some("end".into()),
                ..Node::default()
            }),
            TableAlign::End
        );
        assert_eq!(
            table_accessibility_label(&Node {
                accessibility_label: Some("Recent invoices".into()),
                ..Node::default()
            }),
            Some("Recent invoices")
        );
        assert_eq!(
            table_accessibility_label(&Node {
                accessibility_label: Some(String::new()),
                ..Node::default()
            }),
            None
        );
        assert_eq!(table_accessibility_label(&Node::default()), None);
        let items = vec![
            Item {
                id: Some("a".into()),
                cells: vec!["A".into()],
                ..Item::default()
            },
            Item {
                id: Some("footer".into()),
                variant: Some("footer".into()),
                cells: vec!["Total".into()],
                ..Item::default()
            },
        ];
        let (body, foot) = split_table_footer(&items);
        assert_eq!(body.len(), 1);
        assert_eq!(
            foot.unwrap().cells,
            vec![crate::protocol::TableCell::text("Total")]
        );
    }

    #[test]
    fn rating_and_stepper_selection() {
        let rating: Node = serde_json::from_value(json!({
            "type": "rating",
            "value": 7,
            "max": 5
        }))
        .unwrap();
        assert_eq!(rating_max(&rating), 5);
        assert_eq!(rating_value(&rating), 5);
        // Kit default max is 5; `.value(8)` before `.max(10)` would clamp to 5.
        let high: Node = serde_json::from_value(json!({
            "type": "rating",
            "value": 8,
            "max": 10
        }))
        .unwrap();
        assert_eq!(rating_max_then_value(&high), (10, 8));
        let steps = vec![
            Item {
                id: Some("cart".into()),
                label: Some("Cart".into()),
                ..Item::default()
            },
            Item {
                id: Some("pay".into()),
                label: Some("Pay".into()),
                ..Item::default()
            },
        ];
        assert_eq!(stepper_selected_index(&steps, Some("pay")), 1);
        assert_eq!(stepper_selected_index(&steps, Some("0")), 0);
        assert_eq!(stepper_selected_index(&steps, None), 0);
    }

    #[test]
    fn pagination_pages_follow_kit_defaults() {
        let omitted: Node = serde_json::from_value(json!({"type": "pagination"})).unwrap();
        assert_eq!(pagination_current_page(&omitted), 1);
        assert_eq!(pagination_total_pages(&omitted), 1);
        assert_eq!(pagination_visible_pages(&omitted), None);
        let node: Node = serde_json::from_value(json!({
            "type": "pagination",
            "value": 4,
            "total": 12,
            "visible-pages": 7,
            "compact": true
        }))
        .unwrap();
        assert_eq!(pagination_current_page(&node), 4);
        assert_eq!(pagination_total_pages(&node), 12);
        assert_eq!(pagination_visible_pages(&node), Some(7));
        assert!(node.compact);
        let zero: Node = serde_json::from_value(json!({
            "type": "pagination",
            "value": 0,
            "total": 0
        }))
        .unwrap();
        assert_eq!(pagination_current_page(&zero), 0);
        assert_eq!(pagination_total_pages(&zero), 0);
    }

    #[test]
    fn progress_circle_and_shimmer_options() {
        let circle: Node = serde_json::from_value(json!({
            "type": "progress-circle",
            "value": 72.5,
            "loading": true,
            "color": "#3366ff",
            "accessibility-label": "Upload"
        }))
        .unwrap();
        assert_eq!(progress_circle_value(&circle), 72.5);
        assert!(circle.loading);
        assert_eq!(circle.accessibility_label.as_deref(), Some("Upload"));
        let over: Node = serde_json::from_value(json!({
            "type": "progress-circle",
            "value": 150
        }))
        .unwrap();
        assert_eq!(progress_circle_value(&over), 150.0);
        let shimmer: Node = serde_json::from_value(json!({
            "type": "shimmer",
            "text": "Thinking…",
            "duration": 0,
            "spread": 0.4,
            "spread-px": 48,
            "reverse": true,
            "once": true,
            "highlight-color": "#ffffff"
        }))
        .unwrap();
        assert_eq!(shimmer_duration_secs(&shimmer), Some(0.0));
        match shimmer_spread(&shimmer) {
            Some(ShimmerSpreadSpec::Absolute(px)) => assert_eq!(px, 48.0),
            other => panic!("expected spread-px to win, got {other:?}"),
        }
        assert!(shimmer.reverse);
        assert!(shimmer.once);
        let relative: Node = serde_json::from_value(json!({
            "type": "shimmer",
            "spread": 0.12
        }))
        .unwrap();
        match shimmer_spread(&relative) {
            Some(ShimmerSpreadSpec::Relative(n)) => assert_eq!(n, 0.12),
            other => panic!("expected relative spread, got {other:?}"),
        }
        let bad: Node = serde_json::from_value(json!({
            "type": "shimmer",
            "duration": -1
        }))
        .unwrap();
        assert_eq!(shimmer_duration_secs(&bad), None);
    }

    #[test]
    fn hover_card_delays_and_avatar_group_limit() {
        assert_eq!(hover_card_delay_secs(None), None);
        assert_eq!(hover_card_delay_secs(Some(0.0)), Some(0.0));
        assert_eq!(hover_card_delay_secs(Some(0.2)), Some(0.2));
        assert_eq!(hover_card_delay_secs(Some(-1.0)), None);
        let avatar: Node = serde_json::from_value(json!({
            "type": "avatar",
            "text": "Ada",
            "src": "https://example.com/ada.png",
            "icon": "building-2"
        }))
        .unwrap();
        assert_eq!(avatar_src(&avatar), Some("https://example.com/ada.png"));
        let empty_src: Node = serde_json::from_value(json!({
            "type": "avatar",
            "src": ""
        }))
        .unwrap();
        assert_eq!(avatar_src(&empty_src), None);
        let group: Node = serde_json::from_value(json!({
            "type": "avatar-group",
            "limit": 5,
            "ellipsis": true
        }))
        .unwrap();
        assert_eq!(avatar_group_limit(&group), Some(5));
        assert!(group.ellipsis);
        let omitted: Node = serde_json::from_value(json!({"type": "avatar-group"})).unwrap();
        assert_eq!(avatar_group_limit(&omitted), None);
        assert!(!omitted.ellipsis);
        let zero: Node = serde_json::from_value(json!({
            "type": "avatar-group",
            "limit": 0
        }))
        .unwrap();
        assert_eq!(avatar_group_limit(&zero), Some(0));
    }

    #[test]
    fn combobox_payload_single_and_multiple() {
        let values = [SharedString::from("clj"), SharedString::from("rs")];
        assert_eq!(combobox_payload(false, &values), json!("clj"));
        assert_eq!(combobox_payload(false, &[]), Value::Null);
        assert_eq!(combobox_payload(true, &values), json!(["clj", "rs"]));
    }

    #[test]
    fn combobox_unrelated_rerender_skips_set_selected_values() {
        let sel = [SharedString::from("clj")];
        let items = vec![Item {
            id: Some("clj".into()),
            label: Some("Clojure".into()),
            ..Item::default()
        }];
        let fp = combobox_fingerprint(&items);
        let sync = combobox_slot_sync(fp, fp, &sel, &sel);
        assert!(!sync.set_items);
        assert!(
            !sync.set_selected,
            "set_selected_values clears Kit's search query"
        );
        let renamed = vec![Item {
            id: Some("clj".into()),
            label: Some("Clojure lang".into()),
            ..Item::default()
        }];
        let items_changed = combobox_slot_sync(fp, combobox_fingerprint(&renamed), &sel, &sel);
        assert!(items_changed.set_items);
        assert!(
            items_changed.set_selected,
            "set_items does not rebuild Kit's cloned selection; renamed/removed options need set_selected_values"
        );
        let dropped = vec![Item {
            id: Some("rs".into()),
            label: Some("Rust".into()),
            ..Item::default()
        }];
        let removed = combobox_slot_sync(fp, combobox_fingerprint(&dropped), &sel, &sel);
        assert!(removed.set_items);
        assert!(removed.set_selected);
        let next = [SharedString::from("rs")];
        let sel_only = combobox_slot_sync(fp, fp, &sel, &next);
        assert!(!sel_only.set_items);
        assert!(sel_only.set_selected);
        let echo = combobox_slot_sync(fp, fp, &next, &next);
        assert!(
            !echo.set_selected,
            "native Change cache matching a Clojure echo must not clear the query"
        );
    }

    #[test]
    fn combobox_fingerprint_includes_group_children() {
        let grouped = vec![select_group(
            "Lisp",
            vec![select_item("clj", "Clojure"), select_item("rs", "Rust")],
        )];
        let renamed_child = vec![select_group(
            "Lisp",
            vec![
                select_item("clj", "Clojure lang"),
                select_item("rs", "Rust"),
            ],
        )];
        assert_ne!(
            combobox_fingerprint(&grouped),
            combobox_fingerprint(&renamed_child)
        );
        assert_eq!(combobox_fingerprint(&grouped), select_fingerprint(&grouped));
    }

    #[test]
    fn combobox_grouped_live_sync_rebuilds_on_collection_change() {
        let sel = [SharedString::from("clj")];
        let grouped = vec![select_group("Lisp", vec![select_item("clj", "Clojure")])];
        let fp = combobox_fingerprint(&grouped);
        assert_eq!(
            combobox_live_sync(fp, fp, &sel, &sel),
            ComboboxLiveSync::Leave
        );
        let next = [SharedString::from("rs")];
        assert_eq!(
            combobox_live_sync(fp, fp, &sel, &next),
            ComboboxLiveSync::SetValues
        );
        let renamed = vec![select_group(
            "Lisp",
            vec![select_item("clj", "Clojure lang")],
        )];
        assert_eq!(
            combobox_live_sync(fp, combobox_fingerprint(&renamed), &sel, &sel),
            ComboboxLiveSync::Rebuild
        );
    }

    #[test]
    fn combobox_query_is_programmatic_and_omitted_leaves_native() {
        // None = release control. Some("clj") = set. Some("") = clear.
        assert!(!should_set_combobox_query("clj", None));
        assert!(!should_set_combobox_query("clj", Some("clj")));
        assert!(should_set_combobox_query("clj", Some("rs")));
        assert!(
            should_set_combobox_query("clj", Some("")),
            "empty string clears a native or controlled query"
        );
        assert!(should_set_combobox_query("", Some("clj")));
        assert!(
            !should_set_combobox_query("", Some("")),
            "empty controlled query is a no-op when native is already empty"
        );
    }

    fn select_item(id: &str, label: &str) -> Item {
        Item {
            id: Some(id.into()),
            label: Some(label.into()),
            ..Item::default()
        }
    }

    fn select_group(title: &str, items: Vec<Item>) -> Item {
        Item {
            label: Some(title.into()),
            items,
            ..Item::default()
        }
    }

    #[test]
    fn select_index_uses_section_and_row_for_groups() {
        let flat = vec![select_item("clj", "Clojure"), select_item("rs", "Rust")];
        assert!(!select_is_grouped(&flat));
        let a = select_index(&flat, Some("clj")).unwrap();
        let b = select_index(&flat, Some("rs")).unwrap();
        assert_eq!(a.section, 0);
        assert_eq!(a.row, 0);
        assert_eq!(b.row, 1);
        assert!(select_index(&flat, None).is_none());
        assert!(select_index(&flat, Some("go")).is_none());

        let grouped = vec![
            select_group(
                "Lisp",
                vec![
                    select_item("clj", "Clojure"),
                    select_item("cljs", "ClojureScript"),
                ],
            ),
            select_group(
                "Systems",
                vec![select_item("rs", "Rust"), select_item("go", "Go")],
            ),
        ];
        assert!(select_is_grouped(&grouped));
        let clj = select_index(&grouped, Some("clj")).unwrap();
        assert_eq!(clj.section, 0);
        assert_eq!(clj.row, 0);
        let rs = select_index(&grouped, Some("rs")).unwrap();
        assert_eq!(rs.section, 1);
        assert_eq!(rs.row, 0);
        let go = select_index(&grouped, Some("go")).unwrap();
        assert_eq!(go.section, 1);
        assert_eq!(go.row, 1);
        assert!(select_index(&grouped, Some("python")).is_none());
    }

    #[test]
    fn select_mixed_leaves_share_an_untitled_section() {
        let mixed = vec![
            select_item("plain", "Plain"),
            select_group("A", vec![select_item("apple", "Apple")]),
            select_item("tail", "Tail"),
        ];
        let sections = select_sections(&mixed);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].title, "");
        assert_eq!(sections[0].items[0].id, "plain");
        assert_eq!(sections[1].title, "A");
        assert_eq!(sections[2].title, "");
        assert_eq!(sections[2].items[0].id, "tail");
        let tail = select_index(&mixed, Some("tail")).unwrap();
        assert_eq!(tail.section, 2);
        assert_eq!(tail.row, 0);
    }

    #[test]
    fn select_group_search_filters_titles_not_ids() {
        let sections = select_sections(&[select_group(
            "Lisp",
            vec![select_item("clj", "Clojure"), select_item("rs", "Rust")],
        )]);
        assert_eq!(
            select_group_search_ids(&sections, "clo"),
            vec!["clj".to_string()]
        );
        assert!(
            select_group_search_ids(&sections, "clj").is_empty(),
            "filter is on title, not id"
        );
        assert_eq!(
            select_group_search_ids(&sections, "isp"),
            Vec::<String>::new(),
            "a group-title hit with no matching row keeps an empty section"
        );
        assert_eq!(
            select_group_search_ids(&sections, "ust"),
            vec!["rs".to_string()]
        );
    }

    #[test]
    fn select_unrelated_rerender_skips_set_items() {
        let items = vec![select_group("Lisp", vec![select_item("clj", "Clojure")])];
        let fp = select_fingerprint(&items);
        let sync = select_slot_sync(fp, fp, Some("clj"), Some("clj"));
        assert!(!sync.set_items);
        assert!(!sync.set_selected);
        assert_eq!(
            select_live_sync(fp, fp, Some("clj"), Some("clj")),
            SelectLiveSync::Leave,
            "native Confirm cache matching a Clojure echo must not clear the query"
        );
        let renamed = vec![select_group(
            "Lisp",
            vec![Item {
                id: Some("clj".into()),
                label: Some("Clojure lang".into()),
                ..Item::default()
            }],
        )];
        let items_changed =
            select_slot_sync(fp, select_fingerprint(&renamed), Some("clj"), Some("clj"));
        assert!(items_changed.set_items);
        assert!(items_changed.set_selected);
        assert_eq!(
            select_live_sync(fp, select_fingerprint(&renamed), Some("clj"), Some("clj")),
            SelectLiveSync::Rebuild,
            "a real collection change must rebuild so query text and matched_items agree"
        );
        let sel_only = select_slot_sync(fp, fp, Some("clj"), Some("rs"));
        assert!(!sel_only.set_items);
        assert!(sel_only.set_selected);
        assert_eq!(
            select_live_sync(fp, fp, Some("clj"), Some("rs")),
            SelectLiveSync::SetValue
        );
        assert_eq!(
            select_live_sync(fp, fp, Some("clj"), None),
            SelectLiveSync::SetValue,
            "clearing uses set_selected_index(None), not a full-list path"
        );
        let display = vec![select_group(
            "Lisp",
            vec![Item {
                id: Some("clj".into()),
                label: Some("Clojure".into()),
                display: Some("Clojure (clj)".into()),
                ..Item::default()
            }],
        )];
        assert_ne!(fp, select_fingerprint(&display));
    }

    #[test]
    fn select_full_list_index_differs_from_filtered_matched_items() {
        let flat = vec![
            select_item("clj", "Clojure"),
            select_item("rs", "Rust"),
            select_item("go", "Go"),
        ];
        let full = select_index(&flat, Some("go")).unwrap();
        assert_eq!(full.section, 0);
        assert_eq!(full.row, 2, "full-list Go is row 2");
        let q = "go";
        let filtered_row = flat
            .iter()
            .filter(|item| item.label_or_id().to_lowercase().contains(q))
            .position(|item| item.id_or_label() == "go");
        assert_eq!(filtered_row, Some(0));
        assert_ne!(
            full.row, 0,
            "feeding select_index into a filtered SearchableVec would miss Go"
        );
        let fp = select_fingerprint(&flat);
        assert_eq!(
            select_live_sync(fp, fp, Some("clj"), Some("go")),
            SelectLiveSync::SetValue,
            "controlled sync must look up by value, not this IndexPath"
        );

        let grouped = vec![
            select_group(
                "Lisp",
                vec![
                    select_item("clj", "Clojure"),
                    select_item("cljs", "ClojureScript"),
                ],
            ),
            select_group(
                "Systems",
                vec![select_item("rs", "Rust"), select_item("go", "Go")],
            ),
        ];
        let full_go = select_index(&grouped, Some("go")).unwrap();
        assert_eq!(full_go.section, 1);
        assert_eq!(full_go.row, 1);
        let sections = select_sections(&grouped);
        assert_eq!(
            select_group_matched_index(&sections, "go", "go"),
            Some((0, 0)),
            "filtered Systems/Go is section 0 row 0"
        );
        assert_ne!((full_go.section, full_go.row), (0, 0));
        let gfp = select_fingerprint(&grouped);
        assert_eq!(
            select_live_sync(gfp, gfp, Some("clj"), Some("go")),
            SelectLiveSync::SetValue
        );
    }

    #[test]
    fn date_value_range_and_single() {
        let single = date_from_value(&Some(json!("2026-09-02")), false);
        assert!(matches!(single, Date::Single(Some(_))));
        let range = date_from_value(&Some(json!(["2026-01-01", "2026-01-31"])), true);
        assert!(matches!(range, Date::Range(Some(_), Some(_))));
        let json = date_to_value(range);
        assert_eq!(json, json!(["2026-01-01", "2026-01-31"]));
    }

    #[test]
    fn chart_points_from_items() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "items": [
                {"id": "a", "label": "A", "value": 1},
                {"id": "b", "label": "B", "value": 2.5}
            ]
        }))
        .unwrap();
        assert_eq!(
            chart_points(&node)
                .iter()
                .map(|p| (p.label.clone(), p.series_y()))
                .collect::<Vec<_>>(),
            vec![("A".into(), Some(1.0)), ("B".into(), Some(2.5))]
        );
    }

    #[test]
    fn bar_alignment_left_is_horizontal() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "bar",
            "alignment": "left"
        }))
        .unwrap();
        assert_eq!(bar_alignment(&node), BarAlignment::Left);
        assert!(bar_alignment(&node).is_horizontal());
        let omitted: Node =
            serde_json::from_value(json!({"type": "chart", "variant": "bar"})).unwrap();
        assert_eq!(bar_alignment(&omitted), BarAlignment::Bottom);
        assert!(!bar_alignment(&omitted).is_horizontal());
        let top: Node = serde_json::from_value(json!({
            "type": "chart",
            "alignment": "top"
        }))
        .unwrap();
        assert_eq!(bar_alignment(&top), BarAlignment::Top);
    }

    #[test]
    fn chart_kind_covers_kit_names() {
        let kind = |variant: &str| {
            let node: Node =
                serde_json::from_value(json!({"type": "chart", "variant": variant})).unwrap();
            chart_kind(&node)
        };
        assert_eq!(kind("bar"), "bar");
        assert_eq!(kind("radar"), "radar");
        assert_eq!(kind("candlestick"), "candlestick");
        assert_eq!(kind("sankey"), "sankey");
        assert_eq!(kind("line"), "line");
        let omitted: Node = serde_json::from_value(json!({"type": "chart"})).unwrap();
        assert_eq!(chart_kind(&omitted), "line");
    }

    #[test]
    fn radar_values_from_array_or_value() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "radar",
            "items": [
                {"label": "Speed", "values": [80, 60]},
                {"label": "Range", "value": [10, 20]},
                {"label": "Solo", "value": 5}
            ]
        }))
        .unwrap();
        let points = chart_points(&node);
        assert_eq!(points[0].values, vec![80.0, 60.0]);
        assert_eq!(points[1].values, vec![10.0, 20.0]);
        assert_eq!(points[2].series_y(), Some(5.0));
        assert!(points[2].values.is_empty());
    }

    #[test]
    fn candlestick_point_needs_ohlc() {
        let item: Item = serde_json::from_value(json!({
            "label": "Mon", "open": 100, "high": 110, "low": 95, "close": 105
        }))
        .unwrap();
        let p = ChartPoint::from_item(&item);
        assert!(p.has_ohlc());
        assert_eq!(p.open, Some(100.0));
        let skip: Item = serde_json::from_value(json!({"label": "Mon", "value": 10})).unwrap();
        assert!(!ChartPoint::from_item(&skip).has_ohlc());
    }

    #[test]
    fn sankey_links_resolve_ids() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "sankey",
            "items": [
                {"id": "rev", "label": "Revenue"},
                {"id": "cost", "label": "Cost"}
            ],
            "links": [
                {"source": "rev", "target": "cost", "value": 55},
                {"source": "missing", "target": "cost", "value": 1}
            ]
        }))
        .unwrap();
        let nodes = sankey_nodes(&node);
        let links = sankey_links(&nodes, &node.links);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].source, 0);
        assert_eq!(links[0].target, 1);
        assert_eq!(links[0].value, 55.0);
        assert_eq!(sankey_align(&node), None);
        let aligned: Node = serde_json::from_value(json!({
            "type": "chart",
            "node-align": "left",
            "value-scale": "sqrt"
        }))
        .unwrap();
        assert_eq!(sankey_align(&aligned), Some(SankeyAlign::Left));
        assert_eq!(sankey_value_scale(&aligned), Some(SankeyValueScale::Sqrt));
    }

    #[test]
    fn chart_interactive_is_opt_in() {
        let omitted: Node = serde_json::from_value(json!({"type": "chart"})).unwrap();
        assert!(
            !chart_interactive(&omitted),
            "Kit default is id: None; hover tooltip stays non-interactive"
        );
        let off: Node =
            serde_json::from_value(json!({"type": "chart", "interactive": false})).unwrap();
        assert!(!chart_interactive(&off));
        let on: Node =
            serde_json::from_value(json!({"type": "chart", "interactive": true})).unwrap();
        assert!(chart_interactive(&on));
    }

    #[test]
    fn pie_slice_color_kind_preserves_kit_default() {
        assert_eq!(pie_slice_color_kind(None), ChartColorKind::KitDefault);
        assert_eq!(
            pie_slice_color_kind(Some("not-a-color")),
            ChartColorKind::KitDefault
        );
        assert_eq!(
            pie_slice_color_kind(Some("#ff0000")),
            ChartColorKind::Custom("#ff0000".into())
        );
        let none: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "pie",
            "items": [
                {"label": "A", "value": 2},
                {"label": "B", "value": 5}
            ]
        }))
        .unwrap();
        assert!(!pie_installs_color_fn(&chart_points(&none)));
        let mixed: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "pie",
            "items": [
                {"label": "A", "value": 2, "color": "#3366ff"},
                {"label": "B", "value": 5}
            ]
        }))
        .unwrap();
        let points = chart_points(&mixed);
        assert!(pie_installs_color_fn(&points));
        assert_eq!(
            pie_slice_color_kind(points[1].color.as_deref()),
            ChartColorKind::KitDefault
        );
    }

    #[test]
    fn area_partial_series_stroke_keeps_kit_default() {
        assert_eq!(area_series_stroke_kind(None), ChartColorKind::KitDefault);
        assert_eq!(
            area_series_stroke_kind(Some("#ff0000")),
            ChartColorKind::Custom("#ff0000".into())
        );
        let kinds = [
            area_series_stroke_kind(Some("#ff0000")),
            area_series_stroke_kind(None),
        ];
        assert_eq!(last_custom_color_index(&kinds), Some(0));
        let later = [
            area_series_stroke_kind(None),
            area_series_stroke_kind(Some("#ff0000")),
        ];
        assert_eq!(last_custom_color_index(&later), Some(1));
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "area",
            "series": [
                {"stroke": "#ff0000"},
                {}
            ]
        }))
        .unwrap();
        let meta = chart_series_meta(&node);
        assert_eq!(meta[0].stroke.as_deref(), Some("#ff0000"));
        assert_eq!(meta[1].stroke, None);
        let kinds: Vec<_> = (0..2)
            .map(|i| area_series_stroke_kind(area_stroke_hex(&meta, i, &node)))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ChartColorKind::Custom("#ff0000".into()),
                ChartColorKind::KitDefault
            ]
        );
        assert_eq!(last_custom_color_index(&kinds), Some(0));
    }

    #[test]
    fn hex_colors_parse() {
        assert!(parse_hex_color("#3366ff").is_some());
        assert!(parse_hex_color("not-a-color").is_none());
    }

    #[test]
    fn number_step_clamps() {
        let node: Node = serde_json::from_value(json!({
            "type": "number-input",
            "min": 0,
            "max": 10,
            "step": 3
        }))
        .unwrap();
        assert_eq!(apply_number_step(9.0, true, &node), 10.0);
        assert_eq!(apply_number_step(1.0, false, &node), 0.0);
    }

    #[test]
    fn otp_length_defaults_and_clamps() {
        let omitted: Node = serde_json::from_value(json!({"type": "otp-input"})).unwrap();
        let long: Node = serde_json::from_value(json!({"type": "otp-input", "count": 99})).unwrap();
        assert_eq!(otp_length(&omitted), 6);
        assert_eq!(otp_length(&long), 12);
    }

    #[test]
    fn dock_side_from_item() {
        let left: Item = serde_json::from_value(json!({"id": "files", "side": "left"})).unwrap();
        let center: Item = serde_json::from_value(json!({"id": "main"})).unwrap();
        let bottom: Item = serde_json::from_value(json!({"id": "log", "side": "bottom"})).unwrap();
        assert_eq!(dock_side(&left), "left");
        assert_eq!(dock_side(&center), "center");
        assert_eq!(dock_side(&bottom), "bottom");
    }

    #[test]
    fn virtual_list_omitted_orientation_is_vertical() {
        let node: Node = serde_json::from_value(json!({
            "type": "virtual-list",
            "items": [{"id": "a", "label": "A"}]
        }))
        .unwrap();
        let (tx, _rx) = mpsc::channel();
        let view = VirtualListView::from_node(&node, tx);
        assert_eq!(view.axis, Axis::Vertical);

        let horiz: Node = serde_json::from_value(json!({
            "type": "virtual-list",
            "orientation": "horizontal",
            "items": [{"id": "a", "label": "A"}]
        }))
        .unwrap();
        let (tx, _rx) = mpsc::channel();
        let view = VirtualListView::from_node(&horiz, tx);
        assert_eq!(view.axis, Axis::Horizontal);
    }

    #[test]
    fn virtual_list_sync_preserves_scroll_handle() {
        let first: Node = serde_json::from_value(json!({
            "type": "virtual-list",
            "items": [{"id": "a", "label": "A"}]
        }))
        .unwrap();
        let updated: Node = serde_json::from_value(json!({
            "type": "virtual-list",
            "items": [{"id": "a", "label": "Updated"}, {"id": "b", "label": "B"}],
            "value": "b"
        }))
        .unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut view = VirtualListView::from_node(&first, tx.clone());
        let original_handle = view.scroll_handle.clone();
        original_handle.set_offset(gpui::point(px(-7.0), px(-31.0)));

        view.sync_from_node(&updated, tx);

        assert_eq!(
            view.scroll_handle.offset(),
            gpui::point(px(-7.0), px(-31.0))
        );
        view.scroll_handle
            .set_offset(gpui::point(px(-9.0), px(-42.0)));
        assert_eq!(original_handle.offset(), gpui::point(px(-9.0), px(-42.0)));
        assert_eq!(view.selected.as_deref(), Some("b"));
        assert_eq!(view.items.len(), 2);
    }

    #[test]
    fn color_sync_clear_set_and_replace() {
        let blue = parse_hex_color("#3366ff").unwrap();
        let pink = parse_hex_color("#ff00aa").unwrap();
        assert_eq!(color_sync(Some(blue), Some(blue)), ColorSync::Keep);
        assert_eq!(color_sync(Some(pink), Some(blue)), ColorSync::Set);
        assert_eq!(color_sync(Some(blue), None), ColorSync::Set);
        assert_eq!(color_sync(None, Some(blue)), ColorSync::RecreateClear);
        assert_eq!(color_sync(None, None), ColorSync::Keep);
        assert_eq!(color_event_payload(None), json!(null));
        assert_eq!(
            color_event_payload(Some(blue)),
            json!(format_hex_color(blue))
        );
        let empty: Node =
            serde_json::from_value(json!({"type": "color-picker", "value": null})).unwrap();
        assert_eq!(color_from_node(&empty), None);
        let set: Node =
            serde_json::from_value(json!({"type": "color-picker", "value": "#ff00aa"})).unwrap();
        assert_eq!(
            color_from_node(&set).map(format_hex_color),
            Some(format_hex_color(pink))
        );
    }

    #[test]
    fn number_then_text_payload_is_string() {
        assert_eq!(input_change_payload(true, "4"), Some(json!(4.0)));
        assert_eq!(input_change_payload(true, "abc"), None);
        assert_eq!(input_change_payload(false, "abc"), Some(json!("abc")));
        assert_eq!(input_change_payload(false, "4"), Some(json!("4")));
    }

    #[test]
    fn chart_viewport_uses_node_then_defaults() {
        let def: Node = serde_json::from_value(json!({"type": "chart"})).unwrap();
        assert_eq!(chart_viewport(&def), (320.0, 180.0));
        let sized: Node = serde_json::from_value(json!({
            "type": "chart",
            "width": 400.0,
            "height": 90.0
        }))
        .unwrap();
        assert_eq!(chart_viewport(&sized), (400.0, 90.0));
        let square: Node = serde_json::from_value(json!({"type": "chart", "size": 120.0})).unwrap();
        assert_eq!(chart_viewport(&square), (120.0, 120.0));
        let flex: Node = serde_json::from_value(json!({"type": "chart", "flex": 1.0})).unwrap();
        assert_eq!(
            chart_viewport(&flex),
            (320.0, 180.0),
            "flex is owned by the outer wrapper; explicit viewport defaults remain stable"
        );
        let hbar: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "bar",
            "alignment": "left",
            "items": [
                {"label": "a", "value": 1},
                {"label": "b", "value": 2},
                {"label": "c", "value": 3},
                {"label": "d", "value": 4},
                {"label": "e", "value": 5},
                {"label": "f", "value": 6},
                {"label": "g", "value": 7},
                {"label": "h", "value": 8}
            ]
        }))
        .unwrap();
        assert_eq!(chart_viewport(&hbar), (320.0, 8.0 * 28.0 + 40.0));
    }

    #[test]
    fn chart_tick_margin_clamps_zero() {
        let omitted: Node = serde_json::from_value(json!({"type": "chart"})).unwrap();
        assert_eq!(chart_tick_margin(&omitted), 1);
        let zero: Node =
            serde_json::from_value(json!({"type": "chart", "tick-margin": 0})).unwrap();
        assert_eq!(chart_tick_margin(&zero), 1);
        let two: Node = serde_json::from_value(json!({"type": "chart", "tick-margin": 2})).unwrap();
        assert_eq!(chart_tick_margin(&two), 2);
    }

    #[test]
    fn sankey_partial_node_color_keeps_palette_index() {
        assert_eq!(
            sankey_node_color_kind(2, Some("#3366ff")),
            SankeyNodeColorKind::Custom("#3366ff".into())
        );
        assert_eq!(
            sankey_node_color_kind(0, None),
            SankeyNodeColorKind::Palette(0)
        );
        assert_eq!(
            sankey_node_color_kind(1, Some("not-a-color")),
            SankeyNodeColorKind::Palette(1)
        );
        assert_eq!(
            sankey_node_color_kind(4, None),
            SankeyNodeColorKind::Palette(4)
        );
        assert_eq!(
            sankey_node_color_kind(5, None),
            SankeyNodeColorKind::Palette(0)
        );
        assert_eq!(chart_series_token(0), "chart_1");
        assert_eq!(chart_series_token(4), "chart_5");
        assert_ne!(chart_series_token(0), chart_series_token(1));
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "sankey",
            "items": [
                {"id": "a", "label": "A"},
                {"id": "b", "label": "B"},
                {"id": "c", "label": "C", "color": "#ff00aa"},
                {"id": "d", "label": "D"},
                {"id": "e", "label": "E"}
            ]
        }))
        .unwrap();
        let kinds: Vec<_> = sankey_nodes(&node)
            .iter()
            .map(|n| sankey_node_color_kind(n.index, n.color.as_deref()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                SankeyNodeColorKind::Palette(0),
                SankeyNodeColorKind::Palette(1),
                SankeyNodeColorKind::Custom("#ff00aa".into()),
                SankeyNodeColorKind::Palette(3),
                SankeyNodeColorKind::Palette(4),
            ]
        );
    }

    #[test]
    fn chart_fill_gradient_and_corner_radii_parse() {
        let per_bar: Node = serde_json::from_value(json!({
            "type": "chart",
            "fill-gradient": true
        }))
        .unwrap();
        assert_eq!(
            chart_fill_gradient(&per_bar),
            Some(ChartFillGradient::PerBar)
        );
        let chart: Node = serde_json::from_value(json!({
            "type": "chart",
            "fill-gradient": true,
            "fill-gradient-mode": "chart"
        }))
        .unwrap();
        assert_eq!(chart_fill_gradient(&chart), Some(ChartFillGradient::Chart));
        let named: Node = serde_json::from_value(json!({
            "type": "chart",
            "fill-gradient": "chart"
        }))
        .unwrap();
        assert_eq!(chart_fill_gradient(&named), Some(ChartFillGradient::Chart));
        let stops: Node = serde_json::from_value(json!({
            "type": "chart",
            "fill-gradient": [
                {"color": "#111111", "at": -1.0},
                {"color": "#ffffff", "at": 1}
            ]
        }))
        .unwrap();
        assert_eq!(
            chart_fill_gradient(&stops),
            Some(ChartFillGradient::Stops {
                start: "#111111".into(),
                start_at: -1.0,
                end: "#ffffff".into(),
                end_at: 1.0,
            })
        );
        let uniform: Node = serde_json::from_value(json!({
            "type": "chart",
            "corner-radii": 4
        }))
        .unwrap();
        let corners = chart_corner_radii(&uniform).unwrap();
        assert_eq!(corners.top_left, px(4.0));
        assert_eq!(corners.bottom_right, px(4.0));
        let mapped: Node = serde_json::from_value(json!({
            "type": "chart",
            "corner-radii": {
                "top-left": 1,
                "top-right": 2,
                "bottom-right": 3,
                "bottom-left": 4
            }
        }))
        .unwrap();
        let corners = chart_corner_radii(&mapped).unwrap();
        assert_eq!(corners.top_left, px(1.0));
        assert_eq!(corners.top_right, px(2.0));
        assert_eq!(corners.bottom_right, px(3.0));
        assert_eq!(corners.bottom_left, px(4.0));
        let via_radius: Node = serde_json::from_value(json!({
            "type": "chart",
            "corner-radius": 6
        }))
        .unwrap();
        assert_eq!(chart_corner_radii(&via_radius).unwrap().top_left, px(6.0));
    }

    #[test]
    fn parse_chart_bar_fill_solid_and_linear() {
        assert_eq!(
            parse_chart_bar_fill(Some(&json!("#3366ff"))),
            Some(ChartBarFill::Solid("#3366ff".into()))
        );
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({"color": "#ff0000"}))),
            Some(ChartBarFill::Solid("#ff0000".into()))
        );
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({
                "stops": [
                    {"color": "#111111", "at": 0},
                    {"color": "#ffffff", "at": 1}
                ]
            }))),
            Some(ChartBarFill::Linear {
                start: "#111111".into(),
                start_at: 0.0,
                end: "#ffffff".into(),
                end_at: 1.0,
                space: ChartFillSpace::Bar,
                angle: None,
            })
        );
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({
                "stops": [
                    {"color": "#111111", "at": 0.25},
                    {"color": "#ffffff", "at": 0.75}
                ],
                "space": "chart",
                "angle": 45
            }))),
            Some(ChartBarFill::Linear {
                start: "#111111".into(),
                start_at: 0.25,
                end: "#ffffff".into(),
                end_at: 0.75,
                space: ChartFillSpace::Chart,
                angle: None,
            }),
            "chart-space drops explicit :angle"
        );
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({
                "stops": [
                    {"color": "#111111", "at": 0},
                    {"color": "#ffffff", "at": 1}
                ],
                "space": "bar",
                "angle": 45
            }))),
            Some(ChartBarFill::Linear {
                start: "#111111".into(),
                start_at: 0.0,
                end: "#ffffff".into(),
                end_at: 1.0,
                space: ChartFillSpace::Bar,
                angle: Some(45.0),
            })
        );
        assert_eq!(parse_chart_bar_fill(Some(&json!(""))), None);
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({"stops": [{"color": "#111111", "at": 0}]}))),
            None
        );
        assert_eq!(
            parse_chart_bar_fill(Some(&json!({
                "stops": [
                    {"color": "#111111", "at": 0},
                    {"color": "#888888", "at": 0.5},
                    {"color": "#ffffff", "at": 1}
                ]
            }))),
            None,
            "linear_gradient is two stops; extra entries are rejected"
        );
    }

    #[test]
    fn chart_space_stop_on_bar_maps_pixel_axis() {
        let chart = Bounds {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 100.0,
                height: 100.0,
            },
        };
        let full = Bounds {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 100.0,
                height: 100.0,
            },
        };
        assert_eq!(
            chart_space_stop_on_bar(0.0, full, chart, BarAlignment::Bottom),
            0.0
        );
        assert_eq!(
            chart_space_stop_on_bar(1.0, full, chart, BarAlignment::Bottom),
            1.0
        );
        // Bottom unflipped axis: chart 0 at y=100, 1 at y=0. Bar y=40..80 →
        // gradient 0 at y=80, 1 at y=40 (frame edges, not data base/tip).
        let bar = Bounds {
            origin: Point { x: 10.0, y: 40.0 },
            size: Size {
                width: 20.0,
                height: 40.0,
            },
        };
        let t0 = chart_space_stop_on_bar(0.0, bar, chart, BarAlignment::Bottom);
        let t1 = chart_space_stop_on_bar(1.0, bar, chart, BarAlignment::Bottom);
        let mid = chart_space_stop_on_bar(0.5, bar, chart, BarAlignment::Bottom);
        assert!((t0 - (-0.5)).abs() < 1e-5, "{t0}");
        assert!((t1 - 2.0).abs() < 1e-5, "{t1}");
        assert!((mid - 0.75).abs() < 1e-5, "{mid}");
        let left = chart_space_stop_on_bar(0.0, full, chart, BarAlignment::Left);
        let left_tip = chart_space_stop_on_bar(1.0, full, chart, BarAlignment::Left);
        assert_eq!(left, 0.0);
        assert_eq!(left_tip, 1.0);
    }

    #[test]
    fn bar_value_axis_ends_follow_growth_from_zero() {
        let bar = Bounds {
            origin: Point { x: 10.0, y: 40.0 },
            size: Size {
                width: 20.0,
                height: 40.0,
            },
        };
        let (base, tip) = bar_value_axis_ends(bar, BarAlignment::Bottom, 5.0);
        assert_eq!(base, 80.0, "positive Bottom: zero/base at frame bottom");
        assert_eq!(tip, 40.0, "positive Bottom: tip at upper edge");
        let (base, tip) = bar_value_axis_ends(bar, BarAlignment::Bottom, -5.0);
        assert_eq!(base, 40.0, "negative Bottom: zero/base at frame top");
        assert_eq!(tip, 80.0, "negative Bottom: tip at lower edge");
        let (base, tip) = bar_value_axis_ends(bar, BarAlignment::Left, 5.0);
        assert_eq!(base, 10.0, "positive Left: zero/base at left");
        assert_eq!(tip, 30.0, "positive Left: tip to the right");
        let (base, tip) = bar_value_axis_ends(bar, BarAlignment::Left, -5.0);
        assert_eq!(base, 30.0, "negative Left: zero/base at right of the frame");
        assert_eq!(tip, 10.0, "negative Left: tip to the left");
    }

    #[test]
    fn bar_space_fill_angle_flips_for_negative_values() {
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Bottom, 5.0, None),
            0.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Bottom, 0.0, None),
            0.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Bottom, -5.0, None),
            180.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Left, 5.0, None),
            90.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Left, -5.0, None),
            270.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Top, -5.0, None),
            0.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Chart, BarAlignment::Bottom, -5.0, None),
            0.0,
            "chart-space keeps the alignment angle so the pixel gradient is global"
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Chart, BarAlignment::Bottom, 5.0, Some(45.0)),
            0.0,
            "chart-space ignores explicit :angle"
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Chart, BarAlignment::Left, -5.0, Some(45.0)),
            90.0
        );
        assert_eq!(
            chart_bar_fill_angle(ChartFillSpace::Bar, BarAlignment::Bottom, -5.0, Some(45.0)),
            45.0,
            "bar-space explicit :angle is not flipped"
        );
    }

    #[test]
    fn bar_label_prefers_display_over_formatted_value() {
        let custom = ChartPoint::from_item(&Item {
            id: Some("a".into()),
            label: Some("A".into()),
            value: Some(json!(3.5)),
            display: Some("3 units".into()),
            ..Item::default()
        });
        assert_eq!(custom.bar_label(), "3 units");
        let numeric = ChartPoint::from_item(&Item {
            id: Some("b".into()),
            label: Some("B".into()),
            value: Some(json!(4.0)),
            display: Some("  ".into()),
            ..Item::default()
        });
        assert_eq!(numeric.bar_label(), "4");
        let omitted = ChartPoint::from_item(&Item {
            id: Some("c".into()),
            label: Some("C".into()),
            value: Some(json!(2.5)),
            ..Item::default()
        });
        assert_eq!(omitted.bar_label(), "2.5");
    }

    #[test]
    fn chart_points_copy_bar_fill_and_display() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "bar",
            "labels": true,
            "fill": "#112233",
            "items": [
                {
                    "id": "a",
                    "label": "A",
                    "value": 3,
                    "display": "3u",
                    "fill": {
                        "stops": [
                            {"color": "#3366ff", "at": 0},
                            {"color": "#88aaff", "at": 1}
                        ],
                        "space": "bar"
                    }
                }
            ]
        }))
        .unwrap();
        assert_eq!(node.fill.as_ref().and_then(Value::as_str), Some("#112233"));
        let points = chart_points(&node);
        assert_eq!(points[0].display.as_deref(), Some("3u"));
        assert_eq!(points[0].bar_label(), "3u");
        assert_eq!(
            parse_chart_bar_fill(points[0].fill.as_ref()),
            Some(ChartBarFill::Linear {
                start: "#3366ff".into(),
                start_at: 0.0,
                end: "#88aaff".into(),
                end_at: 1.0,
                space: ChartFillSpace::Bar,
                angle: None,
            })
        );
        assert_eq!(
            parse_chart_bar_fill(node.fill.as_ref()),
            Some(ChartBarFill::Solid("#112233".into()))
        );
    }

    #[test]
    fn chart_stroke_style_and_line_opt_in_dot() {
        assert_eq!(chart_stroke_style_name(Some("linear")), Some("linear"));
        assert_eq!(
            chart_stroke_style_name(Some("step-after")),
            Some("step-after")
        );
        assert_eq!(
            chart_stroke_style_name(Some("step_after")),
            Some("step-after")
        );
        assert_eq!(chart_stroke_style_name(Some("natural")), Some("natural"));
        assert_eq!(chart_stroke_style_name(Some("nope")), None);
        let line: Node =
            serde_json::from_value(json!({"type": "chart", "variant": "line"})).unwrap();
        assert!(
            !line.dot,
            "Kit LineChart default is no dots; :dot is opt-in"
        );
    }

    #[test]
    fn area_and_radar_series_values_share_the_item_model() {
        let node: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "area",
            "items": [
                {"label": "Mon", "values": [4, 8]},
                {"label": "Tue", "value": [5, 9]}
            ],
            "series": [
                {"id": "desktop", "label": "Desktop", "color": "#3366ff", "fill": "#3366ff"},
                {"id": "mobile", "label": "Mobile", "stroke-style": "linear"}
            ]
        }))
        .unwrap();
        let points = chart_points(&node);
        assert_eq!(points[0].values, vec![4.0, 8.0]);
        assert_eq!(points[1].values, vec![5.0, 9.0]);
        assert_eq!(node.series[0].fill_hex(), Some("#3366ff"));
        assert_eq!(node.series[1].stroke_style.as_deref(), Some("linear"));
    }

    #[test]
    fn pie_donut_and_sankey_layout_fields_round_trip() {
        let pie: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "pie",
            "inner-radius": 40,
            "outer-radius": 70,
            "pad-angle": 0.04,
            "labels": true,
            "label-gap": 12,
            "items": [
                {
                    "label": "A",
                    "value": 2,
                    "inner-radius": 20,
                    "outer-radius": 80
                },
                {"label": "B", "value": 5}
            ]
        }))
        .unwrap();
        assert_eq!(pie.inner_radius, Some(40.0));
        assert_eq!(pie.outer_radius, Some(70.0));
        assert_eq!(pie.pad_angle, Some(0.04));
        assert_eq!(pie.labels, Some(true));
        let points = chart_points(&pie);
        assert_eq!(points[0].inner_radius, Some(20.0));
        assert_eq!(points[0].outer_radius, Some(80.0));
        assert_eq!(points[1].inner_radius, None);
        assert!(pie_uses_inner_radius_fn(&points));
        assert!(pie_uses_outer_radius_fn(&points));
        let donut_only_inner: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "pie",
            "height": 160,
            "inner-radius": 42
        }))
        .unwrap();
        assert_eq!(pie_slice_default_outer_radius(&donut_only_inner), 64.0);
        assert_eq!(pie_slice_default_outer_radius(&pie), 70.0);
        let default_h: Node =
            serde_json::from_value(json!({"type": "chart", "variant": "pie"})).unwrap();
        assert_eq!(pie_slice_default_outer_radius(&default_h), 180.0 * 0.4);
        let zero_radius: Node = serde_json::from_value(json!({
            "type": "chart", "variant": "pie", "height": 160, "outer-radius": 0
        }))
        .unwrap();
        assert_eq!(pie_slice_default_outer_radius(&zero_radius), 64.0);
        let sankey: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "sankey",
            "node-width": 14,
            "node-padding": 20,
            "iterations": 8,
            "node-corner-radius": 3,
            "link-opacity": 0.5,
            "min-link-width": 2,
            "node-label": false,
            "items": [{
                "id": "a",
                "label": "A",
                "label-lines": [{"text": "A", "font-size": 11}]
            }]
        }))
        .unwrap();
        assert_eq!(sankey.node_width, Some(14.0));
        assert_eq!(sankey.node_label, Some(false));
        assert_eq!(sankey.items[0].label_lines[0].text, "A");
        assert_eq!(sankey.items[0].label_lines[0].font_size, Some(11.0));
        let radar: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "radar",
            "grid-levels": 6,
            "items": [{"label": "Speed", "value": 8, "content": {"type": "badge", "count": 1, "children": [{"type": "label", "text": "Go"}]}}]
        }))
        .unwrap();
        assert_eq!(radar.grid_levels, Some(6));
        let points = chart_points(&radar);
        assert_eq!(
            points[0].content.as_ref().map(|n| n.kind.as_str()),
            Some("badge")
        );
        let candle: Node = serde_json::from_value(json!({
            "type": "chart",
            "variant": "candlestick",
            "body-width-ratio": 1.5,
            "x-axis": false
        }))
        .unwrap();
        assert_eq!(chart_body_width_ratio(&candle), Some(1.5));
        assert_eq!(candle.body_width_ratio, Some(1.5));
        assert_eq!(candle.x_axis, Some(false));
    }

    fn settings_page(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn settings_dropdown_items_are_fields_not_groups() {
        let page = settings_page(json!({
            "id": "general",
            "label": "General",
            "items": [{
                "id": "theme",
                "label": "Theme",
                "variant": "dropdown",
                "value": "dark",
                "items": [
                    {"id": "dark", "label": "Dark"},
                    {"id": "light", "label": "Light"}
                ]
            }]
        }));
        assert!(!is_settings_group(&page.items[0]));
        assert!(is_settings_field(&page.items[0]));
        let groups = settings_groups(&page);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[0].items[0].id_or_label(), "theme");
        assert_eq!(groups[0].items[0].items[0].id_or_label(), "dark");
        assert_eq!(groups[0].items[0].items[1].id_or_label(), "light");
    }

    #[test]
    fn settings_grouped_dropdown_stays_inside_the_group() {
        let page = settings_page(json!({
            "id": "general",
            "label": "General",
            "items": [
                {
                    "label": "Appearance",
                    "items": [{
                        "id": "theme",
                        "label": "Theme",
                        "variant": "dropdown",
                        "value": "dark",
                        "items": [
                            {"id": "dark", "label": "Dark"},
                            {"id": "light", "label": "Light"}
                        ]
                    }]
                },
                {
                    "label": "Advanced",
                    "items": [{
                        "id": "debug",
                        "label": "Debug",
                        "variant": "switch",
                        "checked": false
                    }]
                }
            ]
        }));
        assert!(is_settings_group(&page.items[0]));
        assert!(is_settings_group(&page.items[1]));
        assert!(is_settings_field(&page.items[0].items[0]));
        let groups = settings_groups(&page);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].label.as_deref(), Some("Appearance"));
        assert_eq!(groups[0].items[0].id_or_label(), "theme");
        assert_eq!(groups[1].label.as_deref(), Some("Advanced"));
        assert_eq!(groups[1].items[0].id_or_label(), "debug");
    }

    #[test]
    fn unused_resizable_keys_are_dropped() {
        use std::collections::{HashMap, HashSet};
        let mut slots = HashMap::from([("split-a".to_string(), 1u8), ("split-b".to_string(), 2u8)]);
        let used = HashSet::from(["split-a".to_string()]);
        slots.retain(|key, _| used.contains(key));
        assert_eq!(slots.len(), 1);
        assert!(slots.contains_key("split-a"));
        assert!(!slots.contains_key("split-b"));
    }

    fn owned(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_string()).collect()
    }

    fn plan(
        current: &[&str],
        desired: &[&str],
        forward: &[&str],
        reuse: bool,
    ) -> Vec<NavTrailStep> {
        nav_trail_sync(&owned(current), &owned(desired), &owned(forward), reuse)
    }

    fn apply_id_plan(entries: &mut Vec<String>, forward: &mut Vec<String>, steps: &[NavTrailStep]) {
        use NavTrailStep::*;
        for step in steps {
            match step {
                Push(id) => {
                    entries.push(id.clone());
                    forward.clear();
                }
                Pop => {
                    if let Some(id) = entries.pop() {
                        forward.push(id);
                    }
                }
                Forward => {
                    if let Some(id) = forward.pop() {
                        entries.push(id);
                    }
                }
                PopToRoot => {
                    while entries.len() > 1 {
                        forward.push(entries.pop().unwrap());
                    }
                }
                Replace(id) => {
                    if let Some(last) = entries.last_mut() {
                        *last = id.clone();
                    } else {
                        entries.push(id.clone());
                    }
                }
                Rebuild(ids) => {
                    *entries = ids.clone();
                    forward.clear();
                }
            }
        }
    }

    #[test]
    fn nav_trail_sync_cases() {
        use super::NavTrailStep::*;
        assert!(plan(&["a"], &["a"], &[], true).is_empty());
        assert_eq!(plan(&["a"], &["a", "b"], &[], true), vec![Push("b".into())]);
        assert_eq!(plan(&["a", "b"], &["a"], &[], true), vec![Pop]);
        assert_eq!(
            plan(&["a", "b"], &["a", "c"], &[], true),
            vec![Replace("c".into())]
        );
        assert_eq!(plan(&["a"], &["z"], &[], true), vec![Replace("z".into())]);
        assert_eq!(
            plan(&["a", "b"], &["z"], &[], true),
            vec![Rebuild(vec!["z".into()])]
        );
        assert_eq!(plan(&["a"], &[], &[], true), vec![Rebuild(vec![])]);
        assert_eq!(
            plan(&[], &["a"], &[], true),
            vec![Rebuild(vec!["a".into()])]
        );
        assert_eq!(plan(&["a", "b", "c"], &["a"], &[], true), vec![PopToRoot]);
        assert_eq!(
            plan(&["a", "b", "c", "d"], &["a"], &[], true),
            vec![PopToRoot]
        );
        assert_eq!(plan(&["a", "b", "c"], &["a", "b"], &[], true), vec![Pop]);
        assert_eq!(
            plan(&["home"], &["home", "home"], &[], true),
            vec![Push("home".into())]
        );
        assert_eq!(plan(&["home", "home"], &["home"], &[], true), vec![Pop]);
        assert_eq!(
            plan(&["h", "a", "b", "c"], &["h", "a"], &[], true),
            vec![Pop, Pop]
        );
        assert_eq!(
            plan(&["h", "a", "b"], &["h", "a", "b", "c"], &[], true),
            vec![Push("c".into())]
        );
        assert_eq!(
            plan(&["h", "a", "b"], &["h", "c"], &[], true),
            vec![PopToRoot, Push("c".into())]
        );
        assert_eq!(
            plan(&["h", "a", "b", "c"], &["h", "x"], &[], true),
            vec![PopToRoot, Push("x".into())]
        );
    }

    #[test]
    fn nav_trail_sync_forward_vs_push() {
        use super::NavTrailStep::*;
        assert_eq!(plan(&["a"], &["a", "b"], &["b"], true), vec![Forward]);
        assert_eq!(
            plan(&["a"], &["a", "c"], &["b"], true),
            vec![Push("c".into())]
        );
        assert_eq!(plan(&["a"], &["a", "b"], &["c", "b"], true), vec![Forward]);
        assert_eq!(
            plan(&["a"], &["a", "c"], &["c", "b"], true),
            vec![Push("c".into())]
        );
        assert_eq!(
            plan(&["home"], &["home", "home"], &["home"], true),
            vec![Forward]
        );
        assert_eq!(
            plan(&["h"], &["h", "d", "s"], &["s", "d"], true),
            vec![Forward, Forward]
        );
        assert_eq!(
            plan(&["h", "a"], &["h", "a", "b", "x"], &["c", "b"], true),
            vec![Forward, Push("x".into())]
        );
        assert_eq!(
            plan(&["a"], &["a", "b"], &["b"], false),
            vec![Push("b".into())]
        );
        assert_eq!(
            plan(&["h"], &["h", "d", "s"], &["s", "d"], false),
            vec![Push("d".into()), Push("s".into())]
        );
    }

    #[test]
    fn nav_trail_plan_retains_forward_across_multi_pop_and_forward() {
        use super::NavTrailStep::*;
        let mut entries = owned(&["home", "a", "b", "c"]);
        let mut forward = Vec::new();
        let steps = plan(&["home", "a", "b", "c"], &["home", "a"], &[], true);
        assert_eq!(steps, vec![Pop, Pop]);
        apply_id_plan(&mut entries, &mut forward, &steps);
        assert_eq!(entries, owned(&["home", "a"]));
        assert_eq!(forward, owned(&["c", "b"]));
        assert_eq!(
            nav_forward_view_ids(
                &forward
                    .iter()
                    .map(|id| (id.clone(), ()))
                    .collect::<Vec<_>>()
            ),
            owned(&["b", "c"])
        );

        let steps = plan(&["home", "a"], &["home", "a", "b", "c"], &["c", "b"], true);
        assert_eq!(steps, vec![Forward, Forward]);
        apply_id_plan(&mut entries, &mut forward, &steps);
        assert_eq!(entries, owned(&["home", "a", "b", "c"]));
        assert!(forward.is_empty());

        let mut entries = owned(&["home", "a", "b", "c"]);
        let mut forward = Vec::new();
        let steps = plan(&["home", "a", "b", "c"], &["home", "x"], &[], true);
        assert_eq!(steps, vec![PopToRoot, Push("x".into())]);
        apply_id_plan(&mut entries, &mut forward, &steps);
        assert_eq!(entries, owned(&["home", "x"]));
        assert!(forward.is_empty());
    }

    #[test]
    fn nav_replace_token_parses_int_and_string() {
        assert_eq!(nav_replace_token(None), None);
        assert_eq!(nav_replace_token(Some(&json!(null))), None);
        assert_eq!(nav_replace_token(Some(&json!(""))), None);
        assert_eq!(nav_replace_token(Some(&json!(2))), Some("2".into()));
        assert_eq!(nav_replace_token(Some(&json!(0))), Some("0".into()));
        assert_eq!(
            nav_replace_token(Some(&json!("session-9"))),
            Some("session-9".into())
        );
        assert_eq!(nav_replace_token(Some(&json!(true))), None);
        let detail = EntityId::from(7u64);
        assert_eq!(
            nav_bind_replace_token(Some(detail), Some("2")),
            Some((detail, "2".into()))
        );
        assert_eq!(nav_bind_replace_token(None, Some("2")), None);
    }

    #[test]
    fn nav_same_id_replace_requires_token_change_on_same_entity() {
        let trail = owned(&["home", "detail"]);
        let detail = EntityId::from(10u64);
        let other = EntityId::from(11u64);
        assert!(!nav_same_id_replace(
            &trail,
            &trail,
            Some(detail),
            None,
            Some("1")
        ));
        let last = nav_bind_replace_token(Some(detail), Some("1"));
        assert!(!nav_same_id_replace(
            &trail,
            &trail,
            Some(detail),
            last.as_ref(),
            Some("1")
        ));
        assert!(nav_same_id_replace(
            &trail,
            &trail,
            Some(detail),
            last.as_ref(),
            Some("2")
        ));
        assert!(!nav_same_id_replace(
            &trail,
            &trail,
            Some(detail),
            last.as_ref(),
            None
        ));
        assert!(!nav_same_id_replace(
            &trail,
            &owned(&["home"]),
            Some(detail),
            last.as_ref(),
            Some("2")
        ));
        let home = owned(&["home"]);
        assert!(!nav_same_id_replace(
            &home,
            &home,
            Some(other),
            last.as_ref(),
            Some("2")
        ));
        assert!(!nav_same_id_replace(
            &trail,
            &trail,
            Some(other),
            last.as_ref(),
            Some("2")
        ));
        assert!(!nav_same_id_replace(
            &[],
            &[],
            None,
            last.as_ref(),
            Some("2")
        ));
    }

    #[test]
    fn nav_replace_generation_rebinds_after_pop_of_repeated_id() {
        let stacked = owned(&["home", "detail", "detail"]);
        let revealed = owned(&["home", "detail"]);
        let detail_a = EntityId::from(2u64);
        let detail_b = EntityId::from(3u64);
        let replacement = EntityId::from(4u64);
        let mut last = nav_bind_replace_token(Some(detail_b), Some("1"));

        let replace = nav_same_id_replace(
            &stacked,
            &revealed,
            Some(detail_b),
            last.as_ref(),
            Some("1"),
        );
        assert!(!replace);
        last = nav_commit_replace_binding(replace, Some(detail_a), Some("1"), last);
        assert_eq!(last, nav_bind_replace_token(Some(detail_b), Some("1")));

        last = nav_commit_replace_binding(false, Some(detail_a), Some("1"), last);
        assert_eq!(
            last,
            nav_bind_replace_token(Some(detail_b), Some("1")),
            "unrelated rerender must not transfer the binding to the revealed entity"
        );
        last = nav_commit_replace_binding(false, Some(detail_a), Some("1"), last);
        assert_eq!(last, nav_bind_replace_token(Some(detail_b), Some("1")));

        let replace = nav_same_id_replace(
            &revealed,
            &revealed,
            Some(detail_a),
            last.as_ref(),
            Some("2"),
        );
        assert!(
            !replace,
            "first bump on the revealed same-id entity rebinds"
        );
        last = nav_commit_replace_binding(replace, Some(detail_a), Some("2"), last);
        assert_eq!(last, nav_bind_replace_token(Some(detail_a), Some("2")));

        let replace = nav_same_id_replace(
            &revealed,
            &revealed,
            Some(detail_a),
            last.as_ref(),
            Some("3"),
        );
        assert!(replace);
        last = nav_commit_replace_binding(replace, Some(replacement), Some("3"), last);
        assert_eq!(last, nav_bind_replace_token(Some(replacement), Some("3")));
        assert!(!nav_same_id_replace(
            &revealed,
            &revealed,
            Some(replacement),
            last.as_ref(),
            Some("3")
        ));

        let last_b = nav_bind_replace_token(Some(detail_b), Some("1"));
        assert!(
            nav_same_id_replace(
                &stacked,
                &stacked,
                Some(detail_b),
                last_b.as_ref(),
                Some("2")
            ),
            "forward back to the retained entity is a replace of that instance"
        );
        assert!(!nav_same_id_replace(
            &revealed,
            &revealed,
            Some(detail_a),
            last_b.as_ref(),
            Some("2")
        ));

        assert_eq!(
            nav_commit_replace_binding(false, Some(detail_a), None, last_b.clone()),
            last_b
        );

        let mut same_frame = nav_bind_replace_token(Some(detail_b), Some("1"));
        let replace = nav_same_id_replace(
            &stacked,
            &revealed,
            Some(detail_b),
            same_frame.as_ref(),
            Some("2"),
        );
        assert!(!replace);
        same_frame = nav_commit_replace_binding(replace, Some(detail_a), Some("2"), same_frame);
        assert_eq!(
            same_frame,
            nav_bind_replace_token(Some(detail_a), Some("2")),
            "navigation plus a token bump in one render rebinds without Replace"
        );
        assert!(nav_same_id_replace(
            &revealed,
            &revealed,
            Some(detail_a),
            same_frame.as_ref(),
            Some("3")
        ));
    }

    #[test]
    fn nav_same_id_replace_preserves_forward_branch() {
        use super::NavTrailStep::*;
        let trail = owned(&["home", "detail"]);
        let detail = EntityId::from(10u64);
        let last = nav_bind_replace_token(Some(detail), Some("1"));
        assert!(
            plan(
                &["home", "detail"],
                &["home", "detail"],
                &["settings"],
                true
            )
            .is_empty()
        );
        assert!(nav_same_id_replace(
            &trail,
            &trail,
            Some(detail),
            last.as_ref(),
            Some("2")
        ));
        let mut entries = trail.clone();
        let mut forward = owned(&["settings"]);
        apply_id_plan(&mut entries, &mut forward, &[Replace("detail".into())]);
        assert_eq!(entries, owned(&["home", "detail"]));
        assert_eq!(forward, owned(&["settings"]));
        assert_eq!(
            nav_forward_view_ids(
                &forward
                    .iter()
                    .map(|id| (id.clone(), ()))
                    .collect::<Vec<_>>()
            ),
            owned(&["settings"])
        );
    }

    #[test]
    fn nav_host_forward_branch_matches_kit_history() {
        // Kit History: pop pushes onto forward (last = nearest);
        // pop_to_root backs until the root; forward_views is reverse;
        // push clears; replace keeps forward.
        let mut entries = vec!["h".to_string(), "d".to_string(), "s".to_string()];
        let mut forward: Vec<(String, ())> = Vec::new();
        while entries.len() > 1 {
            forward.push((entries.pop().unwrap(), ()));
        }
        assert_eq!(entries, vec!["h".to_string()]);
        assert_eq!(
            forward
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            vec!["s", "d"]
        );
        assert_eq!(
            nav_forward_view_ids(&forward),
            vec!["d".to_string(), "s".to_string()]
        );
        entries.push(forward.pop().unwrap().0);
        assert_eq!(entries, vec!["h".to_string(), "d".to_string()]);
        assert_eq!(nav_forward_view_ids(&forward), vec!["s".to_string()]);
        entries.push("x".to_string());
        forward.clear();
        assert!(nav_forward_view_ids(&forward).is_empty());
        forward.push((entries.pop().unwrap(), ()));
        *entries.last_mut().unwrap() = "y".to_string();
        assert_eq!(entries, vec!["h".to_string(), "y".to_string()]);
        assert_eq!(nav_forward_view_ids(&forward), vec!["x".to_string()]);
    }

    #[test]
    fn nav_motion_follows_duration_and_immediate() {
        use gpui::base::NavMotion;
        assert_eq!(nav_motion(None, None), NavMotion::Immediate);
        assert_eq!(nav_motion(Some(0.0), None), NavMotion::Immediate);
        assert_eq!(nav_motion(Some(f32::NAN), None), NavMotion::Immediate);
        assert_eq!(nav_motion(Some(0.22), None), NavMotion::Animated);
        assert_eq!(
            nav_motion(Some(0.22), Some("immediate")),
            NavMotion::Immediate
        );
        assert_eq!(
            nav_motion(Some(0.22), Some("animated")),
            NavMotion::Animated
        );
    }

    #[test]
    fn nav_desired_omit_empty_unknown_and_repeats() {
        let catalog = vec!["home".to_string(), "detail".to_string()];
        let omitted = Node {
            kind: "nav-stack".into(),
            ..Node::default()
        };
        assert_eq!(nav_desired(&omitted, &catalog), NavDesired::Default);
        assert_eq!(
            nav_desired(&omitted, &catalog).ids(&catalog),
            Some(vec!["home".to_string()])
        );
        let empty = Node {
            kind: "nav-stack".into(),
            value: Some(json!([])),
            ..Node::default()
        };
        assert_eq!(nav_desired(&empty, &catalog), NavDesired::Clear);
        assert_eq!(
            nav_desired(&empty, &catalog).ids(&catalog),
            Some(Vec::new())
        );
        let trail = Node {
            kind: "nav-stack".into(),
            value: Some(json!(["home", "detail"])),
            ..Node::default()
        };
        assert_eq!(
            nav_desired(&trail, &catalog),
            NavDesired::Trail(vec!["home".to_string(), "detail".to_string()])
        );
        let scalar = Node {
            kind: "nav-stack".into(),
            value: Some(json!("detail")),
            ..Node::default()
        };
        assert_eq!(
            nav_desired(&scalar, &catalog),
            NavDesired::Trail(vec!["detail".to_string()])
        );
        let repeats = Node {
            kind: "nav-stack".into(),
            value: Some(json!(["detail", "detail"])),
            ..Node::default()
        };
        assert_eq!(
            nav_desired(&repeats, &catalog),
            NavDesired::Trail(vec!["detail".to_string(), "detail".to_string()])
        );
    }

    #[test]
    fn unknown_controlled_trail_is_rejected_not_filtered() {
        let catalog = vec!["home".to_string(), "detail".to_string()];
        let partial = Node {
            kind: "nav-stack".into(),
            value: Some(json!(["home", "detial"])),
            ..Node::default()
        };
        assert_eq!(
            nav_desired(&partial, &catalog),
            NavDesired::Invalid {
                trail: vec!["home".to_string(), "detial".to_string()],
                unknown: vec!["detial".to_string()],
            }
        );
        assert_eq!(nav_desired(&partial, &catalog).ids(&catalog), None);
        // Filtering the typo would yield [:home] and nav_trail_sync would Pop.
        let current = vec!["home".to_string(), "detail".to_string()];
        assert_eq!(
            nav_trail_sync(&current, &["home".to_string()], &[], true),
            vec![NavTrailStep::Pop]
        );

        let all_unknown = Node {
            kind: "nav-stack".into(),
            value: Some(json!(["nope"])),
            ..Node::default()
        };
        assert_eq!(
            nav_desired(&all_unknown, &catalog),
            NavDesired::Invalid {
                trail: vec!["nope".to_string()],
                unknown: vec!["nope".to_string()],
            }
        );
        assert_eq!(nav_desired(&all_unknown, &catalog).ids(&catalog), None);
        // Filtering an all-unknown trail would yield [] and clear the stack.
        assert_eq!(
            nav_trail_sync(&current, &[], &[], true),
            vec![NavTrailStep::Rebuild(Vec::new())]
        );
    }

    #[test]
    fn nav_slide_and_clip_are_opt_in() {
        assert!(!nav_uses_slide(None));
        assert!(!nav_uses_slide(Some("")));
        assert!(nav_uses_slide(Some("slide")));
        assert!(nav_uses_slide(Some("Slide")));
        assert!(!nav_clip(None, false));
        assert!(nav_clip(Some("hidden"), false));
        assert!(nav_clip(None, true));
        assert!(!nav_clip(Some("visible"), false));
        assert!(nav_reuse_forward(None));
        assert!(nav_reuse_forward(Some(true)));
        assert!(!nav_reuse_forward(Some(false)));
    }

    fn paint_slide(
        phase: gpui::base::motion::PresencePhase,
        operation: Option<gpui::base::NavOperation>,
        progress: f32,
    ) -> NavPagePaint {
        nav_item_paint(phase, operation, 0, progress, &nav_item_slide_spec())
    }

    #[test]
    fn nav_item_slide_matches_showcase_offsets() {
        use gpui::base::NavOperation::{Pop, Push, Replace};
        use gpui::base::motion::PresencePhase::{Entering, Exiting, Present};
        let spec = nav_item_slide_spec();
        assert_eq!(
            nav_item_paint(Entering, Some(Push), 0, 0.0, &spec).left,
            Some(1.0)
        );
        assert_eq!(
            nav_item_paint(Entering, Some(Push), 0, 1.0, &spec).left,
            Some(0.0)
        );
        assert_eq!(
            nav_item_paint(Entering, Some(Replace), 0, 0.25, &spec).left,
            Some(0.75)
        );
        assert_eq!(
            nav_item_paint(Exiting, Some(Pop), 0, 0.5, &spec).left,
            Some(0.5)
        );
        assert_eq!(
            nav_item_paint(Exiting, Some(Push), 0, 1.0, &spec).left,
            Some(-0.3)
        );
        assert_eq!(
            nav_item_paint(Entering, Some(Pop), 0, 0.0, &spec).left,
            Some(-0.3)
        );
        assert_eq!(
            nav_item_paint(Entering, Some(Pop), 0, 1.0, &spec).left,
            Some(0.0)
        );
        assert_eq!(paint_slide(Present, None, 1.0).left, None);
        assert_eq!(paint_slide(Exiting, Some(Replace), 0.4).left, None);
    }

    #[test]
    fn nav_item_spec_custom_wins_over_slide_name() {
        let custom = Node {
            kind: "nav-stack".into(),
            transition_style: Some("slide".into()),
            item: Some(NavItemWire::Spec(Box::new(NavItemSpec {
                cases: vec![NavItemCase {
                    phase: Some("entering".into()),
                    operation: Some(json!("push")),
                    opacity: Some(NavScalar::Lerp { from: 0.0, to: 1.0 }),
                    ..NavItemCase::default()
                }],
                ..NavItemSpec::default()
            }))),
            ..Node::default()
        };
        let spec = nav_item_spec(&custom).expect("custom item");
        use gpui::base::NavOperation::Push;
        use gpui::base::motion::PresencePhase::Entering;
        let paint = nav_item_paint(Entering, Some(Push), 0, 0.5, &spec);
        assert_eq!(paint.opacity, Some(0.5));
        assert_eq!(paint.left, None);

        let named = Node {
            kind: "nav-stack".into(),
            item: Some(NavItemWire::Named("slide".into())),
            ..Node::default()
        };
        assert_eq!(nav_item_spec(&named), Some(nav_item_slide_spec()));

        let style_only = Node {
            kind: "nav-stack".into(),
            transition_style: Some("slide".into()),
            ..Node::default()
        };
        assert_eq!(nav_item_spec(&style_only), Some(nav_item_slide_spec()));

        let omitted = Node {
            kind: "nav-stack".into(),
            ..Node::default()
        };
        assert!(nav_item_spec(&omitted).is_none());
        assert!(nav_item_reject_reason(omitted.item.as_ref()).is_none());

        let empty = Node {
            kind: "nav-stack".into(),
            item: Some(NavItemWire::Spec(Box::default())),
            transition_style: Some("slide".into()),
            ..Node::default()
        };
        assert!(nav_item_spec(&empty).is_none());
        assert!(nav_item_reject_reason(empty.item.as_ref()).is_none());
    }

    #[test]
    fn nav_item_spec_unknown_name_does_not_fall_back_to_slide() {
        let unknown = Node {
            kind: "nav-stack".into(),
            item: Some(NavItemWire::Named("fade".into())),
            transition_style: Some("slide".into()),
            ..Node::default()
        };
        assert!(nav_item_spec(&unknown).is_none());
        let reason = nav_item_reject_reason(unknown.item.as_ref()).expect("unknown item");
        assert!(reason.contains("fade"));
        assert!(reason.contains("slide"));
    }

    #[test]
    fn nav_item_spec_dropped_fn_does_not_fall_back_to_slide() {
        let dropped = Node {
            kind: "nav-stack".into(),
            item: Some(NavItemWire::Flag(false)),
            transition_style: Some("slide".into()),
            ..Node::default()
        };
        assert!(nav_item_spec(&dropped).is_none());
        let reason = nav_item_reject_reason(dropped.item.as_ref()).expect("dropped fn");
        assert!(reason.contains("function") || reason.contains("callback"));
    }

    #[test]
    fn nav_item_first_matching_arm_wins_and_keeps_progress() {
        use gpui::base::NavOperation::Push;
        use gpui::base::motion::PresencePhase::{Entering, Present};
        let spec = NavItemSpec {
            style: StyledKeys {
                bg: Some("#111111".into()),
                ..StyledKeys::default()
            },
            cases: vec![
                NavItemCase {
                    phase: Some("entering".into()),
                    left: Some(NavScalar::Lerp { from: 1.0, to: 0.0 }),
                    ..NavItemCase::default()
                },
                NavItemCase {
                    phase: Some("entering".into()),
                    left: Some(NavScalar::Const(9.0)),
                    ..NavItemCase::default()
                },
            ],
            ..NavItemSpec::default()
        };
        let entering = nav_item_paint(Entering, Some(Push), 0, 0.25, &spec);
        assert_eq!(entering.left, Some(0.75));
        assert_eq!(entering.style.bg.as_deref(), Some("#111111"));
        let present = nav_item_paint(Present, None, 0, 1.0, &spec);
        assert_eq!(present.left, None);
        assert_eq!(present.style.bg.as_deref(), Some("#111111"));

        let by_index = NavItemSpec {
            cases: vec![NavItemCase {
                index: Some(1.0),
                opacity: Some(NavScalar::Const(0.2)),
                ..NavItemCase::default()
            }],
            ..NavItemSpec::default()
        };
        assert_eq!(
            nav_item_paint(Present, None, 1, 1.0, &by_index).opacity,
            Some(0.2)
        );
        assert_eq!(
            nav_item_paint(Present, None, 0, 1.0, &by_index).opacity,
            None
        );
    }

    #[test]
    fn nav_item_paint_overlays_styled_vocabulary() {
        use gpui::base::NavOperation::Push;
        use gpui::base::motion::PresencePhase::{Entering, Present};
        let spec = NavItemSpec {
            style: StyledKeys {
                padding: Some(8.0),
                color: Some("#eeeeee".into()),
                ..StyledKeys::default()
            },
            cases: vec![NavItemCase {
                phase: Some("entering".into()),
                style: StyledKeys {
                    bg: Some("#111111".into()),
                    ..StyledKeys::default()
                },
                ..NavItemCase::default()
            }],
            ..NavItemSpec::default()
        };
        let entering = nav_item_paint(Entering, Some(Push), 0, 1.0, &spec);
        assert_eq!(entering.style.padding, Some(8.0));
        assert_eq!(entering.style.color.as_deref(), Some("#eeeeee"));
        assert_eq!(entering.style.bg.as_deref(), Some("#111111"));
        let present = nav_item_paint(Present, None, 0, 1.0, &spec);
        assert_eq!(present.style.padding, Some(8.0));
        assert_eq!(present.style.color.as_deref(), Some("#eeeeee"));
        assert_eq!(present.style.bg, None);
    }

    #[test]
    fn nav_item_paint_match_arm_can_disable_base_bools() {
        use gpui::base::motion::PresencePhase::{Entering, Present};
        let spec = NavItemSpec {
            style: StyledKeys {
                shadow: Some(true),
                strikethrough: Some(true),
                ..StyledKeys::default()
            },
            cases: vec![NavItemCase {
                phase: Some("present".into()),
                style: StyledKeys {
                    shadow: Some(false),
                    strikethrough: Some(false),
                    ..StyledKeys::default()
                },
                ..NavItemCase::default()
            }],
            ..NavItemSpec::default()
        };
        let present = nav_item_paint(Present, None, 0, 1.0, &spec);
        assert_eq!(present.style.shadow, Some(false));
        assert_eq!(present.style.strikethrough, Some(false));
        assert!(!present.style.to_node().shadow);
        assert!(!present.style.to_node().strikethrough);
        let entering = nav_item_paint(Entering, None, 0, 1.0, &spec);
        assert_eq!(entering.style.shadow, Some(true));
        assert_eq!(entering.style.strikethrough, Some(true));
        assert!(entering.style.to_node().shadow);
        assert!(entering.style.to_node().strikethrough);
    }

    #[test]
    fn nav_page_live_cell_tracks_regenerated_callback_ids() {
        let live = Rc::new(RefCell::new(Node {
            kind: "nav-page".into(),
            id: Some("home".into()),
            children: vec![Node {
                kind: "button".into(),
                id: Some("go".into()),
                on_click: Some("cb-17".into()),
                ..Node::default()
            }],
            ..Node::default()
        }));
        *live.borrow_mut() = Node {
            kind: "nav-page".into(),
            id: Some("home".into()),
            children: vec![Node {
                kind: "button".into(),
                id: Some("go".into()),
                on_click: Some("cb-42".into()),
                ..Node::default()
            }],
            ..Node::default()
        };
        let painted = live.borrow().clone();
        assert_eq!(painted.children[0].on_click.as_deref(), Some("cb-42"));
        assert_ne!(painted.children[0].on_click.as_deref(), Some("cb-17"));
        assert_eq!(
            nav_page_path("gallery-nav", 0, "home"),
            "gallery-nav/nav-page/0/home"
        );
        assert_ne!(
            nav_page_path("nav", 0, "detail"),
            nav_page_path("nav", 1, "detail")
        );
    }

    #[test]
    fn nav_catalog_keeps_id_pages_only() {
        let node = Node {
            kind: "nav-stack".into(),
            children: vec![
                Node {
                    kind: "nav-page".into(),
                    id: Some("home".into()),
                    ..Node::default()
                },
                Node {
                    kind: "nav-page".into(),
                    ..Node::default()
                },
                Node {
                    kind: "label".into(),
                    id: Some("skip".into()),
                    ..Node::default()
                },
                Node {
                    kind: "nav-page".into(),
                    id: Some("detail".into()),
                    ..Node::default()
                },
            ],
            ..Node::default()
        };
        let ids: Vec<String> = nav_catalog(&node).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec!["home".to_string(), "detail".to_string()]);
        assert!(nav_duplicate_catalog_ids(ids.iter().map(String::as_str)).is_empty());
    }

    #[test]
    fn nav_duplicate_catalog_ids_are_sorted_unique() {
        assert_eq!(
            nav_duplicate_catalog_ids(["home", "detail", "home", "settings", "detail"]),
            vec!["detail".to_string(), "home".to_string()]
        );
        assert!(nav_duplicate_catalog_ids(["home", "detail"]).is_empty());
    }
}
