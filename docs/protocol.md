# Clojure ↔ GPUI protocol

Newline-delimited JSON over a local TCP connection. Clojure listens;
the native host connects as a client.

Environment for the host process:

| Variable | Meaning |
|---|---|
| `CLJ_GPUI_PORT` | TCP port of the Clojure listener (required) |
| `CLJ_GPUI_HOST` | TCP host, default `127.0.0.1` |

Protocol version is **11**. Clojure sends it on `:ready`. The host refuses a mismatch.

## Handshake

1. Clojure binds `127.0.0.1:0`, then spawns the host with `CLJ_GPUI_PORT` set.
2. Host connects and waits for a `ready` line.
3. Host sends `render` (and later `callback` / `reload`) as JSON objects with a numeric `id`.
4. Clojure replies with `{"op":"response","id":…, …}`.

### `ready` (Clojure → host)

```json
{"op":"ready","protocol-version":11,"nrepl":7888,"app":"counter.app/app"}
```

### `request-render` (Clojure → host)

Sent when an `r/atom` changes, a file watcher reloads, or `gpui.ui/request-render!` is called. The host follows up with `render`.

```json
{"op":"request-render"}
```

### `pick-directory` (Clojure → host)

Ask the host to show a native folder picker. Does not block Clojure. The host later issues `directory-picked`.

```json
{"op":"pick-directory","request-id":"pick-1","title":"Choose a folder"}
```

On Linux the host uses the xdg desktop portal, then `zenity --file-selection --directory` if the portal is missing. Zenity runs on a background thread so the dialog cannot stall GPUI. User cancel is `cancelled`; a missing zenity binary or a non-cancel zenity failure is `error`.

### `reveal-path` / `open-path` (Clojure → host)

```json
{"op":"reveal-path","path":"/Users/me/Documents"}
{"op":"open-path","path":"/Users/me/Documents"}
```

`reveal-path` shows the path in Finder / the file manager. `open-path` opens it with the system handler. No reply.

### `capture-preview` (Clojure → host)

Ask the host for a PNG of the current native window. Clojure waits on the matching `preview-captured` RPC. Evalight calls `gpui.runtime/preview-png` over nREPL after connect / Run.

```json
{"op":"capture-preview","request-id":"cap-1"}
```

The host does **not** read the GPUI framebuffer. Capture runs on a background thread after dirtying the window. GPUI 0.2.2 stops its macOS CVDisplayLink unless `NSWindowOcclusionStateVisible` is set ([zed#63217](https://github.com/zed-industries/zed/issues/63217)), so a window covered by Evalight would otherwise never present. On the first `capture-preview` the host overrides `-[GPUIWindow occlusionState]` (not global `NSWindow`) so the display link keeps running, then ScreenCaptureKit-reads the window in-process. Ordinary apps keep GPUI's occlusion power-saving until Preview is used.

`WindowOptions::inactive_frame_interval` from [zed#62628](https://github.com/zed-industries/zed/pull/62628) is not in crates.io `gpui` 0.2.2 and only throttles animation while unfocused. Inactive is not the same as occluded.

Linux and Windows spawn a helper of the same binary (`clj-gpui --capture-preview --pid <host-pid> [--title …] [--wid …]`) and [xcap](https://crates.io/crates/xcap) 0.4.1. A second process is required so Windows `xcap::Window::all()` can see the GPUI window (it skips the current process to avoid `GetWindowText` deadlocks) and so `PrintWindow` is not issued while the UI thread is blocked. On Linux, xcap enumerates and captures through X11/XCB: X11 and XWayland windows work; native Wayland windows are not reliably listed and capture may return `nil`.

macOS captures **in-process** with ScreenCaptureKit `SCContentFilter(desktopIndependentWindow:)`. A helper has a different PID and cannot snapshot a covered window. `CGWindowListCreateImage` is a fallback if ScreenCaptureKit is unavailable.

No window, minimized, headless, native Wayland (this xcap path), or a missing macOS Screen Recording permission is an omitted `png` field (`nil` in Clojure). The helper must not print the image anywhere except its stdout. The UI-tree schema is unchanged from v6 until v8.

v7 added this capture pair. A v6 host ignores `capture-preview`, so the version must match exactly.

v8 is the GPUI Kit 0.6 rename: `text-field` → `input`, `divider` → `separator`, `table` → `data-table`, plus `textarea` and `alert-dialog`. Editor is Kit `EditorState`, not `InputState::code_editor`.

v9 adds Kit's remaining first-pass widgets: declarative `table`, `combobox`, `rating`, `stepper`, and the `gpui-fps` HUD on `:chrome :dev`.

v10 adds the rest of Kit's chart kinds (`radar`, `candlestick`, `sankey`) and Kit `BarChart` alignment (`left` / `right` for horizontal bars, plus `:labels` / `:value-axis`). The same protocol version also exposes Kit 0.6 chart builders on `ui/chart` (line/area/pie/bar/radar/candlestick/sankey options) without imposing extra limits Kit itself does not. Additive on the same version: `pagination`, `progress-circle`, `shimmer` (`ShimmerText`), `hover-card`, avatar image `src`, `avatar-group`, Select `SelectGroup` sections (`options[].items`) plus Select chrome (`cleanable`, `title-prefix`, `menu-width`, `menu-max-h`, `search-placeholder`, `empty`, `focus-ring`), Combobox chrome on those same fields plus `check-icon`, the chat family (`message`, `bubble`, `attachment`, `marker`, `message-scroller` and their slot types), and `nav-stack` / `nav-page` (Kit `NavStack`; Clojure-owned trail in `value`, transition seconds in `duration`, optional `motion`, opt-in `transition-style` / `item` / `overflow`, `on-forward-change` for Kit `forward_views()`, `reuse-forward` to force a fresh `push` when the new id equals the nearest forward entry, `replace-generation` for same-id Kit `replace()`). String `empty` / option `display` are the string forms of Kit `Select::empty` / `Combobox::empty` / `display_title`, not the full `IntoElement` / `AnyElement` APIs. Combobox `render_trigger` / `footer` and `ComboboxState::query` / `set_query` are not on the wire. `nav-stack` `item` is a host-evaluated `NavPage` recipe (mounted `view()` plus `index` / `phase` / `operation` / eased `progress`), not a Clojure callback. Nested PopupMenu / ContextMenu / DropdownButton parent `:on-change` on this version is the leaf id even for a nested item. A v9 host would paint the new kinds as a line chart and ignore the extra fields.

v11 adds `native-menu` (Clojure-owned semantic tree; host Kit `NativeMenu` snapshot on the `open` false→true edge; selection is a host `CljAction` of `slot` + `item_path`, never a captured `cb-N`), `command` (Clojure-owned entries, host `CommandState`, same Action bridge plus Kit `on_select` / `on_confirm` / `max_h` / `bordered` and `CommandState` query/selection/focus/loading; string `empty` only; `matched_count` is native-only), and `status-bar` (`left` / `right` / children; no Action). Nested PopupMenu / ContextMenu / DropdownButton / NativeMenu / Command parent callbacks are a **path vector** for a nested or grouped leaf (`["project","open"]`) and remain a JSON string for a flat leaf. That nested identity is a breaking Host→Clojure change from v10, which is why this is not an additive bump on 10. Command `Command::render` installs the current model before controlled `:query` / `:selected` sync, so an initial `:selected` and a same-tree item replacement resolve against the new model. Native `:on-select` / `:on-query` echo latches are bound when that callback batch is actually sent (including a delayed flush after an in-flight callback) and live until the matching callback-seq tree; that tree's Clojure value then wins (echo, reject, or replace). NativeMenu `:disabled` on a submenu wrapper is forwarded through `From<gpui::Menu>` (Kit's `NativeMenu::submenu` builder always creates an enabled submenu; `gpui::MenuItem` has no icon, so a snapshot that contains a disabled submenu drops leaf icons). Additive on this version: Combobox `:query` is Kit `ComboboxState::query` / `set_query` (programmatic search text; omitted / JSON null leaves the native query; `""` is a controlled clear). Kit `ComboboxEvent` has no query variant, so there is no Combobox `:on-query`. MessageScroller `:scroll-to-item` / `:scroll-to-end` are Kit `scroll_to_item` / `scroll_to_end` (programmatic; omitted leaves native scroll; `:scroll-generation` re-applies the same target). DataTable extras: `header-groups` is Kit `TableDelegate::group_headers`; `cell-selectable` / `row-header` are Kit `TableState` cell selection (omitted cell-selectable is Kit false; omitted row-header is Kit true); pixel `row-height` is Kit `Size::Size` (`table_row_height`); named `size` / `control-size` still map to Kit `Sizable`; viewport `height` is the outer wrapper. `value` may be a row id, `{"row","col"}`, or `[row, col]`. Cell `:on-change` / `:on-confirm` send `{"row","col"}` (Clojure restores original ids). `export-generation` plus `on-export` dumps `TableState::dump` (`headers` + `rows`, including native column order after a header drag) and is deferred so it cannot re-enter `export-tree` during `RootView::render`. Column `align` / `selectable` are Kit `Column` fields. `SelectColumn` is not `:on-change`. A v10 host refuses the handshake.

The 0.6.1 dependency update remains protocol v11 because every new field is additive and older v11 hosts safely ignore it. Added fields are editor `auto-close` / `smart-indent`, button `tooltip-placement`, inline `icon-svg`, Markdown `frontmatter`, and sidebar-item `style` / `label-style`. Kit 0.7.0 subsequently added dismissal forwarding; `on-dismiss` is now supported.

The 0.6.4 migration also remains protocol v11: dependencies and pie-radius rendering changed, with no wire fields or callback payload changes. See [migration notes](gpui-kit-0.6.4-migration.md).

The 0.6.6 migration remains protocol v11. The host now forwards masked-label secondary text and highlights directly to the fixed Kit implementation; existing properties and callbacks are unchanged. See [migration notes](gpui-kit-0.6.6-migration.md).

The optional root-window `on-missing-glyphs` callback also remains protocol v11. It uses the existing callback transport with an array of `{"grapheme": "…", "font-class": "proportional" | "monospace"}` reports. Omission/null disables collection; older hosts ignore the field. See [font diagnostics](font-diagnostics.md) for delivery and platform support (GPUI 0.3.6 emits reports on Linux, not macOS or Windows DirectWrite).

## Host → Clojure ops

Each request includes a unique numeric `id`. Clojure echoes it on the response.

### `render`

```json
{"op":"render","id":1}
```

Response:

```json
{"op":"response","id":1,"ok":true,"tree":{…},"themes":[]}
```

`themes` is always an array of ThemeSet objects registered in the Clojure process (`gpui.theme/register!`). Each set is GPUI Kit JSON: required `name` / `mode` / `colors`, plus any other ThemeConfig fields Clojure preserved (`highlight`, `font.size`, …). `[]` means the host should drop previously installed Clojure ThemeSets. UI nodes still name a palette with the string `theme` field; they do not embed the color map.

On an application exception Clojure still returns `ok: true` with an error UI tree so the window can paint.

### `callback`

```json
{"op":"callback","id":2,"callback-id":"cb-2"}
```

Invokes the real Clojure IFn that was registered when the current tree was exported, then the host **always** issues another `render`. That second fetch carries input submit `seq` and covers handlers that do not touch an atom. While the callback runs, Clojure does not send `request-render` from `r/atom` watches, so a typical `swap!` click is one paint, not two. nREPL updates, hot reload, and `ui/request-render!` still use `request-render`.

Optional `value` is a JSON value (string, number, boolean, array, or `null`):

```json
{"op":"callback","id":2,"callback-id":"cb-2","value":"hello"}
{"op":"callback","id":3,"callback-id":"cb-3","value":true}
{"op":"callback","id":4,"callback-id":"cb-4","value":36.5}
```

When `value` is present (including `""`, `false`, `0`, and `null`), Clojure calls `(f value)`. Buttons and checkboxes omit `value`; Clojure calls the handler with no arguments.

A native user action that fires several handlers (list click/Enter, table double-click `SelectRow`+`DoubleClickedRow`, dialog OK/Cancel, menu item with both item `:on-click` and menu `:on-change`) is one host-internal batch. The worker sends the existing `"callback"` op once per handler, in order, against the **same** callback registry generation, then issues **one** `"render"`. There is no new Clojure wire op. Intermediate callback requests set `"defer-render": true` so an `r/atom` watch cannot enqueue `request-render` (which would `export-tree` and rebuild `cb-N` ids) before the rest of the batch and the host's following `render`.

Failure policy: **stop remaining callbacks on the first failure** (unknown id, thrown handler, or `ok: false`). Earlier atom mutations still paint because the worker fetches a tree after the stop. The error is not swallowed (`HostEvent::Error` after that tree). Prefer this over continuing so a failed prerequisite cannot invoke a later action.

`Cmd` (`Callback` / `CallbackBatch`) is host-internal and is not part of the JSON protocol version.

v4 changed `value` from string-only to any JSON type so switch/slider/select can pass booleans, numbers, and ids without encoding them as strings. Text fields still send strings. New node types were added in the same bump so a v3 host cannot silently paint “Unknown GPUI node” placeholders.

v5 added overlay nodes (`dialog`, `popover`, `dropdown-menu`, `context-menu`) and row-delegate collections (`list`, `table`, `tree`). A v4 host would paint “Unknown GPUI node” for those types, so the version must match exactly.

v6 added product widgets: `sheet`, `notification`, `number-input`, `otp-input`, `color-picker`, `date-picker`, `editor`, `virtual-list`, `chart`, `markdown`, `html`, `sidebar`, `settings`, `dock`, `resizable`. Overlay sheet/notification reuse the v5 live-spec + next-frame `WindowExt` pattern. A v5 host would paint “Unknown GPUI node” for those types. Editor and text-field `:on-change` coalesce grouped crate `Change` emits (undo/redo, burst typing) into one callback per registry generation so a stale `cb-N` cannot surface as `unknown callback`. Notification click also reads the current `cb-N` at click time (fingerprint ignores ids so an unchanged toast is not re-pushed). Color `null` clears by recreating `ColorPickerState` because 0.5.1 `set_value` cannot take `None`.

Option ids on the wire are JSON strings. Clojure restores the original application id in the callback (`:dark` not `"dark"`). Accordion `:multiple` uses a JSON array of ids, including ids that contain commas.

### `reload`

```json
{"op":"reload","id":3}
```

`(require ns :reload)` of `gpui.ui`, `gpui.core`, `gpui.ratom`, `gpui.theme`, every watched application `.clj` namespace, and the root app namespace. Helper namespaces are reloaded before the root; `(require app :reload)` alone does not reload already-loaded deps. `defonce` / `r/atom` bindings are kept. Response includes a fresh `tree` and the current `:themes` array. A compile/syntax error still returns `ok: true` with an error UI tree so the window stays up.

### `directory-picked`

Result of `pick-directory`. `path` is set when the user chose a folder. `cancelled` is true if they dismissed the dialog. `error` is a string when the dialog could not be shown.

```json
{"op":"directory-picked","id":4,"request-id":"pick-1","path":"/tmp","cancelled":false}
```

Clojure invokes the `gpui.platform/pick-directory` callback. It does not automatically re-export the tree; a typical handler `swap!`s an `r/atom`.

### `preview-captured`

Result of `capture-preview`. `png` is a base64 PNG of the native window, omitted when capture failed.

```json
{"op":"preview-captured","id":5,"request-id":"cap-1","png":"iVBOR…"}
```

Clojure's `gpui.runtime/preview-png` returns that string, or `nil`. It never throws.

From a running `clj -M:dev` nREPL:

```clojure
(resolve 'gpui.runtime/preview-png)
(gpui.runtime/preview-png)
```

## Node schema (version 10)

Every node is a JSON object. Unknown fields are ignored by the host.

The JSON protocol remains strict: non-nullable boolean flags such as `disabled`
accept only `true` or `false`; omission uses the field's default. A raw JSON null
still fails with a diagnostic such as
`invalid UI tree from Clojure at children[0].disabled: invalid type: null, expected a boolean`.
Nullable boolean overrides accept null to retain their documented default or
inheritance behavior. Native parse diagnostics cover all typed tree fields.

Before JSON serialization, the Clojure runtime prepares boolean fields in the
UI tree. Present `nil` becomes `false` for ordinary flags (`:disabled`, `:loading`,
`:selected`, and the other non-nullable Node/Item boolean fields). Omitted keys
stay omitted; constructor defaults such as searchable Combobox/Command remain
unchanged. Nullable overrides such as `:focus-ring`, `:bordered`, `:auto-close`,
and `:smart-indent` keep nil. All typed boolean fields reject other values with
their location and Clojure type, for example
`invalid UI boolean at children[0].disabled: expected true, false, or nil, got keyword`.
The existing Clojure error view displays these errors.

This is not general Clojure truthiness. Use `(boolean expression)` or a predicate
such as `(contains? selected-ids id)` when an expression may return a keyword,
string, or other truthy value. Typed traversal includes collection items, table
cells/header groups, and type-less style maps. Arbitrary values and callback data
are untouched; NavStack recipe styles and custom-variant shadow retain their
nullable override semantics. See [rendering boundaries](rendering-boundaries.md)
for constructor shorthand details.

| Field | Type | Used by |
|---|---|---|
| `type` | string | all (`window`, `title-bar`, `label`, `button`, `vstack`, `hstack`, `spacer`, `checkbox`, `scroll`, `input`, `textarea`, `switch`, `toggle`, `toggle-group`, `radio-group`, `slider`, `progress`, `progress-circle`, `separator`, `spinner`, `tag`, `alert`, `skeleton`, `shimmer`, `kbd`, `link`, `group-box`, `badge`, `tabs`, `select`, `combobox`, `icon`, `clipboard`, `breadcrumb`, `avatar`, `avatar-group`, `accordion`, `description-list`, `dialog`, `alert-dialog`, `popover`, `hover-card`, `dropdown-menu`, `dropdown-button`, `context-menu`, `native-menu`, `command`, `status-bar`, `list`, `data-table`, `table`, `table-header`, `table-body`, `table-footer`, `table-row`, `table-head`, `table-cell`, `table-caption`, `tree`, `sheet`, `notification`, `number-input`, `otp-input`, `color-picker`, `date-picker`, `editor`, `virtual-list`, `chart`, `markdown`, `html`, `sidebar`, `settings`, `dock`, `resizable`, `rating`, `stepper`, `pagination`, `message`, `message-group`, `message-avatar`, `message-header`, `message-content`, `message-footer`, `bubble`, `bubble-content`, `bubble-group`, `bubble-reactions`, `attachment`, `attachment-media`, `attachment-media-overlay`, `attachment-content`, `attachment-title`, `attachment-description`, `attachment-actions`, `attachment-group`, `marker`, `marker-icon`, `marker-content`, `message-scroller`, `nav-stack`, `nav-page`) |
| `id` | string | optional stable identity, especially `input`, `textarea`, `slider`, `select`, `combobox`, `list`, `data-table`, `tree`, `dialog`, `alert-dialog`, `sheet`, `notification`, `editor`, `rating`, `stepper`, `pagination`, `progress-circle`, `shimmer`, `hover-card`, `message-scroller`, `nav-stack`, `nav-page`, `native-menu`, `command`, `attachment`, `attachment-group`, `marker`, and each `message` row inside a scroller |
| `text` | string | `label`, `button`, `checkbox`, `input`, `textarea`, `switch`, `toggle`, `separator`, `tag`, `alert`, `kbd`, `link`, `clipboard`, `avatar`, `editor`, `markdown`, `html`, `number-input`, `table-head` / `table-cell` / `table-caption` (when they have no children), `bubble` / `marker` / `attachment-title` / `attachment-description` / `marker-content` (string form) |
| `placeholder` | string | `input`, `textarea`, `select`, `combobox`, `date-picker`, `number-input`, `command` |
| `children` | array of nodes | layouts, `scroll`, `group-box`, `badge`, `dialog`, `popover`, `hover-card`, `avatar-group` (avatar nodes), `context-menu`, `sheet`, `resizable`, declarative `table` and its Kit primitives (`table-header`, `table-body`, `table-footer`, `table-row`, `table-head`, `table-cell`, `table-caption`), chat primitives (`message`, `message-group`, `bubble`, `attachment`, `marker`, `message-scroller`, and their slot types), `nav-stack` (`nav-page` templates), `nav-page`, `status-bar` (center region) |
| `items` / `options` | array of `{id,label,text,disabled,display,content,on-click,span,items,cells,separator,width,align,selectable,sort,fixed,resizable,movable,min-width,max-width,checked,icon,keywords,expanded,value,values,height,side,variant,min,max,step,color,stroke,fill,stroke-style,inner-radius,outer-radius,label-lines,open,high,low,close,source,target}` | `radio-group`, `select`, `combobox`, `tabs`, `breadcrumb`, `accordion`, `description-list` (`span` is description-list column span). Nested `items` are menu submenus / tree children / settings groups / **Select / Combobox `SelectGroup` sections** / **Command `CommandGroup`**. Select option `display` is the string form of Kit `SelectItem::display_title` (`AnyElement` custom display is not wrapped). Data-table **columns** are `options`; **rows** are `items` with `cells` (JSON string or a supported RenderOnce cell node — progress, tag, badge, avatar, stacks, … — for Kit `render_td`; not input/editor/list/data-table; dump / `cell_text` is the string or the node's `text` / `value`). Column `align` is `start` / `end` / `center`; `selectable` is Kit `Column::selectable` (omit = Kit true). Column `sort` is Kit `Column::sort` (`default` / `asc` / `desc`; omitted is not sortable). Column `fixed` is `left` / `true` (Kit `fixed_left`). `resizable` / `movable` omit = Kit true. `min-width` / `max-width` are pixels. Chart points use `value` (or `values` for radar/area series). Bar points may set `display` (Kit `BarChart::label` string; omitted formats the value) and `fill` (hex or `{stops, space, angle}` with exactly two stops). Candlestick points use `open`/`high`/`low`/`close`. Pie slices may set `inner-radius` / `outer-radius` (Kit radius fns) and `color` (Kit `chart_2` when omitted). Area/radar series maps may set `stroke` (alias `color`) / `fill` (hex) / `stroke-style`. Sankey links use `source`/`target`/`value`; sankey nodes may set `label-lines`. Virtual-list rows may set `height`. Dock panels set `side` + `content`. Command items may set `keywords`. Do not reuse `columns` (u32) for table column defs. Clojure `ui/table` shorthand expands to primitive children before the wire |
| `links` | array of items | `chart` `:sankey` flows (`source`, `target`, `value`) |
| `series` | array of items | `chart` `:radar` / `:area` series names, stroke/fill colors, and stroke styles, in value-index order |
| `trigger` | node | `popover`, `dropdown-menu` (usually a `button`); `dropdown-button` (action-half `button`, optional); `hover-card` (any widget) |
| `footer` | node | `sheet` footer. Not `message` — message footers are `message-footer` children |
| `on-click` | string callback id | `button`, `checkbox`, `label`, `vstack`, `hstack`, `link`, `notification`, `attachment` (needs `id` as well) |
| `on-double-click` | string callback id | `label` (0-arg; wins over `on-click` when `click_count >= 2`); `data-table` double-click (row id, or `{"row","col"}` when `cell-selectable`) |
| `on-change` | string callback id | `input`/`textarea`/`editor` (string), `switch`/`toggle` (bool), `toggle-group` (JSON array of currently-checked ids), `slider` (number, or `[start, end]` when range), `number-input`/`rating`/`pagination` (number), `select`/`combobox`/`radio-group`/`tabs`/`breadcrumb`/`accordion`/`list`/`data-table`/`tree`/`dropdown-menu`/`dropdown-button`/`context-menu`/`native-menu`/`command`/`virtual-list`/`sidebar`/`stepper` (wire id; Clojure restores the original id). Menus / `native-menu` / `command` send a JSON string for a flat leaf and a JSON array of identities for a nested/grouped leaf so duplicate ids (`file/open` vs `project/open`) round-trip. Accordion / combobox `:multiple` sends a JSON array in original item order. `data-table` with `cell-selectable` sends `{"row","col"}` for a cell (Clojure restores `:row` from the row id map and `:col` from the column id map); a row-header click is still a row id string. `otp-input` string when full. `color-picker` hex or `null`. `date-picker` ISO string or `[start, end]`. `settings` `{"id","value"}`. `resizable` array of px sizes |
| `on-release` | string callback id | `slider`: same payload as `on-change` (number, or `[start, end]` when range). Kit `SliderEvent::Release` after a real click/drag. Same-gesture Change then Release is one `:on-change` + `:on-release` batch (same generation). Programmatic `set_value` emits neither |
| `on-submit` | string callback id | `input` (Enter). `textarea`: when set, Enter submits and Shift+Enter inserts a newline (Kit `submit_on_enter`); omitted, both keys insert a newline |
| `on-blur` | string callback id | `input`, `textarea`, `otp-input`, `editor` (called with the current string) |
| `on-escape` | string callback id | `input`, `textarea`, `editor` (0-arg) |
| `on-close` | string callback id | `alert`, `dialog`, `alert-dialog`, `sheet`, `notification` (0-arg) |
| `on-missing-glyphs` | string callback id or null | Root `window` only: opt-in application-wide font diagnostics; receives an array of `grapheme` / `font-class` maps. Reports resolve the current handler and are discarded when disabled. See [platform support](font-diagnostics.md) |
| `on-ok` / `on-cancel` | string callback id | `dialog`, `alert-dialog` (0-arg; crate then closes and fires `on-close`). `command` `on-cancel` is 0-arg empty-query Escape (does not close a dialog by itself) |
| `on-confirm` | string callback id | `list` (click / Enter; original Clojure row id). Arrows only fire `on-change`; click/Enter fire `on-change` then `on-confirm` as one batch. `data-table`: count-1 click is only `on-change` (end of the GPUI effect cycle). Count-2 `on_row_left_click` emits `SelectRow` then `DoubleClickedRow`, batched as `on-change` then `on-confirm` (or `on-double-click`). Cell mode uses `SelectCell` then `DoubleClickedCell` with the same coalesce and payload `{"row","col"}`. `combobox`: Kit may emit `Change` then `Confirm` for one pick; the host batches `:on-change` then `:on-confirm` against the same generation, then fetches one tree. Confirm without Change (dismiss) is `:on-confirm` only. `command`: Kit `on_confirm` after the host `CljAction`; same leaf id or path vector as `:on-change`, one batch |
| `on-export` | string callback id | `data-table`: Kit `TableState::dump` as `{"headers":[…],"rows":[[…]]}`. Replay token is `export-generation`. Deferred so the callback cannot re-enter `export-tree` during `RootView::render`. Dump text is not option-id restored. Widget cells dump `text` / `value` (progress dumps its number) |
| `on-sort` | string callback id | `data-table`: Kit `TableDelegate::perform_sort`. Payload `{"id": column-id, "sort": asc/desc/default}`. Clojure restores the original column id. Host sorts in-memory by `cell_text` (numeric when both parse). An initial column `sort` of `asc`/`desc` sorts the first paint. Native sort remaps the host-tracked logical selection (row or cell; Kit leaves the other slot populated) by row id and does not emit `:on-change` for that remap. `default` restores the last Clojure row order. A later row-only tree with the same fingerprint keeps native order |
| `on-load-more` | string callback id | `list` / `data-table`: 0-arg Kit `load_more` when scrolled near the bottom. Host latches only after a callback is sent, until rows / `has-more` / `loading` change or `on-load-more` appears (`null` → present). A regenerated present callback id (`cb-1` → `cb-2`) does not reset the latch |
| `on-select` | string callback id | `command`: Kit `on_select` after the highlight changes (arrows / hover). Same leaf id or path vector as `:on-change`. Distinct from confirm. Installed only when Clojure provides `on-select` |
| `on-open-change` | string callback id | `popover` / `hover-card` (boolean); `dialog` / `alert-dialog` / `sheet` (`false` on dismiss); `native-menu` (`false` after a rising-edge show; OS visibility is not tracked) |
| `on-forward-change` | string callback id | `nav-stack`: Kit `forward_views()` as a JSON array of original page ids, nearest first. Empty after first mount is not sent; a later Push/Rebuild that clears forward still notifies `[]` |
| `on-query` | string callback id | `command`: search-field text after it actually changes |
| `on-copied` | string callback id | `clipboard` (copied string) |
| `focus` | bool | `input`, `textarea`: request keyboard focus. `command`: Kit `CommandState::focus` (query field when searchable) |
| `checked` | bool | `checkbox`, `switch`, `toggle` |
| `value` | JSON number, string, array, bool, object, or null | `slider` (number, or `[start, end]` for range thumbs), `progress`/`progress-circle`/`number-input`/`rating`/`pagination` (number), `select`/`combobox`/`radio-group`/`tabs`/`list`/`data-table`/`tree`/`virtual-list`/`sidebar`/`stepper` (selected id or `null` to clear; `data-table` may also be `{"row","col"}` or `[row, col]` for Kit `set_selected_cell`), `command` (highlighted leaf id, `null` to clear, or a path array to disambiguate duplicate ids), `accordion` / combobox `:multiple` / `toggle-group` (id, `null`, or array of ids), `otp-input` (string), `color-picker` (hex), `date-picker` (ISO string or `[start, end]`), `nav-stack` (page ids root-first; omitted is the first catalog page; `[]` clears; an unknown id rejects the whole trail) |
| `min`, `max`, `step` | number | `slider`, `number-input`. `rating` uses `max` (default 5). `badge`: Kit `max` overflow cap (default 99). Slider `step` is drag granularity; the host applies Clojure's controlled value even when it is off-step, then clamps to `min`/`max`. Logarithmic sliders need `min > 0` |
| `total` | number | `pagination` page count (Kit default 1; Kit clamps to ≥1) |
| `visible-pages` | number | `pagination` numbered buttons (Kit default 5). Omitted leaves Kit's default |
| `loading` | bool | `progress` / `progress-circle` indeterminate animation. When true, Kit ignores `value`. `button`: Kit `Button::loading`. `marker`: Kit `Marker::loading`. `command`: Kit `CommandState::set_loading` (search-field spinner). `list` / `data-table`: Kit `ListDelegate` / `TableDelegate` `loading` |
| `orientation` | string | `radio-group`, `slider`, `separator`, `resizable`, `stepper`: `horizontal` (default) or `vertical`. `virtual-list` and `description-list`: `vertical` (default) or `horizontal`. `attachment`: Kit axis (`horizontal` default) |
| `columns` | number | `description-list`: grid columns 1–10 (default 1). The crate's own default is 3; the host does not use that |
| `disabled` | bool | buttons and most controls |
| `tooltip` | string | any node: GPUI Kit tooltip. `button` uses Kit `Button::tooltip` (not the generic wrapper). `switch` / Kit `checkbox` / `toggle` use native Kit `.tooltip()` the same way |
| `tooltip-placement` | string | `button`: cardinal `top` / `right` / `bottom` / `left`; omitted or invalid keeps Kit placement behavior |
| `interactive` | bool | `chart` `:line` / `:bar` / `:area` / `:radar`: Kit hover tooltip via `.id(...)`. Default false (Kit `id: None`). Not the string `tooltip` field |
| `accessibility-label` | string | declarative `table`: Kit `Table::accessibility_label` (screen-reader name). A visible `table-caption` is not used as that name. `button` / `progress` / `progress-circle` / `switch` / Kit `checkbox` / `color-picker`: Kit `accessibility_label`. `input` / `textarea` / `editor`: Kit `aria_label`. Input also maps a present `id` to Kit `accessibility_id` |
| `href` | string | `link` |
| `src` | string | `avatar` / `attachment-media`: http URL, platform-absolute filesystem path, local `file:` URL, or explicit relative path (`./` / `../`; Windows also `.\` / `..\`). Bare names such as `images/avatar.png` remain embedded asset names. Relative files resolve from the host working directory. Remote http URLs use the host HTTP client (installed at startup). Empty/omitted avatar source is initials or the placeholder icon |
| `icon` | string | Any bundled Lucide kebab name for `icon`, `spinner`, `button`, `alert`, `badge`, `notification`, avatar placeholder, select/combobox trigger, menu/sidebar/stepper/accordion items; input/number-input prefix when `prefix` is omitted |
| `icon-svg` | string | Inline UTF-8 SVG content for icon-bearing nodes/items. Valid SVG takes precedence over `icon`; malformed content is ignored and falls back to `icon` when present |
| `auto-close`, `smart-indent` | bool | `editor`: independent Kit `EditorState` preferences. Omitted defaults true; explicit false and later changes update retained state |
| `frontmatter` | bool | `markdown`: opt in to Kit `MarkdownExtensions::frontmatter()` plus `FrontmatterPlugin`; omitted/false and HTML are unchanged |
| `control-size` | string | `xs`/`small`/`medium`/`large` (Clojure `:size :small` is rewritten so pixel `:size` stays numeric). `input` / `number-input` / `otp-input`: Kit `Sizable` (`Input::with_size`, …). `dropdown-button`: omitted outer size inherits the inner action Button's size. Inner `trigger` may set `control-size` too |
| `count` | number | `badge`; `otp-input` length (default 6, clamped 1–12) |
| `dot` | bool | `badge`. `chart` `:line` / `:radar`: show vertices. Line default is false (Kit) |
| `dashed` | bool | `separator` |
| `outline` | bool | `tag`, `button`, `dropdown-button`. Also accepted as `variant: outline` on buttons. `kbd`: Kit `outline()` |
| `searchable` | bool | `select` / `combobox`: show a filter field; host uses `SearchableVec` so typing actually filters. Nested `options[].items` are Kit `SelectGroup` sections (`IndexPath` section+row). Group titles are not selectable callback ids. Combobox defaults true in `ui/combobox`. `list`: filter rows by label. `command`: show the query field (Clojure `ui/command` defaults true) |
| `filterable` | bool | `command`: Kit `filterable` (local text filter). Omitted is Kit true. `false` keeps the query field but skips local filtering (`on-query` still fires) |
| `cleanable` | bool | `select` / `combobox`: Kit `cleanable` (clear button when a value is selected). `input`: Kit `Input::cleanable`. `date-picker`: Kit `DatePicker::cleanable` (omit = Kit false) |
| `title-prefix` | string | `select`: Kit `Select::title_prefix` |
| `menu-width` | number | `select` / `combobox`: Kit `menu_width` in pixels. Omitted is Kit `Auto` |
| `menu-max-h` | number | `select` / `combobox`: Kit `menu_max_h` in pixels. Omitted is Kit's 20rem default. `command`: Kit `Command::max_h` in pixels. Omitted is Kit's 18.75rem (300px) default. Not widget layout `height` |
| `query` | string | `command` / `combobox`: Kit `CommandState` / `ComboboxState` search text (`query` / `set_query`). Omitted or JSON null leaves the native query (Clojure is not driving it). A present string sets it; Combobox `""` is a controlled clear, not a release. Combobox has no `on-query` (Kit `ComboboxEvent` is Change / Confirm only) |
| `bordered` | bool | `command`: Kit `Command::bordered`. Omitted is Kit true. `input` / `textarea` / `editor`: Kit chrome border (omit = Kit true). `data-table`: Kit `DataTable::bordered` (omit = Kit true). `accordion` / `description-list`: Kit bordered (omit = Kit true) |
| `search-placeholder` | string | `select` / `combobox` / `list`: Kit `search_placeholder` |
| `readonly` | bool | `input` / `textarea` / `editor`: Kit `readonly` (focusable, selectable, not editable). Omitted is Kit false |
| `mask-toggle` | bool | `input`: Kit `mask_toggle` (show/hide password button). Omitted is Kit false |
| `content-type` | string | `input`: Kit `InputContentType` kebab name (`password`, `email`, `one-time-code`, `tel`, …). Autofill / a11y hint; it does not by itself mask the value |
| `prefix` | string | `input` / `number-input`: prefix text (`Label`). When omitted, `icon` is the prefix `Icon`. Nested prefix widgets are not wrapped |
| `suffix` | string | `input` / `number-input`: suffix text (`Label`). Nested suffix widgets are not wrapped |
| `groups` | number | `otp-input`: Kit `OtpInput::groups` (clusters of cells). Omitted is Kit 2. `0` is forwarded; Kit `resolved_groups` clamps it to 1 |
| `check-icon` | string | `combobox`: Kit `Combobox::check_icon` (selected-row mark, kebab icon name) |
| `empty` | string | `select` / `combobox` / `command` / `list` / `data-table`: string form of Kit `empty` / `render_empty` when there are no rows. Kit accepts arbitrary `IntoElement`; custom empty widgets are not wrapped |
| `menu` | bool | `tabs`: Kit `TabBar::menu` (overflow menu). Omitted is Kit false |
| `max-width` | number | `tabs`: Kit `TabBar::max_width` (per-tab label truncation, pixels). Not host layout `width`; `apply_style` does not consume it. Data-table **column** `max-width` lives on `options` items |
| `featured-colors` | array of hex strings | `color-picker`: Kit `featured_colors`. Omitted keeps Kit default swatches. Explicit `[]` is no featured swatches. Nested so it is not layout `color` |
| `number-of-months` | number | `date-picker`: Kit `number_of_months` (omit = 1) |
| `first-day-of-week` | string or number | `date-picker`: Kit `DatePickerState::first_day_of_week`. `sun`…`sat` or 0–6 from Sunday. Omitted is Sunday. Changing it recreates the slot |
| `segmented` | bool | `toggle-group`: Kit `ToggleGroup::segmented()`. Omitted is Kit false |
| `custom-variant` | object | `button`: Kit `ButtonCustomVariant` (`color`, `foreground`, `hover`, `active`, `shadow`). Nested so hex `color` cannot become host `text_color`. Requires `App` (RootView, dialog/sheet/popover/dock children, DataTable cells, scroller/nav rows). Kit `'static` closures without `App` (jump-button renderer, radar labels) skip it |
| `focus-ring` | bool | `select` / `combobox` / `date-picker`: Kit `FocusableExt::focus_ring`. Omitted leaves Kit's true. `input`: Kit `focus_bordered`. `number-input` / `otp-input`: Kit `focus_ring` |
| `open` | bool | `dialog`, `alert-dialog`, `popover`, `sheet`: controlled open (`:open?` in Clojure). Omitted/false dialogs/sheets are not shown. `notification`: omitted/true shows; `false` hides. `native-menu`: show request; the host materializes a snapshot on the false→true edge and then sends `on-open-change` false |
| `position` | array of numbers | `native-menu`: `[x, y]` window logical pixels. Omitted uses the current mouse position |
| `left` / `right` | array of nodes | `status-bar`: pinned end regions. Children are the center |
| `overlay-closable` | bool | `dialog`, `sheet`: click the dimmed overlay to dismiss (default true). `alert-dialog` is not backdrop-dismissible |
| `overlay` | bool | `sheet`: Kit `Sheet::overlay` (dimmer). Omitted is Kit true. Not `overlay-closable` |
| `resizable` | bool | `sheet`: Kit `Sheet::resizable`. Omitted is Kit true |
| `ok-text` | string | `dialog` / `alert-dialog`: Kit `DialogButtonProps::ok_text` |
| `cancel-text` | string | `dialog` / `alert-dialog`: Kit `DialogButtonProps::cancel_text` |
| `ok-variant` | string | `dialog` / `alert-dialog`: named Kit `ButtonVariants` on the OK button. Custom colors are not used |
| `cancel-variant` | string | `dialog` / `alert-dialog`: named Kit `ButtonVariants` on Cancel |
| `close-button` | bool | `dialog`: Kit `close_button` (omit = Kit true). `alert-dialog` omit = Kit false |
| `keyboard` | bool | `dialog` / `alert-dialog`: Kit `keyboard` (Escape). Omitted is Kit true |
| `placement` | string | `sheet`: `left` / `right` / `top` / `bottom` (default `right`). `hover-card` / `dropdown-button` / `notification` / `color-picker`: Kit `Anchor` (`top-center` default on hover-card; `top-right` default on dropdown-button; `top-left` default on color-picker; also `top-left` / `top-right` / `bottom-*` / `left` / `right`) |
| `open-delay` | number | `hover-card`: seconds before show (Kit default 0.6). Omitted leaves Kit's default |
| `close-delay` | number | `hover-card`: seconds before hide (Kit default 0.3). Omitted leaves Kit's default |
| `appearance` | bool | `hover-card`: Kit default popover chrome (Kit default true). Omitted leaves Kit's default. `select` / `combobox`: Kit `appearance` (Kit default true). `input` / `textarea` / `number-input` / `editor` / `date-picker`: Kit field chrome (omit = Kit true). `kbd`: Kit `Kbd::appearance` (Kit default true) |
| `content-inset` | bool | `message-header` / `message-footer`: Kit `content_inset`. Omitted inherits from a ghost bubble |
| `status` | string | `attachment`: `pending` / `uploading` / `processing` / `failed` / `complete` (default) |
| `scrollbar` | bool | `message-scroller`: Kit `scrollbar`. `list`: Kit `List::scrollbar_visible`. `data-table`: both axes of `DataTable::scrollbar_visible`. Omitted leaves Kit's true |
| `jump-button` | bool | `message-scroller`: Kit `jump_button`. Omitted leaves Kit's true |
| `jump-button-label` | string | `message-scroller`: Kit `with_jump_button_label` (tooltip only). The Button's visible / accessible name is `jump-button-renderer` `text` |
| `jump-button-transition` | number | `message-scroller`: Kit `with_jump_button_transition` in seconds. Omitted leaves Kit's 200ms. Zero disables the transition |
| `bottom-fade` | hex string | `message-scroller`: Kit `with_bottom_fade` |
| `loading-style` | string | `marker`: `spinner` (default) / `shimmer` |
| `role` | string | `marker`: `status` / `alert` / `log`. Takes effect together with `id`. `button`: Kit `RoleOverride` (`button`, `link`, `menuitem`, `checkbox`, `radio`, `switch`, `tab`, `status`, `alert`, `log`; `none` / `presentation` is presentational). Omitted is Kit implicit |
| `stack-style` | object | `message`: Kit `with_stack_style`. Nested style map (`gap`, `padding`, `bg`, …). Omitted `type` is allowed |
| `shimmer-style` | object | `attachment-title` / `marker`: Kit `ShimmerStyle` (`duration`, `highlight-color`, `spread` / `spread-px`, `reverse`, `once`) |
| `separator-style` | object | `marker`: Kit `separator_style` nested style map |
| `content-style` | object | `message-scroller`: Kit `with_content_style` |
| `list-style` | object | `message-scroller`: Kit `with_list_style` |
| `row-style` | object | `message-scroller`: Kit `with_row_style` |
| `jump-button-style` | object | `message-scroller`: Kit `with_jump_button_style` |
| `jump-button-renderer` | object | `message-scroller`: Kit `with_jump_button_renderer` chrome (`text` / Clojure `:label` is Kit `Button::label`; also `variant`, `control-size`, `icon`, `tooltip`) |
| `scroll-to-item` | string or number | `message-scroller`: Kit `scroll_to_item`. Opaque row id (not trimmed), or a 0-based index if no row has that id. Empty string / omitted / JSON null leaves native scroll. Applied after child-list sync. An unresolved or rejected item is not marked applied, so the same request can succeed after append/load. `:scroll-to-end true` wins when both are set |
| `scroll-to-end` | bool | `message-scroller`: Kit `scroll_to_end` (resume tail follow). True applies; omitted / false leaves native scroll |
| `follow-child` | string | `message-scroller`: keep a row or descendant's laid-out top at the viewport top using GPUI autoscroll. Use a paragraph's row ID to follow whole paragraphs, or a word ID to follow wrapped lines. Pair with `scroll-to-item` and `scroll-generation` to realize the target row on changes/seeks. A virtual trailing spacer permits final-row alignment. Wrapping is measured natively. Use `list-style` padding 0 for exact top alignment. Omitted / nil disables following; `scroll-to-end true` takes precedence. |
| `follow-resume-delay` | number | `message-scroller`: seconds to suspend following after manual wheel/trackpad scrolling. Each event restarts the delay. Pointer interaction holds suspension until release plus the delay. Both descendant alignment and playback-driven item jumps are suppressed while paused; highlighting can still update. A native timer resumes at the latest target even without a new Clojure tree. Omitted / invalid leaves following locked. |
| `follow-generation` | number or string | `message-scroller`: changing this explicit token cancels the suspension and resumes following immediately. Keep separate from the playback-driven `scroll-generation`. Removing the scroller cancels its timer. |
| `scroll-generation` | number or string | `message-scroller`: replay token for `scroll_to_item` / `scroll_to_end`. Same target with a new token re-applies after the user has scrolled away. Omitted still applies the first distinct target |
| `header-groups` | array of arrays of `{label, span}` | `data-table`: Kit `TableDelegate::group_headers`. Each inner array is one header row. Empty / omitted is no groups |
| `cell-selectable` | bool | `data-table`: Kit `TableState::cell_selectable`. Omitted is Kit false. `SelectColumn` is not forwarded as `:on-change` |
| `row-header` | bool | `data-table`: Kit `TableState::row_header` (row-index column). Only effective when `cell-selectable` is true. Omitted is Kit true |
| `row-height` | number | `data-table`: Kit `Size::Size` row height in pixels (`table_row_height`). Named `control-size` still maps to Kit `Sizable`. Viewport `height` is the outer wrapper, not the row. Omitted is Kit Medium (32px) |
| `export-generation` | number or string | `data-table`: replay token for `TableState::dump`. Same shape as nav-stack `replace-generation`. A new token with `on-export` dumps the current native headers/rows (host-owned order after a header drag; row-only and column-definition Clojure updates remap onto that order; a Clojure column id/order change replaces it) |
| `stripe` | bool | `data-table`: Kit `DataTable::stripe`. Omitted is Kit false |
| `sortable` | bool | `data-table`: Kit `TableState::sortable`. Omitted is Kit true on every tree (not "leave the last retained value"). A column still needs `sort` to opt its header into sorting |
| `col-movable` | bool | `data-table`: Kit `TableState::col_movable`. Omitted is Kit true |
| `col-resizable` | bool | `data-table`: Kit `TableState::col_resizable`. Omitted is Kit true |
| `col-fixed` | bool | `data-table`: Kit `TableState::col_fixed`. Omitted is Kit true |
| `loop-selection` | bool | `data-table`: Kit `TableState::loop_selection`. Omitted is Kit true |
| `row-selectable` | bool | `data-table`: Kit `TableState::row_selectable`. Omitted is Kit true. `list`: same as `selectable` |
| `col-selectable` | bool | `data-table`: Kit `TableState::col_selectable`. Omitted is Kit true |
| `selectable` | bool | `list`: Kit `ListState::selectable`. Omitted is Kit true. Prefer this over `row-selectable` for lists. `markdown` / `html`: Kit `TextView::selectable` (omit = true) |
| `has-more` | bool | `list` / `data-table`: Kit `has_more`. Omitted is false |
| `load-more-threshold` | number | `list` / `data-table`: remaining-rows threshold for `load_more`. Omitted is Kit 20 |
| `limit` | number | `avatar-group`: max visible avatars (Kit default 3). Omitted leaves Kit's default. Forwarded unclamped |
| `ellipsis` | bool | `avatar-group`: show a ⋯ overflow avatar when there are more than `limit` (Kit default false). Not text clipping |
| `truncate` | bool | GPUI `truncate()`: overflow hidden + nowrap + end ellipsis. Layout clip, not a character-count suffix. Not AvatarGroup `ellipsis`. Combined with `flex` ≥ 1, width still shrinks (`min_w_0`) but height stays the line box (no `min_h_0`) |
| `whitespace` | string | GPUI whitespace: `nowrap` / `normal` |
| `text-overflow` | string | GPUI text overflow: `ellipsis` / `ellipsis-start` / `ellipsis-middle` (path-friendly). Not AvatarGroup `ellipsis` |
| `line-clamp` | number | GPUI `line_clamp` (also overflow-hidden). The pinned GPUI shaper does not enforce a total line cap across explicit newlines; see [rendering boundaries](rendering-boundaries.md) |
| `secondary` | string | `label`: Kit `Label::secondary` muted trailing text. Kit masks both text parts when `masked` is true |
| `highlights` | string | `label`: Kit `Label::highlights` search text. Kit suppresses highlights while masked and restores them when revealed |
| `highlights-match` | string | `label`: `full` (default) or `prefix` |
| `autohide` | bool | `notification` (default true) |
| `language` | string | `editor` highlighter (`rust`, `json`, `markdown`, …; default `text`). Kit's `tree-sitter-languages` bundle is enabled; the host also registers a Clojure grammar |
| `rows` | number | `textarea` visible height (default 3) |
| `masked` | bool | `otp-input`: Kit `OtpState::masked`. `input`: Kit `InputState::masked` (applied when the Clojure value changes, or when `:mask-toggle` is removed, so a native mask-toggle is not overwritten every frame). `label`: Kit `Label::masked` (bullet glyphs). See `highlights` / `secondary` |
| `collapsed` | bool | `sidebar` |
| `collapsible` | bool or string | `sidebar`: Kit `SidebarCollapsible`. `true` / `icon` (default), `false` / `none`, `offcanvas`. Host header title is hidden only for effective icon-collapse |
| `sidebar-width` | number | `settings`: Kit `sidebar_width` in pixels (omit = Kit 250). Not the host wrapper `width` |
| `sidebar-size-range` | array of two numbers, or `{min, max}` | `settings`: Kit `sidebar_size_range` in pixels. Omitted, reversed (`max < min`), negative, or non-finite keeps Kit `160..360` |
| `group-variant` | string | `settings`: Kit `with_group_variant` (`normal` / `fill` / `outline`). Omitted is Kit normal. Nested so it is not a settings-field `variant` |
| `label-width` | number | `description-list`: Kit `label_width` in pixels (omit = Kit 120). Horizontal layout only. Not the host wrapper `width` |
| `side` | string | `sidebar` (`left`/`right`); dock item `left`/`right`/`bottom`/`center`. `bubble-reactions`: Kit `BubbleReactionSide` (`top` / `bottom`, default `bottom`) |
| `format` | string | `markdown` vs `html` (node `type` `html` is enough) |
| `range` | bool | `date-picker` range mode. `slider`: two thumbs (`true`, or a 2-number `value`) |
| `multiple` | bool | `accordion`, `combobox` |
| `message` | string | `alert` (alias of `text`) |
| `shape` | string | `checkbox`: `circle` for a round toggle |
| `primary` | bool | `button` / `dropdown-button` (alias for `variant: primary` when `variant` is omitted) |
| `selected` | bool | `button` / `dropdown-button`: Kit `Selectable` chrome. Not list / table / tree selection (those Clojure `:selected` keys become `value`) |
| `rounded` | string or number | `button`: Kit `ButtonRounded` (`none` / `small` / `medium` / `large` or pixels). Omitted is Kit Medium |
| `dropdown-caret` | bool | `button`: Kit `dropdown_caret`. JSON / Clojure `:caret` is the same flag. Explicit `dropdown-caret` wins; `:caret` is dropped from the wire so Serde does not see both names |
| `toggled` | bool | `button`: Kit `toggled` (assistive pressed state). Omitted is an ordinary push button |
| `tab-index` | number | `button` / Kit `checkbox`: Kit `tab_index`. Omitted is Kit 0 |
| `tab-stop` | bool | `button` / Kit `checkbox`: Kit `tab_stop`. Omitted is Kit true |
| `loading-icon` | string | `button`: Kit `loading_icon` (kebab icon name). Omitted is Kit spinner |
| `banner` | bool | `alert`: Kit `banner()`. Omitted is Kit false |
| `visible` | bool | `alert`: Kit `visible`. Omitted is Kit true |
| `variant` | string | `button` / `dropdown-button`: Kit `ButtonVariants` (`primary`, `secondary`, `danger`, `warning`, `success`, `info`, `ghost`, `link`, `text`). `tag`, `alert`, `tabs`, `group-box`, `toggle` / `toggle-group` (`ghost` / `outline`), `dialog` (`confirm` / `alert`), `notification` (`info`/`success`/`warning`/`error`), `chart` (`line`/`bar`/`area`/`pie`/`radar`/`candlestick`/`sankey`), settings field kind. `bubble`: `filled` (default) / `secondary` / `muted` / `tinted` / `outline` / `ghost` / `destructive`. `marker`: `plain` / `separator` / `border`. `skeleton`: `secondary` is Kit `secondary()` (Clojure `:secondary true` rewrites to this; the `secondary` string key is Label muted text) |
| `alignment` | string | `chart` `:bar`: Kit `BarAlignment` (`bottom` default, `top`, `left`, `right`). `left` is horizontal bars growing right. `message` / `bubble` / `bubble-reactions`: Kit `MessageAlignment` (`start` / `end`) |
| `label-axis` | bool | `chart`: band-axis labels (default true) |
| `value-axis` | bool | `chart`: value-axis tick labels (default false) |
| `tick-margin` | number | `chart`: stride over band-axis category labels. Kit does not clamp; the host forwards `max(1)` so `0` cannot divide by zero |
| `value-tick-count` | number | `chart`: value-axis intervals (default 4) |
| `grid` | bool | `chart`: grid lines (default true) |
| `labels` | bool | `chart` `:bar`: paint labels on bars (default false). Point `display` is Kit `BarChart::label`; omitted display formats the value. A non-empty point `display` also installs labels. `:pie`: draw slice labels |
| `name` | string | `chart` `:line` / `:bar`: Kit tooltip series name |
| `stroke` | hex string | `chart` `:line`: series stroke. `:area` series maps: per-series stroke (`:color` is an alias). Unspecified area series keep Kit `chart_2`. Not layout `color` |
| `stroke-style` | string | `chart` `:line` / `:area`: `natural` (default), `linear`, `step-after`. Unspecified area series keep Kit `natural` |
| `x-axis` | bool | `chart` `:line` / `:area` / `:candlestick`: category axis (default true). Not an alias of bar `label-axis` |
| `corner-radius` / `corner-radii` | number or `{top-left,top-right,bottom-right,bottom-left}` | `chart` `:bar`: Kit `Corners` |
| `fill` | hex, `{color}`, or `{stops, space, angle}` | `chart` `:bar`: Kit `BarChart::fill`. Point `fill` wins over node `fill` over point `color` over theme `chart_1`. `stops` is exactly two `{color,at}` entries (`linear_gradient`); other lengths are dropped. `space` is `bar` (default) or `chart`. For `bar`, omitted `angle` uses `BarAlignment::gradient_angle` (plus 180° when the value is negative) so stop 0 = base/zero and stop 1 = tip; an explicit `angle` is bar-local and chooses the gradient direction. For `chart`, stops remap through bar/chart pixel bounds on the value axis and `angle` is ignored (always the alignment angle; a diagonal cannot be chart-global because each bar is its own paint quad). Area/radar series `fill` stays a hex string. `fill-gradient` replaces this when set |
| `fill-gradient` | bool, `bar`, `chart`, or two `{color,at}` stops | `chart` `:bar`: Kit `fill_gradient` (clears solid `fill`). Stop `at` is forwarded unclamped; Kit clips/interpolates |
| `fill-gradient-mode` | string | `chart` `:bar`: `bar` (default) or `chart` when `fill-gradient` is true |
| `inner-radius` | number | `chart` `:pie`: donut hole in pixels (Kit default 0). Also a per-slice item field for Kit `inner_radius_fn` |
| `outer-radius` | number | `chart` `:pie` / `:radar`: pixels. Omitted pie radius uses Kit's actual laid-out height × 0.4 for paint and hit testing. Also a per-slice item field for Kit `outer_radius_fn`; when only some slices set it, other slices use the node radius or declared/default viewport height × 0.4 |
| `pad-angle` | number | `chart` `:pie` |
| `label-color` | hex string | `chart` `:pie` / `:radar` |
| `label-line-color` | hex string | `chart` `:pie` leader lines |
| `label-gap` | number | `chart` `:pie` / `:radar` / `:sankey` |
| `grid-levels` | number | `chart` `:radar`: concentric rings (Kit default 4, ≥1) |
| `body-width-ratio` | number | `chart` `:candlestick`: body width vs band (Kit default 0.8). Forwarded unclamped |
| `node-align` | string | `chart` `:sankey`: `justify` (default), `left`, `right`, `center` |
| `value-scale` | string | `chart` `:sankey`: `linear` (default) or `sqrt` |
| `scale` | string | `slider`: `linear` (default / omitted) or `logarithmic` (`log`). Not sankey `value-scale`. Logarithmic needs `min > 0`; otherwise the host keeps linear and warns |
| `node-width` / `node-padding` / `iterations` / `node-corner-radius` / `link-opacity` / `min-link-width` | number | `chart` `:sankey` layout |
| `node-label` / `value-label` | bool | `chart` `:sankey`: convenience labels (default true). Custom item `label-lines` take precedence |
| `title` | string | `window` (or any root): native window title (default `clj-gpui`). Also `alert` / `group-box` / `dialog` / `alert-dialog` / `sheet` / `notification` / `sidebar` titles |
| `compact` | bool | `button`, `pagination` (prev/next only), `dropdown-button` (action half) |
| `duration` | number | `shimmer`: sweep duration in seconds (Kit default 2). Omitted leaves Kit's default. `nav-stack`: Kit `Transition` seconds. Omitted / ≤0 is immediate |
| `motion` | string | `nav-stack`: Kit `NavMotion`. `immediate` skips the stack transition. Omitted / `animated` runs the transition when `duration` is set and > 0 |
| `transition-style` | string | `nav-stack`: convenience Kit `item` renderer. `slide` is the showcase slide. Omitted keeps Kit's default unchanged `NavPage` renderer. Independent of `duration`. A present `item` (including unknown / `false`) suppresses this; it does not fall back to slide |
| `item` | string, object, array, or bool | `nav-stack`: host-evaluated Kit `NavStack::item` recipe from live `NavPage` `phase` / `operation` / `index` / eased `progress`. Always Styled-refines the same `NavPage` so the mounted `view()` stays the child. Not a callback and not Kit's arbitrary `Fn(NavPage, &mut Window, &mut App) -> AnyElement`. `slide` is the showcase recipe. An object may have `match` arms; an array is those arms. `left` / `opacity` are a number or `{from, to}` lerp by progress. Remaining keys are the ordinary Styled vocabulary (`padding`, `bg`, `color`, …). Recipe `shadow` / `strikethrough` are optional booleans so a match arm can set `false` over a base `true`. `false` as the whole `item` is a dropped Clojure fn. A present `item` suppresses `transition-style` |
| `overflow` | string | CSS-like overflow. `hidden` clips (`overflow_hidden()`). NavStack needs this for a slide. Any Styled node may use it. Omitted does not clip. Not AvatarGroup ellipsis and not `text-overflow` |
| `overflow-hidden` | bool | Explicit `overflow_hidden()` opt-in. Omitted / false does not clip. Same clip as `overflow: hidden` |
| `reuse-forward` | bool | `nav-stack`: omitted / true reuses the nearest retained forward entry (`forward()`). `false` forces a fresh `push()` even when the new page id equals that nearest id, and discards the forward branch |
| `replace-generation` | number or string | `nav-stack`: same-id Kit `replace()` token. Changing it on the current `CljNavPage` entity creates a fresh page entity and calls `replace()` (forward is kept). Unchanged across rerenders is a no-op. Bound to that entity (not the catalog id). Navigation to another history entry keeps the old binding until the first later token change, which rebinds; only the next change may `replace()` |
| `spread` | number | `shimmer`: relative highlight half-width (Kit default 0.3; Kit clamps 0.05..=1). Forwarded unclamped |
| `spread-px` | number | `shimmer`: absolute highlight half-width in pixels. Wins over `spread` when both are set |
| `reverse` | bool | `shimmer`: right-to-left sweep. `slider`: fill from thumb to max (single-value only; ignored for range) |
| `once` | bool | `shimmer`: one sweep instead of a loop |
| `highlight-color` | hex string | `shimmer` sweep color. Not layout `color` |
| `strikethrough` | bool | text |
| `shadow` | bool | layouts |
| `bg`, `border`, `border-bottom` | hex string | layouts / text |
| `align` | string | `center`, `start`, `end`. Also `table-head` / `table-cell` text alignment (`end` / `right` → Kit `text_right`) |
| `span` | number | `table-head` / `table-cell` Kit `col_span` (`0` / omitted is 1). Description-list item span stays on `items[]` |
| `justify` | string | `center`, `end`, `between` |
| `flex-wrap` | string | Flex child wrapping: `wrap`, `wrap-reverse`, or `nowrap` |
| `gap`, `padding`, `width`, `height`, `size`, `flex` | number | layout / spacer |
| `font-size` | number | text |
| `font-family` | string | text (e.g. `.SystemUIFont`) |
| `font-weight` | string (`thin`, `extralight`, `light`, `bold`, `semibold`, `medium`, …) | text |
| `color` | hex string (`#b83f45`) | text; `progress` / `progress-circle` fill (Kit theme `progress_bar` when omitted); `badge` overlay background (not host text color on the wrapped child); `spinner` icon |
| `theme` | string | any node: `system` (default), `light`, `dark`, a shipped GPUI Kit palette such as `Tokyo Night` (kebab `tokyo-night` is the same), a custom ThemeSet family name, or a variant name. Nested nodes scope that subtree |
| `chrome` | string | `window` (or any root): `dev` (default, nREPL footer + `gpui-fps` HUD) or `app` (no host chrome) |
| `window-width`, `window-height` | number | `window` (or any root): native window size in pixels |
| `traffic-light-position` | `[number, number]` | `title-bar`: optional macOS traffic-light position in pixels; read at startup, omitted/null keeps Kit default |

Functions never go on the wire. `gpui.runtime` replaces `fn?` values under `:on-missing-glyphs` / `:on-click` / `:on-change` / `:on-release` / `:on-submit` / `:on-double-click` / `:on-blur` / `:on-escape` / `:on-close` / `:on-copied` / `:on-ok` / `:on-cancel` / `:on-confirm` / `:on-select` / `:on-open-change` / `:on-forward-change` / `:on-query` / `:on-export` / `:on-sort` / `:on-load-more` with ids such as `"cb-2"`. Nested `:items` / `:options` / `:links` / `:series` / `:content` / `:trigger` / `:footer` / `:left` / `:right` are walked too. The registry is rebuilt on every export. `nav-stack` `:item` is a static recipe map (or `"slide"`), not a callback: phase and progress are per-frame and are applied by the host. A Clojure `:item` function is dropped as JSON `false` so it still suppresses `transition-style` rather than resurrecting `slide`.

The native host paints these nodes with [GPUI Kit](https://gpui-kit.com) 1.2.0 (`gpui-kit` crate on official `gpui` 0.3.0, `tree-sitter-languages` and `speech`). Icon-bearing widgets load named SVGs from the complete `gpui-kit-assets` catalog or accept inline UTF-8 `icon-svg` content. See [gpui-component.md](gpui-component.md) for the coverage inventory.

A `scroll` node is a vertical overflow viewport. Without `height`, the host gives it `flex: 1` and `min-height: 0` so it takes leftover space in a column instead of growing with its children. `height` is a fixed pixel viewport. `width` constrains the viewport; omitted, it fills the parent. `size` is a square viewport, matching other nodes (it wins over `width` / `height`). Visual styles (`padding`, `bg`, `border`, …) apply to the inner scroll body, not twice. `flex: 1` on other nodes also sets `min-height: 0`.

`list`, `data-table`, and `tree` use an outer clj-gpui wrapper for layout geometry and visual keys; the inner crate widget keeps `size_full()` for virtualization. `:size` is a square (it wins over `:width` / `:height`). Omitted `:width` fills the parent. Explicit `:height` is a pixel viewport. `:flex 1` fills leftover column height with `min-height: 0`. If height, size, and flex are all omitted, the host uses a default viewport (~200px list/tree, ~220px table) so crate `size_full()` does not collapse or steal the column.

`context-menu` is a flex column host (`v_flex` + `min-height: 0`), not a block `div`. A `:flex 1` list/table/tree inside a non-flex wrapper skips default viewport height and collapses. If the menu omitted `:flex`, leftover height is inherited from any flex-fill child so wrapping a listing does not drop it.

GPUI Kit 0.6 `Root::render` does not paint dialog / sheet / notification layers; the host calls `Root::render_dialog_layer`, `Root::render_sheet_layer`, and `Root::render_notification_layer` from `RootView`. Open/close for dialogs and the single crate sheet still goes through `WindowExt` on the next frame so `RootView::render` does not re-enter `Root`. Builders read a live spec cell (latest callback ids, title, body, children, footer) so an unrelated Clojure rerender cannot leave a stale `cb-7` on an already-open overlay. Overlay click dismisses dialogs/sheets by default (`:overlay-closable false` restores the crate lock). After overlay/Escape dismiss the host does not re-open until Clojure’s tree drops `open`. Notifications are a stack: presence shows unless `open` is false; unchanged title/message/variant/autohide/icon/placement is not re-pushed. Tree removal dismisses without a second `:on-close`. Static overlay children (dialog/sheet/dock panels) use a full path element id. Nested `:custom-variant` on those buttons (and DataTable cells / scroller rows) uses the overlay `App` so chrome matches RootView; Kit `'static` closures without `App` skip it. `popover` is in-tree; its trigger must be a button (`Selectable`). `hover-card` is also in-tree: hover-driven (not `:open?`), trigger is any widget, omitted delays keep Kit's 0.6s / 0.3s. Menu item clicks send the original Clojure leaf id, or a path vector for a nested/grouped leaf; item `:on-click` then menu `:on-change` is one batch. `native-menu` is a show request, not an in-tree popup: on the `open` false→true edge the host materializes Clojure's tree into Kit `NativeMenu` (labels, order, nesting, disabled/checked, icons) and dispatches a generic host Action (`slot` + `item_path`) when an item is selected. That Action never captures a generated `cb-N`; the live callback is resolved against the installed tree. Nested submenu / Command group identities are on the path so duplicate leaf ids stay distinct, and parent selection callbacks receive that path so controlled `:selected` can echo `project/open` without jumping to the first grouped `open`. Checked/toggled state stays in Clojure. Kit cannot combine check with disabled: disabled wins over checked when no icon is present (the check mark is dropped). NativeMenu `:disabled` on a submenu wrapper is kept via `From<gpui::Menu>` (Kit's submenu builder cannot); that snapshot drops leaf icons. After show the host sends `on-open-change` false. `command` is in-tree with host `CommandState` and the same Action bridge; Kit `on_confirm` is `on-confirm` (batched with `:on-change`) and `on_select` is highlight-only (installed only when Clojure provides it). Command `Command::render` installs the current model before controlled query/selection sync. Native select/query echo latches are bound when that callback batch is actually sent (including a delayed flush after an in-flight callback) and live until the matching callback-seq tree. `status-bar` is in-tree `RenderOnce`. List `:on-change` is selection and `:on-confirm` is activation; both restore the original Clojure id and, on click/Enter, run as one batch before the next tree. Table single click is `:on-change`; a double-click is crate `SelectRow` then `DoubleClickedRow` from one `on_row_left_click`, batched as `:on-change` then `:on-confirm`. When `cell-selectable`, Kit `SelectCell` / `DoubleClickedCell` use the same coalesce with payload `{"row","col"}`. `:export-generation` plus `:on-export` dumps `TableState::dump` (deferred). `stripe` / `bordered` / `scrollbar` are DataTable chrome. Column `sort` opts a header into in-memory sorting (`on-sort` `{"id","sort"}`; `default` restores last Clojure row order). `has-more` / `on-load-more` / `load-more-threshold` are the delegate load-more surface (list too). DataTable `cells` may be a supported RenderOnce cell node (progress, tag, badge, avatar, stacks, …); `render_td` paints the overlay static subset, not input/editor/list/data-table. Cell widget ids are logical `table-key/td/row/{id|index}/…/col/{id|index}/…` (length-prefixed wire ids; missing ids use a separate `index` namespace so they cannot collide with a real `"#0"`) so header-drag reorder keeps retained widget state.

Declarative `table` is Kit `Table` (not `DataTable`): content-sized, not virtualized, no selection callbacks. The wire is Kit primitives — `table-header` / `table-body` / `table-footer` / `table-row` / `table-head` / `table-cell` / `table-caption` — so `col_span`, alignment, and children belong on individual cells. `table-head` and `table-cell` children are ordinary clj-gpui nodes. Clojure `{:columns :rows :footer :caption}` shorthand expands into those primitives; column `:span` applies to the header cell only. `accessibility-label` is Kit `Table::accessibility_label` (a visible caption is not the accessible name). A host fallback still paints the older `options`/`items`/`variant: footer` shape. `select` keeps host `SelectState` (recreated if `searchable` / grouped-ness / option fingerprint change). Controlled id changes use Kit `set_selected_value` so a live search query is not indexed with a full-list `IndexPath`. Native `Confirm` updates the slot's cached selection first so a Clojure echo is a no-op and does not clear an in-progress query. `:focus-ring` is Kit `FocusableExt` (omit = Kit true). String `:empty` / option `:display` are not Kit's full `IntoElement` / `AnyElement` APIs; custom row/section `render` is later custom rendering. Group titles are not in the Select / Combobox callback id map. `combobox` keeps host `ComboboxState` (recreated if `searchable` / `multiple` / grouped-ness change). Nested `options[].items` are Kit `SelectGroup` sections (`SearchableVec<SelectGroup>`; leaf values stay `SharedString`). Grouped collection fingerprint changes rebuild the slot so query text and matched sections agree (same Rebuild rule as Select). Flat comboboxes still `set_items` plus `set_selected_values` so renamed/removed options do not stick. Same-action Kit `Change` then `Confirm` is one `:on-change` + `:on-confirm` batch. Native `Change` updates the slot's cached selection so a Clojure echo of those ids does not call `set_selected_values` (which clears the search query). A different Clojure value still overrides native state. Combobox chrome (`cleanable`, `menu-width`, `menu-max-h`, `search-placeholder`, `icon`, `check-icon`, `appearance`, `focus-ring`, string `empty`) is forwarded. `:query` is Kit `ComboboxState::query` / `set_query` (programmatic; omitted / JSON null leaves native typing; `""` is a controlled clear). Remaining Combobox surface is `render_trigger`, `footer`, and empty as `IntoElement`. `rating` is 0..=`max` (default 5); the host calls `.max` then `.value` because Kit clamps `.value` to the current max. `stepper` `value` is the selected item id. `pagination` `value` is the 1-based page; `total` is the page count; `:on-change` is the new page number. `progress` and `progress-circle` are 0–100, plus `loading` (indeterminate; value ignored), optional hex `color`, and `accessibility-label`. `progress-circle` may have children inside the ring. `shimmer` is Kit `ShimmerText`; omitted duration/spread/highlight keep Kit defaults. `hover-card` is Kit `HoverCard`: hover-driven, optional delays, any-widget trigger, children as the card body. `dropdown-button` is Kit `DropdownButton` (action half + caret menu; same item `:on-click` then menu `:on-change` batch). `avatar` `src` is a Kit image source; `avatar-group` stacks avatar children with Kit `limit` / `ellipsis`. Slider `value` may be `[start, end]` for range thumbs; `scale` is `linear` or `logarithmic` (log needs `min > 0`).

Chat `message` / `bubble` / `attachment` / `marker` are Kit `RenderOnce` primitives on the wire (same completeness rule as `table`). A `bubble` child of `message-content` uses Kit `.bubble` so Ghost still strips header/footer inset. Message `:footer` is a `message-footer` child, not the sheet `footer` field. Direct children after an explicit `bubble-content` append through Kit `ParentElement` so the content slot's `StyleRefinement` is kept. `attachment-media` applies `with_size` only when `control-size` is set (omitted inherits the parent Attachment size). Ordinary media children are `.child`; Kit `.overlay` is `attachment-media-overlay`. Nested style maps cover `with_stack_style`, `ShimmerStyle`, `separator_style`, and MessageScroller `with_*_style` / `with_jump_button_renderer`. Chat nodes use the same visual/layout style vocabulary as ordinary widgets. MessageScroller root `Styled` applies to the Kit widget; the host wrapper keeps viewport/box geometry. `jump-button-label` is the jump button tooltip; renderer `text` (Clojure `:label`) is Kit `Button::label`. `message-scroller` keeps host `MessageScrollerState` (tail follow on). Row identity is `id` or `idx:{n}`; prepend/append without `reset` needs a stable `id`. Rows and comparable layout snapshots update only when a new Clojure tree arrives; native scroll frames reuse them. Layout comparisons ignore generated callback IDs and text colors, so playback highlighting preserves measured heights. Changed rows remeasure individually; append/prepend also remeasures when a surviving row changed. Scroller rows are the static overlay subset plus this chat family. Clickable labels with a stable `id` queue their identity within the owning scroller and resolve `on-click` against the latest installed tree after pending renders and earlier callbacks finish. This keeps transcript word clicks valid during playback updates; a click is discarded if its scroller or label disappears. Give each transcript a distinct scroller `id`, and each word a unique `id` within it. `:scroll-to-item` / `:scroll-to-end` are Kit `scroll_to_item` / `scroll_to_end` (programmatic; omitted leaves native scroll; `:scroll-generation` re-applies the same target). An unresolved or rejected `:scroll-to-item` is not recorded as applied, so the same request can succeed after append/load. Remaining: Kit's arbitrary row renderer (`IntoElement` / stateful nodes).

`nav-stack` keeps host `NavStackState`. Clojure `value` is the page-id trail (root first); children are `nav-page` catalog templates. Omitted `value` is the first page id; only `[]` clears. An explicit trail with an unknown page id is rejected (native stack unchanged, host warning) rather than dropping unknown ids. The host diffs the last trail against the desired trail and the host-side forward branch (Kit-internal order, last = nearest) and returns a plan of Kit `push` / `pop` / `forward` / `pop_to_root` / `replace` steps. The longest matching active prefix is kept; Rebuild (`clear` + immediate pushes) is last resort (empty current, explicit `[]`, or a root id that cannot be `replace`d). Multi-step pops keep popped entities on the forward branch; restoring that same trail is the same number of `forward` calls. Intermediate plan steps use Immediate; the last step uses the node's `motion`. Growing by an id that matches the nearest forward entry is `forward` (restore the retained entity) unless `reuse-forward` is `false`, which forces a fresh `push` and discards the remainder of the forward branch. Push clears host forward when Kit does; replace preserves it. `replace-generation` (integer or string) requests a same-id Kit `replace()`: changing the token while the current `CljNavPage` entity stays the same creates a fresh `CljNavPage` and calls `replace()` with the node's motion; leaving it unchanged only `replace_live`s existing pages. The host binds the token to that entity (not the catalog page id) so a later navigation cannot apply a stale bump to a different history entry, including another instance of the same page id. Ordinary rerenders that keep the trail and token unchanged do not transfer the binding to the newly current entity; the first later token change on that entity rebinds, and only the following change may `replace()`. Setting `value` to just the root from depth > 2 is one `pop_to_root` (popped active entries join forward in Kit order). Each stack entry is a distinct `CljNavPage` entity instantiated from the catalog template (repeated ids are two history entries). Live cells on both the active trail and the forward branch are replaced with `Context::notify()` so an unchanged trail still picks up regenerated callback ids, including after a later `forward`. `on-forward-change` is Kit `forward_views()` as a JSON array of page ids, nearest first; it is deferred (`cx.defer_in`) so the callback cannot re-enter `export-tree` during `RootView::render`. Empty after first mount is not sent; a later Push/Rebuild that clears forward still notifies `[]`. Duplicate catalog template ids warn once (lookup uses the last template). `duration` is Kit `Transition` seconds only; `motion: immediate` skips animation. `item` is a host-evaluated recipe for Kit `NavStack::item` on the retained `NavPage` (`view()`, `index`, `phase`, `operation`, eased `progress`). It is not a Clojure callback (`export-tree` is not per-frame) and is not Kit's arbitrary `Fn(NavPage, &mut Window, &mut App) -> AnyElement`. `item: slide` and `transition-style: slide` are the showcase slide; a `match` object or array Styled-refines the same page (`left` / `opacity` number or `{from, to}` lerp by progress, plus the ordinary Styled vocabulary; recipe `shadow` / `strikethrough` are optional so a match arm can set `false` over a base `true`). A present `item` (including unknown names or `false` for a dropped Clojure fn) suppresses `transition-style`; it does not fall back to slide. Omitted both keeps Kit's default `NavPage` renderer. `overflow: hidden` / `overflow-hidden: true` clip; omitted does not. Pages cannot re-enter `RootView`; they paint the overlay static subset plus the chat family.

`otp-input` `:on-change` fires only when every cell is filled. `groups` is Kit `OtpInput::groups` (omit = Kit 2; `0` is forwarded so Kit `resolved_groups` can clamp to 1). `input` / `textarea` / `number-input` / `editor` chrome (`cleanable`, `appearance`, `bordered`, `focus-ring` / `focus_bordered`, `readonly`, `masked` / `mask-toggle`, `content-type`, string `prefix` / `suffix`, named `control-size` on Input) is forwarded. Input `:masked` resyncs when Clojure changes or `:mask-toggle` is removed. Nested prefix/suffix widgets and `context_menu` builders are not. `editor` is Kit `Editor` / `EditorState` (highlighter language, no LSP). Dock panel bodies and `nav-page` bodies are the static overlay subset plus `markdown`/`chart` / the chat family, not list/data-table/editor. `chart` kinds are Kit's: `line`, `bar` (including `:alignment left` horizontal bars), `area`, `pie`, `radar`, `candlestick`, `sankey`. Convenience helpers may simplify Kit; `ui/chart` must not hide Kit 0.6 builders or add limits Kit does not. Hover tooltips stay off unless `:interactive true`. Unspecified area series and pie slices keep Kit `chart_2` (area fill at 0.4 opacity). Radar `:content` paints ordinary clj-gpui widgets (badge, avatar, avatar-group, hover-card, pagination, progress-circle, shimmer, …), not only the static overlay subset. Horizontal bar default height grows with category count on both the RootView and Dock wrappers. Stacked bars are a story-only `Plot`, not a Kit widget; they are not wrapped.

`spinner`, `badge`, and `clipboard` are not GPUI Kit `Styled` types. The host wraps them in a `div` that receives the usual layout and visual keys (`width`, `height`, `size`, `flex`, `padding`, `bg`, …). `accordion` and `description-list` use the same outer-owns-layout pattern, but the wrapper defaults to `flex-none` and full width so crate `size_full()` cannot steal leftover column height. Inner chrome is not styled twice.

Keywords in the tree become JSON strings (`:semibold` → `"semibold"`).

Put `:theme` on **any** node. The host does not choose a theme on its own:

* `:system` (default if omitted) follows the OS appearance, including later changes, using GPUI Kit Default Light / Default Dark
* `:light` pins Default Light for that subtree
* `:dark` pins Default Dark for that subtree
* a **named palette** such as `"Tokyo Night"` or `:ayu-light` calls GPUI Kit `Theme::apply_config` with that [theme](https://gpui-kit.com)
* a **custom ThemeSet** registered from Clojure (or loaded from JSON) is also a name: the variant (`"Catppuccin Violet Dark"`) pins that config; the family (`"Catppuccin Violet"`) picks the light or dark member from OS appearance

The host matches names case-insensitively and treats `-` / `_` as spaces, so `:tokyo-night`, `"tokyo night"`, and `"Tokyo Night"` are the same palette. Clojure `gpui.theme` uses that same identity for `register!` / `unregister!` / `json-str`.

Lookup order (first match wins): Clojure `:themes` on the render response, then `CLJ_GPUI_THEMES`, then `./themes`, then bundled JSON, then ThemeRegistry (`Default Light` / `Default Dark`). JSON directories are cached by file mtime; a change on disk is picked up on the next lookup. Duplicate variant names are deterministic: first ThemeSet in the Clojure array, then JSON files in sorted path order.

Drop extra GPUI Kit theme-set JSON files in a `themes/` directory next to the process working directory, or in `CLJ_GPUI_THEMES`. Those override bundled names. Clojure-registered sets override JSON.

A nested `:theme` wraps that subtree during layout and paint so siblings keep their own theme. The footer / waiting state follow the **root** node's `:theme` (usually the `window`).

GPUI Kit's `Theme` is process-global. Nested scopes work because layout, prepaint, and paint of a subtree run synchronously and restore the previous theme before the sibling is drawn. A second window would share that global; clj-gpui is still one window. There is no headless GPUI fixture here that can paint two themed buttons without a real window, so sibling isolation is enforced in the host's `ThemeScope` and covered on the Clojure side by serialization tests.

Window chrome is Clojure-owned on a `window` node (the host still reads these keys from whatever node is the tree root):

* `:title` sets the native window title (default `clj-gpui`)
* `:chrome :dev` (default) shows the nREPL footer and the `gpui-fps` HUD; `:chrome :app` hides host chrome
* `:window-width` / `:window-height` resize the window when those values change in the tree. On `ui/window`, Clojure maps `:width` / `:height` to these keys so they are not layout. If the root is not a `window`, root `:width` / `:height` are still used when the `window-*` keys are omitted.

The size is applied when the tree’s requested size changes, not on every user drag.

`title-bar` is an additive v11 node backed by GPUI Kit `TitleBar`, with ordinary
`children` and the usual layout/style fields. If the initial root `window` has a
direct `title-bar` child, startup uses `TitleBar::window_options()` and preserves
the requested window bounds and native `title`. Windows without that direct child
keep the existing native titlebar options; `chrome` only controls the host HUD.

Optional `traffic-light-position: [x, y]` on that child decodes as two numbers in
pixels and overrides only Kit's `TitlebarOptions.traffic_light_position` (macOS).
Omitted or null keeps Kit's default. If multiple direct title bars are supplied,
the first selects the options; applications should use one. Titlebar selection
and traffic-light position are startup options, while the root `title` continues
to update through `window.set_window_title`. No protocol version bump is needed:
existing trees and fields are unchanged.

## GPUI Kit 0.7.0 additions

The wire protocol remains v11. New node kinds and optional properties are described in [the migration guide](gpui-kit-0.7.0-migration.md). Older hosts cannot render the new component kinds. Date-only callbacks retain their old shape; opt-in time values are ISO strings. Questionnaire events use string identities and structured answer snapshots. Token and Markdown ranges use UTF-8 bytes.

## GPUI Kit 0.9.0 additions

Protocol v11 gains `color-select`, `diff`, `speech-button`, `speech-waveform`, `speech-indicator`, and `resize-handle` nodes. New callbacks include `on-edits`, `on-token-hover`, `on-add-annotation`, and `on-speech`. Edit batches and their value change share a callback sequence. Editor decoration ranges and edit offsets use UTF-8 bytes; Diff line numbers are one-based. The [0.9 migration guide](gpui-kit-0.9.0-migration.md) specifies the options, event payloads, theme compatibility and platform requirements. Rebuild the host before using these additions.

## GPUI Kit 1.2.0 additions

Protocol v11 gains `grid-layout`, `grid-drag-handle`, and `live-region` nodes, plus `radial-bar` and `scatter` chart variants. New callbacks include `on-reorder`, `on-task-toggle`, `on-link-hover`, `on-text-click`, and `on-text-hover`. Multi-selection on `data-table`, `list`, and `tree` uses vector `value` and vector `on-change` payloads when `multiple` is true. Root windows accept `layout-direction`, `reduce-motion`, `popups-beyond-window`, and `window-menu`. See the [1.2.0 migration guide](gpui-kit-1.2.0-migration.md) for full details.
