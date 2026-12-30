# GPUI Kit 1.2.0

The host now uses GPUI Kit, Component, Base, assets, macros, and FPS **1.2.0**, built on official standalone **GPUI 0.3.0** (`gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `gpui_http_client = "=0.3.0"`). Rebuild and restart the native host. The changes are additive on protocol v11 and apply to both Clojure and ClojureScript; an older host cannot render the new node kinds.

The [Component](inventory/gpui-component-1.2.0.tsv) and [Base](inventory/gpui-base-1.2.0.tsv) source inventories record the 1.2.0 declarations compared against the 0.9.0 baseline.

## Runtime and dependency migration (0.9.0 → 1.2.0)

- **Official GPUI 0.3.0 backend**: `gpui-kit 1.0+` switched from `gpui-pre` snapshots to the official `gpui = "=0.3.0"` crates. The host's HTTP client now implements `gpui_kit::http_client::HttpClient` directly via `reqwest` (`host/src/http.rs`) instead of pinning `gpui-pre-reqwest-client`, so remote `Avatar` `:src` and `img` URLs continue to load without coupling to snapshot forks.
- **Async `open_window`**: `gpui_kit::open_window` returns a `Task` in 0.13+/1.x; the host detaches and logs errors on startup.
- **`chrono` → `jiff` 1.0**: Calendar, DatePicker, and TimeField switched upstream from `chrono` to `jiff::civil::{Date, Time, DateTime, Weekday}` and `jiff::tz::TimeZone`. ISO string wire formats are unchanged; Calendar and DatePicker also accept optional `:time-zone` (IANA name such as `"America/New_York"`, `"UTC"`, or `"system"`).
- **`ValueMapping` on Slider**: `SliderScale` is deprecated upstream in favor of `ValueMapping`; the host now configures `SliderState::mapping(ValueMapping::Logarithmic)` with zero deprecation warnings.
- **Blanket `IntoElement`**: GPUI 0.3.0 provides a blanket `impl<T: Element> IntoElement for T`; the host removed its redundant `IntoElement` impl for `ThemeScope`.

## Root window globals

`ui/window` accepts application-wide presentation preferences that synchronize with GPUI Kit globals and restore their defaults when omitted:

```clojure
(ui/window {:layout-direction :rtl           ;; :ltr (default), :rtl, :system, or BCP 47 locale
            :reduce-motion :reduce           ;; :system (default), :reduce, :allow
            :popups-beyond-window false      ;; default true
            :window-menu "Window"}           ;; macOS Window menu title
  ...)
```

## New widgets

### GridLayout & GridDragHandle

`ui/grid-layout` wraps Kit's draggable, resizable dashboard grid (`GridLayout` / `GridLayoutState`). Give it a stable `:id`. Each item carries zero-based cell coordinates (`:col`, `:row`), spans (`:col-span`, `:row-span`), optional bounds (`:min-col-span`, `:min-row-span`, `:max-col-span`, `:max-row-span`), `:locked`, `:drag-handle-only`, and a `:content` widget.

```clojure
(ui/grid-layout
 [{:id :revenue :col 0 :row 0 :col-span 6 :row-span 3
   :drag-handle-only true
   :content (ui/vstack
             (ui/grid-drag-handle (ui/label "Revenue"))
             (ui/label "$42,100"))}]
 {:id "dashboard" :columns 12 :row-height 40
  :compaction :vertical ;; :vertical (default), :horizontal, or :none
  :draggable true :resizable true :prevent-collision false :reflow 6
  :selected (:selected @state)
  :on-change #(swap! state assoc :areas %)
  :on-select #(swap! state assoc :selected %)})
```

- `ui/grid-drag-handle` automatically binds to the enclosing `grid-layout` item (or accepts explicit `:grid-id` and `:item-id`).
- `:on-change` receives the updated vector of area maps (`{:id :col :row :col-span :row-span :min-col-span :min-row-span :max-col-span :max-row-span :locked}`). Controlled updates via `:items` stay silent.
- `:on-select` receives the selected item's original Clojure id or `nil`.

### RadialBarChart & ScatterChart

Two new chart families join `ui/chart` (now nine total):

- `ui/radial-bar-chart` (or `(ui/chart :radial-bar ...)`): concentric radial progress rings. Points take `{:id :label :value :color?}`. Options: `:max`, `:inner-radius`, `:outer-radius`, `:start-angle` / `:end-angle` (radians), `:track` (default `true`), `:interactive`, `:appear`, `:appear-key`, `:accessibility-label`.
- `ui/scatter-chart` (or `(ui/chart :scatter ...)`): numeric X/Y scatter plots with optional multi-series (`:values` + `:series`). Points accept numeric `:x` and `:y` (alias for `:value`). Options: `:x-domain`, `:y-domain`, `:y-axis`, `:y-tick-format`, `:name`, `:stroke`, `:interactive`, `:appear`, `:appear-key`, `:accessibility-label`.

### LiveRegion

`ui/live-region` announces status updates to assistive technology without moving focus. Keep `:id` stable; polite by default, or pass `{:assertive true}` for urgent alerts.

```clojure
(ui/live-region (str "Saved " count " files") {:id "save-status"})
```

## Existing widget additions

- **Multi-selection (`ui/data-table`, `ui/list`, `ui/tree`)**: `:multiple true` enables native multi-selection (`SelectionEvents`). Pass a vector of original Clojure ids as `:selected`; `:on-change` receives the vector of selected ids. Controlled updates do not echo.
- **`ui/data-table`**: `:multi-sort true`, `:frozen-rows n`, `:scrollbar-mode :scrolling|:hover|:always`, column `:fixed :right` (or `:fixed-right true`), and `:accessibility-id`.
- **`ui/tabs`**: drag-reordering via `:on-reorder` (receives `{:from :to :from-id :to-id}` with restored Clojure ids) and per-tab `:context-menu`.
- **`ui/tree`**: per-row `:context-menu`.
- **`ui/settings`**: retained `SettingsState` with `:searchable` (default `true`), controlled `:query`, `:reveal-item`, and sidebar `SettingSection` headings via per-page `:section`.
- **`ui/dock`**: `:dock-options` adds `:bottom-dock-spans-sides`, `:center-emptiable`, `:center-min-size [w h]`, `:tab-variant`, `:collapsed-tab-bar-visible`, and `:split-divider-line-visible`.
- **`ui/diff`**: `:sticky-header`, `:split-ratio`, `:scrollbar-mode`, `:span-highlights` (`[{:path :side :line :span [start end] :bg :color :underline}]`), `:on-text-click`, and `:on-text-hover`.
- **`ui/editor` / `ui/textarea`**: `:match-brackets`, `:gutter-style` (`{:gap :line-number-color :active-line-number-color :line-number-font-family :line-number-font-size}`), and search `:regex` & `:whole-word`.
- **`ui/markdown` / `ui/html`**: `:raw-html`, `:on-task-toggle` (`{:checked :item-range :marker-range}`), and `:on-link-hover` (URL string or `nil`).
- **Charts**: `:accessibility-label` on all nine charts; `ui/pie-chart` `:inner-radius-ratio`; `ui/candlestick-chart` `:y-axis`, `:y-domain`, `:y-tick-count`, `:y-axis-label-placement`, `:y-tick-format`, and overlay `:series` lines.
- **Controls & accessibility**:
  - `ui/checkbox`: `:indeterminate`
  - `ui/toggle-group`: `:single true`, `:accessibility-label`, `:accessibility-id`
  - `ui/clipboard`: `:label`, `:accessibility-id`
  - `ui/kbd`: `(ui/kbd {:label "⌘K"})` custom label
  - `ui/label`: `:selectable`
  - `ui/number-input`: `:stepper false`, `:accessibility-id`
  - `ui/switch`: `:label-side :left|:right`, `:accessibility-id`
  - `ui/select` / `ui/combobox` / `ui/command`: `:highlight-matches`; `ui/select` / `ui/combobox`: `:variable-item-height`
  - `ui/field`: `:error`
  - `ui/notification`: `:closable`, `:timeout-ms`
  - `ui/title-bar`: `:window-controls`
  - `ui/sidebar-group`: `:suffix` widget
  - Popup menu items: `:danger true`; popup menus: `:accessibility-label`, `:accessibility-id`
  - `ui/message-scroller`: `:uniform-item-height`, `:alignment :top|:bottom`
  - `:accessibility-id` on `carousel`, `clipboard`, `color-picker`, `color-select`, `command`, `data-table`, `date-picker`, `editor`, `grid-layout`, `input-group`, `number-input`, `popup-menu`, `progress`, `progress-circle`, `select`, `slider`, `switch`, `table`, and `toggle-group`.

## Boundaries

The widgets gallery includes a **New in 1.2** page. Rust-only extension interfaces (`gpui_kit::driver`, custom `SpellChecker`/`LineDecorationProvider`/`SpacerProvider`/`EditorLineNumberRenderer` traits, custom `ValueMapping::Custom` closures, and `gpui-base`-only builders not re-exposed on `gpui-component` wrappers) remain outside the wire protocol. `gpui-shell`, `gpui-webview`, and the optional `gpui-fast` backend are not enabled in this host.
