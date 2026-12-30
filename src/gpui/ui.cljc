(ns gpui.ui
  "Public widget constructors for clj-gpui.

  These functions return ordinary Clojure maps. The native host
  translates that data into GPUI elements. Application logic stays
  in Clojure: atoms, functions, sequences, macros, and namespaces
  are the real Clojure runtime.

  At export, present nil ordinary boolean flags (such as :disabled)
  become false. Nullable overrides (such as :focus-ring) keep nil,
  and omitted keys keep their defaults. Other values are type errors;
  use boolean or a predicate for non-boolean truthy state."
  (:refer-clojure :exclude [list empty]))

(def protocol-version
  "Version of the Clojure↔host UI-tree protocol. Bump when the schema changes."
  11)

(def window-title
  "Default native window title when `ui/window` omits `:title`."
  "clj-gpui")

(def named-themes
  "GPUI Kit palette names the host ships (plus Default Light/Dark).

  Use the display string (`\"Tokyo Night\"`) or a kebab/underscore spelling
  (`:tokyo-night`) as `:theme`. See https://gpui-kit.com"
  ["Adventure"
   "Adventure Time"
   "Alduin"
   "Asciinema"
   "Aurora Light"
   "Ayu Dark"
   "Ayu Light"
   "Catppuccin Frappe"
   "Catppuccin Latte"
   "Catppuccin Macchiato"
   "Catppuccin Mocha"
   "Default Dark"
   "Default Light"
   "Everforest Dark"
   "Everforest Light"
   "Fahrenheit"
   "Flexoki Dark"
   "Flexoki Light"
   "Gruvbox Dark"
   "Gruvbox Light"
   "Harper"
   "Hybrid Dark"
   "Hybrid Light"
   "Jellybeans"
   "Kibble"
   "macOS Classic Dark"
   "macOS Classic Light"
   "Mellifluous Dark"
   "Mellifluous Light"
   "Molokai Dark"
   "Molokai Light"
   "Solarized Dark"
   "Solarized Light"
   "Spaceduck"
   "Tokyo Moon"
   "Tokyo Night"
   "Tokyo Storm"
   "Twilight"])

(def themes
  "Appearance keywords plus palettes *shipped* with clj-gpui.

  Custom ThemeSets from `(gpui.theme/register!)` or JSON directories are
  selected by the same `:theme` string, but they are not listed here."
  (into ["system" "light" "dark"] named-themes))

(def ^:const ratom-watch-key
  "Watch key installed by `watch!` / `ratom`. Stable even if this ns is renamed."
  :gpui.ratom/watch)

(defonce ^:private request-render-impl (atom nil))

(defn set-request-render!
  "Used by the runtime to install the host notification hook.
  Application code should call `request-render!` instead."
  [f]
  (reset! request-render-impl f)
  f)

(defn request-render!
  "Ask the native GPUI window to rerender from the current Clojure UI tree.

  Safe to call from a REPL after redefining functions. Changes to
  `gpui.ratom/atom` (and atoms passed through `watch!`) already call
  this automatically."
  []
  (when-let [f @request-render-impl]
    (f)))

(defn watch!
  "Attach GPUI rerendering to an existing Clojure atom.

  Prefer `gpui.ratom/atom` (typically required as `r/atom`) for new
  state. Use this when you already have a `clojure.core/atom`."
  [a]
  (add-watch a ratom-watch-key
             (fn [_ _ _ _]
               (request-render!)))
  a)

(defn ratom
  "Like `clojure.core/atom`, but GPUI rerenders when the value changes.

  Prefer requiring `[gpui.ratom :as r]` and writing `(r/atom 0)`."
  ([x]
   (watch! (atom x)))
  ([x & options]
   (watch! (apply atom x options))))

(defn ui-node?
  "True when `x` is a GPUI element map produced by this namespace."
  [x]
  (and (map? x) (contains? x :type)))

(defn- split-style-children
  [args]
  (if (and (seq args)
           (map? (first args))
           (not (ui-node? (first args))))
    [(first args) (rest args)]
    [{} args]))

(defn flatten-children
  "Normalize children so ordinary Clojure sequences work inside layouts.

  This is what makes `(map item-view items)`, `for`, `when`, and nested
  vectors compose without a custom list language."
  [xs]
  (into []
        (mapcat
         (fn [x]
           (cond
             (nil? x) []
             (false? x) []
             (ui-node? x) [x]
             (string? x) [{:type :label :text x}]
             (sequential? x) (flatten-children x)
             :else [{:type :label :text (str x)}]))
         xs)))

(defn wire-id
  "JSON-compatible identity for selected values.

  Keywords become their name (`:light` → `\"light\"`). Namespaced
  keywords keep the namespace (`:ui/dark` → `\"ui/dark\"`)."
  [x]
  (cond
    (nil? x) nil
    (keyword? x) (if-let [ns (namespace x)]
                   (str ns "/" (name x))
                   (name x))
    :else (str x)))

(defn- wire-selected
  "Single selected id, or a vector of ids for `:multiple` widgets."
  [value]
  (cond
    (nil? value) nil
    (and (sequential? value) (not (string? value))) (mapv wire-id value)
    :else (wire-id value)))

(defn option-identity
  "Original Clojure identity for an option, before `wire-id`."
  [x]
  (cond
    (nil? x) nil
    (map? x) (or (:id x) (:value x) (:label x) (:text x) (:title x))
    :else x))

(defn option-id-map
  "Map of wire id → original Clojure id.

  First option wins when two identities share a wire id (`:dark` and
  `\"dark\"` both become `\"dark\"`)."
  [xs]
  (reduce
   (fn [m x]
     (let [orig (option-identity x)
           wire (wire-id orig)]
       (if (or (nil? wire) (contains? m wire))
         m
         (assoc m wire orig))))
   {}
   (remove nil? xs)))

(defn resolve-option-id
  "Restore the original Clojure id for a host callback value.

  Vectors (accordion `:multiple`) are mapped element-wise. Unknown
  wire ids are returned as received. `nil` stays `nil`."
  [id-map wire-value]
  (cond
    (nil? wire-value) nil
    (sequential? wire-value) (mapv #(resolve-option-id id-map %) wire-value)
    :else (get id-map
               (if (string? wire-value)
                 wire-value
                 (wire-id wire-value))
               wire-value)))

(defn format-option-id
  "Display string for a callback id, including nested menu/command paths.

  Flat keywords use `name`. A path vector `[group leaf]` joins with `/`.
  `nil` stays `nil` so callers can supply a fallback with `or`. Do not
  call `clojure.core/name` on the payload: grouped Command / menu
  callbacks are vectors, and `name` throws ClassCastException."
  [id]
  (cond
    (nil? id) nil
    (and (sequential? id) (not (string? id)))
    (let [parts (keep format-option-id id)]
      (when (seq parts)
        (apply str (interpose "/" parts))))
    #?(:clj (instance? clojure.lang.Named id)
       :cljs (satisfies? INamed id)) (name id)
    :else (str id)))

(defn- wrap-option-callback
  [on-change xs]
  (if (fn? on-change)
    (let [id-map (option-id-map xs)]
      (fn [wire-value]
        (on-change (resolve-option-id id-map wire-value))))
    on-change))

(defn- table-payload-id
  [m k]
  (or (get m k) (get m (name k))))

(defn- wrap-table-callback
  "Restore row and column ids from separate namespaces.

  Rows and columns can share a wire string (`:lang` vs `\"lang\"`)
  without colliding. Cell payloads are `{:row … :col …}`. When
  `multiple?` is true, sequential payloads are vectors of row ids.
  Export dumps are not wrapped — they are headers/rows text."
  ([on-change rows columns]
   (wrap-table-callback on-change rows columns false))
  ([on-change rows columns multiple?]
   (if (fn? on-change)
     (let [row-id-map (option-id-map rows)
           col-id-map (option-id-map columns)]
       (fn [wire-value]
         (on-change
          (cond
            (and multiple? (sequential? wire-value) (not (string? wire-value)))
            (mapv #(resolve-option-id row-id-map %) wire-value)
            (map? wire-value)
            (let [row (table-payload-id wire-value :row)
                  col (table-payload-id wire-value :col)]
              (if (some? col)
                {:row (resolve-option-id row-id-map row)
                 :col (resolve-option-id col-id-map col)}
                (resolve-option-id row-id-map
                                   (or row (table-payload-id wire-value :id)))))
            (and (sequential? wire-value)
                 (not (string? wire-value))
                 (= 2 (count wire-value)))
            {:row (resolve-option-id row-id-map (first wire-value))
             :col (resolve-option-id col-id-map (second wire-value))}
            :else (resolve-option-id row-id-map wire-value)))))
     on-change)))

(defn- wrap-sort-callback
  "Restore the original Clojure column id for Kit `perform_sort`."
  [on-sort columns]
  (if (fn? on-sort)
    (let [col-id-map (option-id-map columns)]
      (fn [wire-value]
        (on-sort
         (if (map? wire-value)
           {:id (resolve-option-id col-id-map
                                   (or (table-payload-id wire-value :id)
                                       (table-payload-id wire-value :column)))
            :sort (or (table-payload-id wire-value :sort) "default")}
           wire-value))))
    on-sort))

(defn- with-table-callbacks
  [opts rows columns ks]
  (let [multiple? (true? (:multiple opts))]
    (reduce (fn [m k]
              (let [f (get m k)]
                (cond-> m
                  (fn? f) (assoc k (wrap-table-callback f rows columns
                                                        (and multiple? (= k :on-change)))))))
            opts
            ks)))

(defn- wire-table-selected
  "Row id string, or a cell map / `[row col]`. Maps are not `str`d."
  [value]
  (cond
    (nil? value) nil
    (map? value)
    (let [row (or (:row value) (:id value))
          col (or (:col value) (:column value))]
      (if (some? col)
        {:row (wire-id row) :col (wire-id col)}
        (wire-id row)))
    (and (sequential? value) (not (string? value)))
    (if (= 2 (count value))
      [(wire-id (first value)) (wire-id (second value))]
      (mapv wire-id value))
    :else (wire-id value)))

(defn- with-id-callbacks
  "Restore original Clojure ids for the given option callbacks."
  [opts xs ks]
  (reduce (fn [m k]
            (let [f (get m k)]
              (cond-> m
                (fn? f) (assoc k (wrap-option-callback f xs)))))
          opts
          ks))

(defn- with-option-callback
  [opts xs]
  (with-id-callbacks opts xs [:on-change]))

(def ^:private settings-field-variants
  #{:switch :checkbox :number :dropdown :select :input
    "switch" "checkbox" "number" "dropdown" "select" "input"})

(defn- settings-field-row?
  [row]
  (and (map? row) (contains? settings-field-variants (:variant row))))

(defn- settings-group-row?
  "Nested `:items` without a field `:variant` is a group wrapper.

  A `:variant :dropdown` / `:select` field also has option `:items`."
  [row]
  (and (map? row) (seq (:items row)) (not (settings-field-row? row))))

(defn- flatten-settings-fields
  "Pages may be a flat field list or groups with nested `:items`."
  [pages]
  (mapcat
   (fn [page]
     (let [rows (or (and (map? page) (:items page)) [])]
       (mapcat
        (fn [row]
          (if (settings-group-row? row)
            (or (:items row) [])
            [row]))
        rows)))
   pages))

(defn- settings-callback-identities
  "Page ids, field ids, and dropdown option ids for callback restore."
  [pages]
  (let [fields (flatten-settings-fields pages)
        options (mapcat #(when (map? %) (or (:items %) [])) fields)]
    (concat pages fields options)))

(defn- wrap-settings-callback
  "Restore original Clojure field ids from `{:id … :value …}` payloads."
  [on-change pages]
  (if (fn? on-change)
    (let [id-map (option-id-map (settings-callback-identities pages))]
      (fn [payload]
        (let [wire (if (map? payload) (:id payload) payload)
              value (if (map? payload) (:value payload) payload)]
          (on-change {:id (resolve-option-id id-map wire)
                      :value (resolve-option-id id-map value)}))))
    on-change))

(declare option-items)

(defn- chart-label-line
  [line]
  (if (map? line)
    (cond-> {:text (str (or (:text line) (:label line) ""))}
      (some? (:color line)) (assoc :color (str (:color line)))
      (some? (:font-size line)) (assoc :font-size (:font-size line)))
    {:text (str line)}))

(defn- chart-fill-color
  [c]
  (if (keyword? c) (name c) (str c)))

(defn- chart-fill-stop
  [stop]
  (if (map? stop)
    (cond-> stop
      (some? (:color stop)) (update :color chart-fill-color))
    stop))

(defn- chart-fill
  "Pass a hex string through. Keep a BarChart fill map (`:color` or
  exactly two `:stops` plus `:space` / optional bar-local `:angle`)
  instead of `str` of the map. `:space :chart` drops `:angle` (the
  host always uses the alignment axis)."
  [fill]
  (cond
    (string? fill) fill
    (keyword? fill) (name fill)
    (map? fill)
    (let [fill (cond-> fill
                 (some? (:color fill)) (update :color chart-fill-color)
                 (keyword? (:space fill)) (update :space name)
                 (seq (:stops fill)) (update :stops (fn [stops] (mapv chart-fill-stop stops))))]
      (if (= "chart" (:space fill))
        (dissoc fill :angle)
        fill))
    (some? fill) (str fill)
    :else fill))

(defn- boolean-state
  "Explicit controlled state: nil means false; all other values retain their
  type so typed export validation can diagnose invalid non-boolean values."
  [value]
  (if (nil? value) false value))

(defn option-item
  "Normalize a select/radio/tab/breadcrumb/accordion item to a map.

  Strings and keywords become `{:id … :label …}`. Maps keep `:id`,
  `:label` / `:text`, `:disabled`, `:display` (select trigger copy, or
  a bar-chart label), `:on-click`, and `:content`. `:icon-svg` is inline
  UTF-8 SVG content. Sidebar rows also accept container `:style` and
  text-only `:label-style`. Nested `:items`
  are menu submenus, tree children, or Select `SelectGroup` sections.
  Chart items also keep `:fill` (hex or a bar fill map), `:stroke`,
  `:stroke-style`, `:inner-radius`, `:outer-radius`, and `:label-lines`.
  Command items may set `:keywords`."
  [x]
  (cond
    (nil? x) nil
    (map? x)
    (let [value (if (and (contains? x :y) (not (contains? x :value)))
                  (:y x)
                  (:value x))
          scalar-value? (or (nil? value)
                            (string? value)
                            (not (sequential? value)))
          id (or (:id x) (when scalar-value? value) (:label x) (:text x))
          label (or (:label x) (:text x) (:id x) (when scalar-value? value))
          content (:content x)]
      (cond-> {:id (wire-id id)
               :label (when (some? label) (str label))}
        (and (some? value) scalar-value?) (assoc :text (str value))
        (contains? x :tooltip-title) (assoc :tooltip-title (:tooltip-title x))
        (contains? x :tooltip-value) (assoc :tooltip-value (:tooltip-value x))
        (contains? x :tooltip-value-color) (assoc :tooltip-value-color (:tooltip-value-color x))
        (contains? x :tooltip-content) (assoc :tooltip-content (:tooltip-content x))
        (contains? x :label-color) (assoc :label-color (:label-color x))
        (contains? x :accessibility-label) (assoc :accessibility-label (:accessibility-label x))
        (contains? x :text) (assoc :text (str (:text x)))
        (contains? x :disabled) (assoc :disabled (boolean-state (:disabled x)))
        (contains? x :separator) (assoc :separator (boolean-state (:separator x)))
        (contains? x :expanded) (assoc :expanded (boolean-state (:expanded x)))
        (and (some? (:display x)) (not (ui-node? (:display x)))) (assoc :display (str (:display x)))
        (ui-node? (:display x)) (assoc :display-content (:display x))
        (seq (:children x)) (assoc :children (flatten-children (:children x)))
        (map? (:title-style x)) (assoc :title-style (:title-style x))
        (map? (:content-style x)) (assoc :content-style (:content-style x))
        (map? (:hover-style x)) (assoc :hover-style (:hover-style x))
        (contains? x :default-open) (assoc :default-open (:default-open x))
        (contains? x :click-to-open) (assoc :click-to-open (:click-to-open x))
        (contains? x :click-to-toggle) (assoc :click-to-toggle (:click-to-toggle x))
        (contains? x :href) (assoc :href (:href x))
        (contains? x :description) (assoc :description (:description x))
        (contains? x :resettable) (assoc :resettable (:resettable x))
        (contains? x :dirty) (assoc :dirty (:dirty x))
        (contains? x :scrollable) (assoc :scrollable (:scrollable x))
        (contains? x :orientation) (assoc :orientation (:orientation x))
        (contains? x :default-value) (assoc :default-value (:default-value x))
        (fn? (:on-reset x)) (assoc :on-reset (:on-reset x))
        (contains? x :title-bar) (assoc :title-bar (:title-bar x))
        (contains? x :inner-padding) (assoc :inner-padding (:inner-padding x))
        (contains? x :closable) (assoc :closable (:closable x))
        (contains? x :zoomable) (assoc :zoomable (:zoomable x))
        (contains? x :visible) (assoc :visible (:visible x))
        (contains? x :tab-name) (assoc :tab-name (:tab-name x))
        (contains? x :zoom-control) (assoc :zoom-control (:zoom-control x))
        (contains? x :suffix) (assoc :suffix (:suffix x))
        (ui-node? (:header x)) (assoc :header (:header x))
        (ui-node? (:footer x)) (assoc :footer (:footer x))
        (fn? (:on-click x)) (assoc :on-click (:on-click x))
        (ui-node? content) (assoc :content content)
        (and (some? content) (not (ui-node? content)))
        (assoc :content (first (flatten-children [content])))
        (contains? x :checked) (assoc :checked (:checked x))
        (some? (:height x)) (assoc :height (:height x))
        (some? (:side x)) (assoc :side (if (keyword? (:side x)) (name (:side x)) (str (:side x))))
        (some? (:variant x)) (assoc :variant (if (keyword? (:variant x))
                                               (name (:variant x))
                                               (str (:variant x))))
        (some? (:min x)) (assoc :min (:min x))
        (some? (:max x)) (assoc :max (:max x))
        (some? (:step x)) (assoc :step (:step x))
        (some? (:color x)) (assoc :color (str (:color x)))
        (some? (:stroke x)) (assoc :stroke (str (:stroke x)))
        (some? (:fill x)) (assoc :fill (chart-fill (:fill x)))
        (some? (:inner-radius x)) (assoc :inner-radius (:inner-radius x))
        (some? (:outer-radius x)) (assoc :outer-radius (:outer-radius x))
        (some? (:stroke-style x)) (assoc :stroke-style (if (keyword? (:stroke-style x))
                                                         (name (:stroke-style x))
                                                         (str (:stroke-style x))))
        (seq (:label-lines x)) (assoc :label-lines (mapv chart-label-line (:label-lines x)))
        (sequential? (:values x)) (assoc :values (vec (:values x)))
        (some? (:open x)) (assoc :open (:open x))
        (some? (:high x)) (assoc :high (:high x))
        (some? (:low x)) (assoc :low (:low x))
        (some? (:close x)) (assoc :close (:close x))
        (some? (:x x)) (assoc :x (:x x))
        (some? (:col x)) (assoc :col (:col x))
        (some? (:row x)) (assoc :row (:row x))
        (some? (:col-span x)) (assoc :col-span (:col-span x))
        (some? (:row-span x)) (assoc :row-span (:row-span x))
        (some? (:min-col-span x)) (assoc :min-col-span (:min-col-span x))
        (some? (:min-row-span x)) (assoc :min-row-span (:min-row-span x))
        (some? (:max-col-span x)) (assoc :max-col-span (:max-col-span x))
        (some? (:max-row-span x)) (assoc :max-row-span (:max-row-span x))
        (contains? x :locked) (assoc :locked (:locked x))
        (contains? x :drag-handle-only) (assoc :drag-handle-only (:drag-handle-only x))
        (contains? x :danger) (assoc :danger (:danger x))
        (some? (:section x)) (assoc :section (str (:section x)))
        (some? (:source x)) (assoc :source (wire-id (:source x)))
        (some? (:source-range x)) (assoc :source-range (vec (:source-range x)))
        (some? (:source-pattern x)) (assoc :source-pattern (str (:source-pattern x)))
        (some? (:baseline x)) (assoc :baseline (:baseline x))
        (some? (:target x)) (assoc :target (wire-id (:target x)))
        (some? (:icon x)) (assoc :icon (wire-id (:icon x)))
        (some? (:icon-svg x)) (assoc :icon-svg (str (:icon-svg x)))
        (map? (:style x)) (assoc :style (:style x))
        (map? (:label-style x)) (assoc :label-style (:label-style x))
        (seq (:keywords x)) (assoc :keywords
                                   (mapv (fn [k]
                                           (if (keyword? k) (wire-id k) (str k)))
                                         (:keywords x)))
        (seq (:items x)) (assoc :items (option-items (:items x)))
        (number? value) (assoc :value value)
        (and (sequential? value) (not (string? value))) (assoc :value (vec value))
        (and (contains? x :id) (contains? x :value)
             (not (number? value))
             (not (and (sequential? value) (not (string? value)))))
        (assoc :value value)))
    (keyword? x) {:id (wire-id x) :label (name x)}
    :else {:id (str x) :label (str x)}))

(defn option-items
  "Normalize a collection of option/item values, dropping nils."
  [xs]
  (into [] (keep option-item) xs))

(defn- named-size?
  [size]
  (or (keyword? size) (string? size)))

(defn- apply-control-size
  "Keyword/string `:size` becomes wire `:control-size` so pixel `:size` stays numeric."
  [opts]
  (let [size (:size opts)]
    (if (named-size? size)
      (-> opts
          (dissoc :size)
          (assoc :control-size (name size)))
      opts)))

(defn- rewrite-open
  "Clojure `:open?` becomes wire `:open` (boolean)."
  [opts]
  (if (contains? opts :open?)
    (-> opts (dissoc :open?) (assoc :open (boolean-state (:open? opts))))
    opts))

(defn- rewrite-selected
  "`:selected` is an alias for `:value` on list/table/tree/command."
  [opts]
  (cond-> (or opts {})
    (and (contains? opts :selected) (not (contains? opts :value)))
    (-> (dissoc :selected) (assoc :value (:selected opts)))
    (contains? opts :selected) (dissoc :selected)))

(defn flatten-tree-items
  "Depth-first flattening of nested `:items` (menus, trees) for id maps.

  Parents are included: tree nodes and menu items with submenus are
  selectable. Select / Combobox `SelectGroup` wrappers are not — use
  `selectable-option-leaves` for those callbacks."
  [xs]
  (into []
        (mapcat (fn [x]
                  (let [kids (when (map? x) (:items x))]
                    (cons x (flatten-tree-items (or kids []))))))
        (remove nil? xs)))

(defn selectable-option-leaves
  "Selectable option identities for Select / Combobox callback restore.

  Top-level flat options are kept. A map with nested `:items` is a Kit
  `SelectGroup` wrapper (section title), not a value: walk its children
  and skip the wrapper so a group label cannot shadow a leaf id that
  shares a wire representation (`{:label \"clj\" :items [{:id :clj …}]}`)."
  [xs]
  (into []
        (mapcat (fn [x]
                  (cond
                    (nil? x) []
                    (and (map? x) (seq (:items x)))
                    (selectable-option-leaves (:items x))
                    :else [x])))
        xs))

(defn- with-nested-option-callback
  [opts xs]
  (with-option-callback opts (flatten-tree-items xs)))

(defn- with-selectable-option-callbacks
  [opts xs ks]
  (with-id-callbacks opts (selectable-option-leaves xs) ks))

(defn- merge-widget
  [base opts]
  (merge base (apply-control-size (or opts {}))))

(defn- field-opts
  "Shared keyword rewrites for text fields. `:icon` is an Input/Number
  prefix when `:prefix` is omitted."
  [opts]
  (cond-> (apply-control-size (or opts {}))
    (keyword? (:content-type opts)) (update :content-type name)
    (keyword? (:icon opts)) (update :icon wire-id)
    (keyword? (:prefix opts)) (update :prefix name)
    (keyword? (:suffix opts)) (update :suffix name)))

(defn label
  "A text label (Kit `Label`). Optional style map uses GPUI-oriented keys,
  not CSS.

  `:truncate true` is GPUI `truncate()`: no wrap, clip overflow, and an
  ellipsis at the end. That is layout clip, not a guessed character
  count. `:whitespace :nowrap` and `:text-overflow` (`:ellipsis`,
  `:ellipsis-start`, `:ellipsis-middle`) are the same GPUI text styles
  separately. `:overflow :hidden` / `:overflow-hidden true` clip the
  box. `:line-clamp n` forwards GPUI's line limit; the pinned GPUI version
  does not cap the total when text contains explicit newlines (see
  docs/rendering-boundaries.md). A StatusBar region already
  clips; put `:truncate true` (and `:flex 1` when the text should fill
  leftover width) on the label or shimmer. `:flex 1` with truncate
  shrinks on the width axis (`min_w_0`) and keeps line height — it does
  not also `min_h_0`, which would collapse an auto-height row to empty.

  Kit extras: `:secondary` is muted trailing text, `:masked true` paints
  bullets, `:highlights` is the search string (`:highlights-match
  :prefix` or `:full`, default full). Kit masks both primary and secondary
  text and skips highlights while masked; revealing the label restores
  secondary styling and search highlights.

  (ui/label \"Hello\")
  (ui/label \"Hello\" {:font-size 20 :font-weight :bold})
  (ui/label \"todos\" {:font-family \".SystemUIFont\" :font-weight :light})
  (ui/label title {:on-click #(enter item) :on-double-click #(start-edit item)})
  (ui/label path {:flex 1 :truncate true})
  (ui/label path {:width 220 :text-overflow :ellipsis-middle})
  (ui/label \"Ada\" {:secondary \"Lovelace\"})"
  ([text]
   {:type :label :text (str text)})
  ([text style]
   (merge {:type :label :text (str text)} style)))

(defn- custom-variant-map
  "Kit `ButtonCustomVariant` fields only. Nested so hex `:color` cannot
  become host text color."
  [m]
  (when (map? m)
    (cond-> {}
      (contains? m :color) (assoc :color (some-> (:color m) str))
      (contains? m :foreground) (assoc :foreground (some-> (:foreground m) str))
      (contains? m :hover) (assoc :hover (some-> (:hover m) str))
      (contains? m :active) (assoc :active (some-> (:active m) str))
      (contains? m :shadow) (assoc :shadow (:shadow m)))))

(defn- button-style
  "Named `:size` becomes `:control-size`. `:caret` is Kit `dropdown_caret`.
  Explicit `:dropdown-caret` wins; `:caret` is always dropped so Serde
  does not see two names for the same field. Nested `:custom-variant`
  is kept off the host `:color` key."
  [style]
  (let [style (apply-control-size (or style {}))
        has-caret? (contains? style :caret)
        caret (:caret style)
        custom (:custom-variant style)
        style (dissoc style :caret :custom-variant)]
    (cond-> style
      (and has-caret? (not (contains? style :dropdown-caret)))
      (assoc :dropdown-caret caret)
      (map? custom) (assoc :custom-variant (custom-variant-map custom)))))

(defn button
  "A clickable button. `on-click` is a real Clojure function (often `#()`).
  Named `:size` becomes `:control-size`. `:selected` is Kit Selectable
  chrome (not list selection). `:variant` is Kit ButtonVariants:
  `:primary`, `:secondary`, `:danger`, `:warning`, `:success`, `:info`,
  `:ghost`, `:link`, `:text`. `:outline` is a separate look.

  `:loading` is Kit `Button::loading` (inert, keeps its look). `:icon`
  is any bundled Lucide kebab name (empty `:text` is icon-button mode),
  or `:icon-svg` is inline UTF-8 SVG content. `:tooltip` is Kit
  `Button::tooltip` (not the generic wrapper); `:tooltip-placement` may
  be `:top`, `:right`, `:bottom`, or `:left` and invalid/omitted values
  retain Kit's placement policy. `:rounded` is
  `:none` / `:small` / `:medium` / `:large` or a pixel number.
  `:dropdown-caret` (`:caret`) shows a caret. Explicit `:dropdown-caret`
  wins; `:caret` is never on the wire. `:toggled` is assistive
  pressed state. `:tab-index` (omit = 0) and `:tab-stop` (omit = true)
  are Kit tab order. `:accessibility-label` / `:id` / `:role` forward
  to Kit a11y. `:loading-icon` is a kebab name (omit = Kit spinner).
  `:variant :custom` plus nested `:custom-variant` is Kit
  `ButtonCustomVariant` (`:color` / `:foreground` / `:hover` / `:active`
  / `:shadow`). Nested hex `:color` is not host text color. A fourth and
  later argument renders custom content inside the native button; use an
  empty text label plus `:accessibility-label` when the children provide all
  visible content.

  (ui/button \"+\" #(swap! count inc))
  (ui/button \"Save\" save! {:primary true})
  (ui/button \"Warn\" {:variant :warning :size :small})
  (ui/button \"More\" {:icon :chevron-down :dropdown-caret true})
  (ui/button \"\" play! {:accessibility-label \"Play episode\"}
    (ui/icon :play) (ui/progress 40 {:width 36}) (ui/label \"9m\"))
  (ui/button \"Delete\" delete! {:variant :custom
                                 :custom-variant {:color \"#b91c1c\"
                                                  :foreground \"#f8fafc\"
                                                  :hover \"#991b1b\"
                                                  :active \"#7f1d1d\"
                                                  :shadow true}})"
  ([text]
   {:type :button :text (str text)})
  ([text on-click]
   (if (map? on-click)
     (merge {:type :button :text (str text)} (button-style on-click))
     {:type :button :text (str text) :on-click on-click}))
  ([text on-click style]
   (merge {:type :button :text (str text) :on-click on-click}
          (button-style (or style {}))))
  ([text on-click style & children]
   (assoc (merge {:type :button :text (str text) :on-click on-click}
                 (button-style (or style {})))
          :children (flatten-children children))))

(defn window
  "Native window. Return this from `app`. Only one makes sense.

  `:title` is the OS window title (default `clj-gpui`).
  `:chrome :dev` (default) shows the nREPL footer and the `gpui-fps`
  HUD; `:chrome :app` hides host chrome. The packaged `gpui.prod`
  runtime always uses app chrome, regardless of this development setting.
  `:width` / `:height` are the native window size in pixels
  (`:window-width` / `:window-height` are accepted as aliases).
  Those size keys are not layout: children fill the window.
  A direct `title-bar` child in the initial tree opts into GPUI Kit's
  custom native titlebar. `:chrome` only controls the development HUD.

  `:on-missing-glyphs` opts into application-wide font diagnostics. The
  callback receives a vector of maps with `:grapheme` (the whole Unicode
  cluster) and `:font-class` (`\"proportional\"` or `\"monospace\"`).
  Reports mean all available fallback fonts were exhausted; they do not
  identify a widget or requested font. Delivery is asynchronous, deduplicated
  and best effort (at most 1024 pending reports). Omit or set nil to disable.
  Ordinary rerenders retain the subscription; re-enabling starts a new
  reporting session. See docs/font-diagnostics.md for an example.
  In GPUI 0.3.6, reports come from Linux's Cosmic Text backend.
  macOS and Windows DirectWrite do not emit them.

  `:theme` may live here (default for the window and the footer) or on
  any nested node, so different parts of the app can use different themes.
  Appearance is `:system` (follow the OS), `:light`, or `:dark`. A named
  GPUI Kit palette is a string such as `\"Tokyo Night\"` (kebab
  `:tokyo-night` is the same name). Custom ThemeSets registered with
  `gpui.theme/register!` are also names. See `themes` / `named-themes`.

  (ui/window
    {:title \"Todos\" :chrome :app :width 640 :height 820 :theme \"Tokyo Night\"}
    (ui/vstack {:gap 8 :padding 16}
      (ui/label \"Hello\")
      (map item-view items)))"
  [& args]
  (let [[style children] (split-style-children args)
        title (:title style)
        chrome (:chrome style)
        width (or (:window-width style) (:width style))
        height (or (:window-height style) (:height style))
        node (-> style
                 (dissoc :title :chrome :width :height :window-width :window-height)
                 (assoc :type :window :children (flatten-children children)))]
    (cond-> node
      title (assoc :title (str title))
      (some? chrome) (assoc :chrome chrome)
      (some? width) (assoc :window-width width)
      (some? height) (assoc :window-height height))))

(defn title-bar
  "GPUI Kit TitleBar with ordinary children and an optional style map.

  Place this directly inside `ui/window` in the initial tree to use Kit's
  unified titlebar, native window controls, dragging, and double-click
  behavior. Ordinary layout/style keys refine Kit's own styling.
  Kit reserves space for macOS traffic lights by default; overriding
  `:padding` also overrides that space.

  Optional `:traffic-light-position [x y]` sets the macOS traffic-light
  position in pixels. Omission keeps Kit's default. Native titlebar
  selection and this position are chosen at startup; restart to change them.
  The window's `:title` remains the native title and may change live.
  If rendering fails, the host keeps a titlebar above the error content so
  native window controls do not cover the diagnostic message.

  (ui/title-bar (ui/label \"My app\"))
  (ui/title-bar {:height 56 :traffic-light-position [10 19]}
    (ui/label \"My app\"))"
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc style :type :title-bar :children (flatten-children children))))

(defn vstack
  "Vertical stack. An optional leading map is treated as layout/style.

  `:theme :system`, `:light`, or `:dark` is appearance, not window chrome.
  A named GPUI Kit palette (`\"Tokyo Night\"`, `:ayu-light`) is also
  a style, as is a custom ThemeSet registered with `gpui.theme/register!`.
  It can sit on this stack, on `ui/window`, or on any other node.
  `:system` (the default when omitted) follows the OS appearance.

  (ui/vstack {:theme \"Tokyo Night\" :gap 8 :padding 16}
    (ui/label \"Hello\")
    (map item-view items))"
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc style :type :vstack :children (flatten-children children))))

(defn hstack
  "Horizontal stack. Same optional style map convention as `vstack`.
  Use `:align :stretch` for columns that fill the stack's height, such as
  a sidebar beside an independently scrolling content pane.
  `:flex-wrap \"wrap\"` wraps children at the available width."
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc style :type :hstack :children (flatten-children children))))

(defn spacer
  "Flexible space, or a gap of `size` pixels when given a number."
  ([]
   {:type :spacer :flex 1})
  ([size]
   (if (map? size)
     (merge {:type :spacer :flex 1} size)
     {:type :spacer :size size})))

(defn checkbox
  "A checkbox. `on-click` is a 0-arg Clojure function; toggle the atom yourself.

  `:shape :circle` paints a round toggle instead of Kit's square.
  Kit chrome (square only): `:tooltip` is native `Checkbox::tooltip`
  (not the generic wrapper), `:accessibility-label`, `:role`,
  `:tab-index` (omit = 0), `:tab-stop` (omit = true).

  (ui/checkbox (:done item) #(swap! state update-in [:items i :done] not) \"Done\")
  (ui/checkbox done toggle {:shape :circle})"
  ([checked on-click]
   {:type :checkbox :checked (boolean-state checked) :on-click on-click})
  ([checked on-click label-or-style]
   (if (map? label-or-style)
     (merge {:type :checkbox :checked (boolean-state checked) :on-click on-click}
            label-or-style)
     {:type :checkbox
      :checked (boolean-state checked)
      :text (some-> label-or-style str)
      :on-click on-click}))
  ([checked on-click label style]
   (merge {:type :checkbox
           :checked (boolean-state checked)
           :text (some-> label str)
           :on-click on-click}
          style)))

(defn scroll
  "Scroll container. Fills leftover height in a flex parent.

  Give it a `:height` (pixels) for a fixed viewport instead. `:flex 1`
  is implied when `:height` is omitted; passing it is still fine.
  `:width` constrains the viewport (not the overflowing content).
  `:size` is a square viewport, same as on other nodes.

  Scrollbars overlay the viewport edge. Use `:padding` here to inset the
  content while keeping the scrollbar at the region's edge, rather than
  putting the scroll container inside a padded parent."
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc style :type :scroll :children (flatten-children children))))

(defn virtual-scroll
  "Variable-height scroll container that lays out only visible rows and a
  small buffer. Each direct child is a row and needs a stable `:id`.
  `:row-height` is an estimate in pixels (default 160), replaced by the
  actual measured height as rows become visible. It keeps scrollbar and
  fast wheel movement proportional without laying out the entire list.

  Fills leftover height; `:height` sets a fixed viewport. Supports `:padding`,
  `:gap`, and `:scrollbar false`. `:scroll-to-item` accepts a row id or index;
  `:scroll-generation` reapplies that target after manual scrolling.
  Changing the row identities resets the list; paint-only updates keep it.

  Rows accept ordinary widgets, including inputs, editors, lists and tables.
  Initialized controls retain their native state offscreen until their nodes
  leave the tree. Stacks and labels support `:on-click`, including clicks on
  padding. Give clickable nodes and stateful controls stable ids."
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc style :type :virtual-scroll :children (flatten-children children))))

(defn input
  "Single-line text input rendered with GPUI Kit's Input.

  `on-change` and `:on-submit` receive the current string. Prefer a
  stable `:id` so typed text survives layout shifts. `:focus true`
  requests keyboard focus. `:on-blur` gets the string; `:on-escape`
  is 0-arg.

  Kit chrome: `:cleanable`, `:appearance`, `:bordered`, `:focus-ring`
  (Kit `focus_bordered`; omit = Kit true), `:readonly`, `:masked`
  (InputState bullets; applied when the Clojure value changes or when
  `:mask-toggle` is removed), `:mask-toggle` (show/hide button),
  `:content-type` (`:password`, `:email`, … — autofill hint, not
  masking), `:prefix` / `:suffix` strings or widgets, `:icon` as the prefix when
  `:prefix` is omitted, named `:size` (`Input::with_size`),
  `:accessibility-label`, `:role`, and `:tab-index`. `:context-menu`
  accepts native menu item maps. `:on-paste` receives text and typed clipboard
  entries; `:paste-policy` is `:consume` or `:consume-non-text` to intercept.

  (ui/input draft
            {:id \"new-todo\"
             :placeholder \"What needs to be done?\"
             :on-change #(swap! !state assoc :draft %)
             :on-submit add-todo})
  (ui/input secret
            {:id \"password\"
             :masked true
             :mask-toggle true
             :content-type :password
             :placeholder \"Password\"})
  (ui/input amount {:prefix \"$\" :suffix \"USD\" :cleanable true})
  (ui/input draft
            {:id \"edit-1\"
             :focus true
             :on-submit save
             :on-blur save
             :on-escape cancel})"
  ([value]
   {:type :input :text (str (or value ""))})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge {:type :input :text (str (or value ""))} (field-opts on-change-or-opts))
     {:type :input
      :text (str (or value ""))
      :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge {:type :input
           :text (str (or value ""))
           :on-change on-change}
          (field-opts opts))))

(defn textarea
  "Multi-line text input (`Textarea` / `TextareaState`).

  Same string callbacks as `input`. `:rows` is the visible height
  (default 3); `:auto-grow [min-rows max-rows]` grows with content.
  `:soft-wrap`, `:wrapping-indent`, `:show-whitespaces`, `:tab-size`,
  `:hard-tabs` and `:selected-range` configure the native text engine.
  Prefer a stable `:id`. When `:on-submit` is set, Enter
  submits and Shift+Enter inserts a newline. Kit chrome: `:appearance`,
  `:bordered` (omit = Kit true), `:readonly`, `:accessibility-label`.
  `:context-menu` accepts native menu item maps.

  (ui/textarea notes {:id \"notes\" :rows 6 :on-change set!})
  (ui/textarea notes {:id \"notes\" :readonly true})"
  ([value]
   {:type :textarea :text (str (or value ""))})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge {:type :textarea :text (str (or value ""))} (field-opts on-change-or-opts))
     {:type :textarea
      :text (str (or value ""))
      :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge {:type :textarea
           :text (str (or value ""))
           :on-change on-change}
          (field-opts opts))))

(defn switch
  "Toggle switch. `on-change` receives the new boolean.

  `:tooltip` is Kit `Switch::tooltip` (not the generic wrapper).
  `:accessibility-label` is Kit a11y (replaces the announced name
  without changing the visible label). `:checked-color` sets the native checked-track color.

  (ui/switch on? {:on-change #(swap! !state assoc :on %)})
  (ui/switch on? on-change \"Notifications\")"
  ([checked]
   {:type :switch :checked (boolean-state checked)})
  ([checked on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :switch :checked (boolean-state checked)} on-change-or-opts)
     {:type :switch :checked (boolean-state checked) :on-change on-change-or-opts}))
  ([checked on-change label-or-opts]
   (if (map? label-or-opts)
     (merge-widget {:type :switch
                    :checked (boolean-state checked)
                    :on-change on-change}
                   label-or-opts)
     {:type :switch
      :checked (boolean-state checked)
      :text (some-> label-or-opts str)
      :on-change on-change}))
  ([checked on-change label opts]
   (merge-widget {:type :switch
                  :checked (boolean-state checked)
                  :text (some-> label str)
                  :on-change on-change}
                 opts)))

(defn toggle
  "Button-style toggle (Kit Toggle), distinct from `switch`.

  `on-change` receives the new boolean. `:tooltip` is Kit
  `Toggle::tooltip` (not the generic wrapper). `:variant` is
  `:ghost` (default) or `:outline`. `:icon` is a kebab icon name.

  (ui/toggle bold? {:on-change #(swap! !state assoc :bold %) :text \"Bold\"})"
  ([checked]
   {:type :toggle :checked (boolean-state checked)})
  ([checked on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :toggle :checked (boolean-state checked)} on-change-or-opts)
     {:type :toggle :checked (boolean-state checked) :on-change on-change-or-opts}))
  ([checked on-change opts]
   (merge-widget {:type :toggle
                  :checked (boolean-state checked)
                  :on-change on-change}
                 opts)))

(defn toggle-group
  "Grouped Kit Toggle. `value` is a vector of currently-checked item
  ids; `on-change` receives that vector (original ids). Independent
  multi-toggle, not exclusive radio.

  `:items` are `{id, label, icon?, disabled?}`. `:segmented true`
  joins adjacent borders. `:variant` is `:ghost` (default) or
  `:outline`. Keyword ids round-trip as keywords.

  (ui/toggle-group selected-ids
    {:items [{:id :bold :label \"Bold\"} {:id :italic :label \"Italic\"}]
     :on-change set-ids!
     :segmented true
     :variant :outline})"
  ([value]
   {:type :toggle-group
    :value (mapv wire-id (or value []))
    :items []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:items opts) (:options opts))
         opts (with-option-callback (dissoc opts :items :options) raw)
         ids (if (sequential? value) value (when (some? value) [value]))]
     (merge-widget {:type :toggle-group
                    :value (mapv wire-id (or ids []))
                    :items (option-items raw)}
                   opts))))

(defn radio-group
  "Radio group. `value` is the selected option id; `on-change` receives that id.

  Keyword ids round-trip as keywords (`:dark` not `\"dark\"`). String
  ids stay strings.

  (ui/radio-group selected
    {:options [{:id :light :label \"Light\"} {:id :dark :label \"Dark\"}]
     :on-change #(swap! !state assoc :mode %)
     :orientation :horizontal})"
  ([value]
   {:type :radio-group :value (wire-id value) :options []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:options opts) (:items opts))
         opts (with-option-callback (dissoc opts :options :items) raw)]
     (merge-widget {:type :radio-group
                    :value (wire-id value)
                    :options (option-items raw)}
                   opts))))

(defn- slider-value
  [value]
  (cond
    (and (sequential? value) (not (string? value))) (vec value)
    (some? value) value
    :else 0))

(defn- slider-opts
  [opts]
  (let [opts (apply-control-size (or opts {}))]
    (cond-> opts
      (keyword? (:scale opts)) (update :scale name))))

(defn slider
  "Numeric slider. A single value sends a number; a two-number vector is
  Kit range thumbs and `:on-change` / `:on-release` receive `[start end]`.
  `:range true` with a scalar is `min`..value. `:scale :logarithmic`
  (`:log`) needs `min > 0` (otherwise the host keeps linear so Kit does
  not assert, and warns). `:reverse` fills from the thumb to max on a
  single slider (ignored for range). Named `:size` becomes `:control-size`.
  `:on-change` fires while dragging; `:on-release` fires once after a
  real click/drag. Programmatic controlled values emit neither.

  (ui/slider volume {:min 0 :max 100 :on-change #(swap! !state assoc :vol %)})
  (ui/slider [20 70] {:min 0 :max 100 :on-change set-span! :on-release commit!})
  (ui/slider zoom {:min 0.25 :max 4 :step 0.05 :scale :logarithmic})"
  ([value]
   {:type :slider :value (slider-value value)})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge {:type :slider :value (slider-value value)} (slider-opts on-change-or-opts))
     {:type :slider :value (slider-value value) :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge {:type :slider :value (slider-value value) :on-change on-change}
          (slider-opts opts))))

(defn progress
  "Determinate progress bar. `value` is 0–100. `:loading true` is Kit's
  indeterminate animation (value is ignored). Optional `:color` hex,
  `:accessibility-label`, and named `:size` (`control-size`).

  (ui/progress 45)
  (ui/progress 45 {:width 240})
  (ui/progress nil {:loading true :size :small :color \"#3366ff\"})"
  ([value]
   {:type :progress :value (or value 0)})
  ([value opts]
   (merge-widget {:type :progress :value (or value 0)} opts)))

(defn progress-circle
  "Circular progress. `value` is 0–100. `:loading true` is Kit's
  indeterminate animation (value is ignored). Optional `:color` hex,
  `:accessibility-label`, and children painted inside the ring.

  Kit clamps `.value()` to 0..=100. Named `:size` becomes `:control-size`.

  (ui/progress-circle 45)
  (ui/progress-circle 45 {:size :large :color \"#3366ff\"} (ui/label \"45\"))
  (ui/progress-circle nil {:loading true})"
  ([value]
   {:type :progress-circle :value (or value 0)})
  ([value opts-or-child]
   (cond
     (ui-node? opts-or-child)
     {:type :progress-circle
      :value (or value 0)
      :children (flatten-children [opts-or-child])}
     (map? opts-or-child)
     (merge-widget {:type :progress-circle :value (or value 0)} opts-or-child)
     :else {:type :progress-circle
            :value (or value 0)
            :children (flatten-children [opts-or-child])}))
  ([value opts & children]
   (if (ui-node? opts)
     {:type :progress-circle
      :value (or value 0)
      :children (flatten-children (cons opts children))}
     (merge-widget {:type :progress-circle
                    :value (or value 0)
                    :children (flatten-children children)}
                   (if (map? opts) opts {})))))

(defn separator
  "Horizontal (default) or vertical rule. Optional label.

  (ui/separator)
  (ui/separator \"or\")
  (ui/separator {:orientation :vertical})
  (ui/separator \"or\" {:dashed true})"
  ([]
   {:type :separator})
  ([label-or-opts]
   (cond
     (map? label-or-opts) (merge {:type :separator} label-or-opts)
     (nil? label-or-opts) {:type :separator}
     :else {:type :separator :text (str label-or-opts)}))
  ([label opts]
   (merge {:type :separator :text (str label)} opts)))

(defn spinner
  "Loading spinner. Optional kebab `:icon` (Kit default Loader) and
  `:color` hex. Named `:size` becomes `:control-size`.

  (ui/spinner)
  (ui/spinner {:size :small :color \"#3366ff\"})"
  ([]
   {:type :spinner})
  ([opts]
   (merge-widget {:type :spinner} opts)))

(defn tag
  "Small status tag. `:variant` is `:primary`, `:secondary` (default),
  `:danger`, `:success`, `:warning`, or `:info`.

  (ui/tag \"Beta\")
  (ui/tag \"Error\" {:variant :danger})"
  ([text]
   {:type :tag :text (str text)})
  ([text opts]
   (merge-widget {:type :tag :text (str text)} opts)))

(defn alert
  "Inline alert. `:variant` is `:info`, `:success`, `:warning`, `:error`,
  or omitted for secondary. `:on-close` is a 0-arg callback. `:banner`
  is Kit's full-width look (no title). `:visible false` hides it in-tree
  (omit = Kit true). `:icon` is a kebab icon name.

  (ui/alert \"Saved\" {:variant :success :title \"Done\"})
  (ui/alert \"Maintenance\" {:banner true})"
  ([message]
   {:type :alert :text (str message)})
  ([message opts]
   (merge-widget {:type :alert :text (str message)} opts)))

(defn skeleton
  "Loading placeholder bar. `:secondary true` (or `:variant :secondary`)
  is Kit `secondary()`. Label already owns the `secondary` string key,
  so `:secondary true` rewrites to `:variant :secondary` on the wire.

  (ui/skeleton)
  (ui/skeleton {:width 200 :height 16 :secondary true})"
  ([]
   {:type :skeleton})
  ([opts]
   (let [opts (or opts {})
         secondary? (true? (:secondary opts))
         opts (dissoc opts :secondary)]
     (merge {:type :skeleton}
            (cond-> opts
              (and secondary? (nil? (:variant opts))) (assoc :variant :secondary))))))

(defn shimmer
  "Animated loading text (Kit `ShimmerText`). Omitted options keep Kit
  defaults (2s sweep, relative spread 0.3, looping left-to-right).
  `:duration` is seconds. `:spread` is a fraction of the text width;
  `:spread-px` is an absolute half-width and wins when both are set.
  `:highlight-color` is the sweep hex (layout `:color` is still text).
  ShimmerText is `Styled`: `:truncate`, `:whitespace`, `:text-overflow`,
  and `:overflow` are the same GPUI clip keys as `ui/label`. `:flex 1`
  plus truncate keeps line height (no `min_h_0`) so a 220px row still
  paints an ellipsis instead of an empty box.

  (ui/shimmer \"Thinking…\")
  (ui/shimmer \"Indexing…\" {:duration 1 :spread 0.4 :reverse true})
  (ui/shimmer path {:id \"scan\" :flex 1 :truncate true})"
  ([text]
   {:type :shimmer :text (str text)})
  ([text opts]
   (merge-widget {:type :shimmer :text (str text)} opts)))

(defn kbd
  "Keyboard shortcut chip. `stroke` is a GPUI keystroke such as `\"ctrl-s\"`,
  or pass an options map with `:label` for custom keycap text (`Kbd::label`).
  `:appearance false` is plain formatted text (Kit default true).
  `:outline` is Kit `outline()`.

  (ui/kbd \"ctrl-s\")
  (ui/kbd \"ctrl-s\" {:outline true})
  (ui/kbd {:label \"⌘K\"})"
  ([stroke-or-opts]
   (if (map? stroke-or-opts)
     (merge {:type :kbd} stroke-or-opts)
     {:type :kbd :text (str stroke-or-opts)}))
  ([stroke opts]
   (merge {:type :kbd :text (str stroke)} opts)))

(defn link
  "Themed link. Opens `href` in the system handler when set.
  `:on-click` is 0-arg and runs in addition to opening the URL.

  (ui/link \"https://clojure.org\" \"Clojure\")
  (ui/link href label {:on-click track!})"
  ([href]
   {:type :link :href (str href) :text (str href)})
  ([href label-or-opts]
   (if (map? label-or-opts)
     (merge {:type :link :href (str href) :text (str href)} label-or-opts)
     {:type :link :href (str href) :text (str label-or-opts)}))
  ([href label opts]
   (merge {:type :link :href (str href) :text (str label)} opts)))

(defn group-box
  "Titled group. `:variant` is `:normal` (default), `:fill`, or `:outline`.

  (ui/group-box {:title \"Audio\" :variant :outline}
    (ui/label \"Volume\"))"
  [& args]
  (let [[style children] (split-style-children args)]
    (assoc (apply-control-size style)
           :type :group-box
           :children (flatten-children children))))

(defn badge
  "Count, dot, or icon overlay around a child. `:max` is Kit's overflow
  cap (default 99). `:color` is a hex overlay background (Kit
  `Badge::color`), not host text color on the wrapped child. `:icon`
  is a kebab icon name (Kit `Badge::icon`, not a count).

  (ui/badge 3 (ui/icon :bell))
  (ui/badge {:dot true} (ui/button \"Alerts\" …))
  (ui/badge {:icon :check :color \"#22c55e\"} (ui/icon :user))"
  ([count-or-opts child]
   (if (map? count-or-opts)
     (merge-widget {:type :badge :children (flatten-children [child])}
                   count-or-opts)
     {:type :badge
      :count (long (or count-or-opts 0))
      :children (flatten-children [child])}))
  ([count child opts]
   (merge-widget {:type :badge
                  :count (long (or count 0))
                  :children (flatten-children [child])}
                 opts)))

(defn tabs
  "Tab bar. `value` is the selected tab id; `on-change` receives that id.

  Content is not included — render the selected panel in Clojure.
  Keyword ids round-trip as keywords. `:menu true` is Kit `TabBar::menu`
  (overflow menu; omit = false). `:max-width` is per-tab label
  truncation in pixels (Kit `TabBar::max_width`), not the bar's layout
  `:width`.

  (ui/tabs selected
    {:items [{:id :general :label \"General\"}
             {:id :advanced :label \"Advanced\"}]
     :on-change #(swap! !state assoc :tab %)
     :variant :underline
     :menu true
     :max-width 120})"
  ([value]
   {:type :tabs :value (wire-id value) :items []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:items opts) (:options opts))
         id-map (option-id-map raw)
         opts (cond-> (with-option-callback (dissoc opts :items :options) raw)
                (fn? (:on-reorder opts))
                (update :on-reorder
                        (fn [f]
                          (fn [payload]
                            (f (if (map? payload)
                                 (-> payload
                                     (update :from-id #(resolve-option-id id-map %))
                                     (update :to-id #(resolve-option-id id-map %)))
                                 payload))))))]
     (merge-widget {:type :tabs
                    :value (wire-id value)
                    :items (option-items raw)}
                   opts))))

(defn select
  "Dropdown select. `value` is the selected option id; `on-change` receives that id.

  `nil` clears the selection. `:searchable true` filters options by
  label as the user types. Keyword ids round-trip as keywords.

  Nested `:items` are Kit `SelectGroup` sections (`IndexPath` section+row
  on the host). A group is `{ :label \"Lisp\" :items [{:id :clj :label \"Clojure\"}] }`.
  Option `:display` is text or a widget for Kit `SelectItem::display_title`. Omitted, the trigger
  uses `:label`. `:disabled` greys a row.

  A controlled value change uses Kit `set_selected_value` so a live
  search query is not indexed with a full-list `IndexPath`. Native
  Confirm updates the host cache first: Clojure echoing that id is a
  no-op and does not clear in-progress typing. Replacing the option
  collection rebuilds `SelectState` so query text and matched rows
  agree; an unrelated rerender with the same options and id does not.

  Kit Select chrome: `:cleanable`, `:title-prefix`, `:menu-width` /
  `:menu-max-h` (px), `:search-placeholder`, `:empty` (text or widget), `:icon`,
  `:appearance`, `:focus-ring` (Kit `FocusableExt`; omit = Kit true),
  `:accessibility-label`. `:on-dismiss` receives no arguments when an open menu closes, including
  after :on-change on confirmation. Group titles are not selectable and are not
  in the callback id map. Items accept `:content` and a widget `:display`;
  groups accept a widget `:header`. `:empty` accepts text or a widget.

  (ui/select selected
    {:options [{:id :clj :label \"Clojure\"} {:id :rs :label \"Rust\"}]
     :placeholder \"Language\"
     :searchable true
     :on-change #(swap! !state assoc :lang %)})
  (ui/select selected
    {:options [{:label \"Lisp\"
                :items [{:id :clj :label \"Clojure\"}
                        {:id :cljs :label \"ClojureScript\" :display \"ClojureScript (cljs)\"}]}
               {:label \"Systems\"
                :items [{:id :rs :label \"Rust\"}]}]
     :searchable true
     :focus-ring false})"
  ([value]
   {:type :select :value (wire-id value) :options []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:options opts) (:items opts))
         opts (with-selectable-option-callbacks
                (dissoc opts :options :items)
                raw
                [:on-change])]
     (merge-widget {:type :select
                    :value (wire-id value)
                    :options (option-items raw)}
                   opts))))

(defn combobox
  "Searchable dropdown. Kit `Combobox`. `value` is the selected option
  id, or a vector of ids when `:multiple true`. `:on-change` receives
  that id (or vector). `:on-confirm` fires when the menu closes.
  Search is on by default.

  Nested `:items` are Kit `SelectGroup` sections (`SearchableGroup`;
  leaf values stay the option id). A group is
  `{ :label \"Lisp\" :items [{:id :clj :label \"Clojure\"}] }`.
  Group titles are not selectable and are not in the callback id map.

  Kit Combobox chrome: `:cleanable`, `:menu-width` / `:menu-max-h` (px),
  `:search-placeholder`, `:empty` (string form of Kit `Combobox::empty`;
  Kit accepts arbitrary `IntoElement`), `:icon` (trigger chevron),
  `:check-icon` (selected-row mark), `:appearance`, `:focus-ring`
  (Kit `FocusableExt`; omit = Kit true). `:query` is programmatic
  search text (`ComboboxState::query` / `set_query`):
  omitted or `nil` releases control and leaves the native query;
  `\"clj\"` sets it; `\"\"` clears it. Kit `ComboboxEvent` has no
  query variant, so there is no `:on-query` (unlike `ui/command`).
  `:trigger`, `:footer`, and `:empty` accept widgets. Items accept `:content`
  and a widget `:display`; groups accept a widget `:header`.

  A single-select pick can emit Kit `Change` then `Confirm` for one
  user action. The host sends `:on-change` then `:on-confirm` as one
  batch against the same callback generation, then fetches one tree.
  Confirm without Change (dismiss) is `:on-confirm` only.

  Controlled selection is pushed to Kit when the ids change *or* the
  option collection changes. Flat comboboxes `set_items` then
  `set_selected_values` (cloned selection would otherwise keep old
  labels). Grouped comboboxes rebuild `ComboboxState` on a collection
  fingerprint change so query text and matched sections agree. Kit
  `set_selected_values` clears the search query, so an unrelated atom
  rerender with the same options and ids must not wipe in-progress
  typing. A present `:query` (including `\"\"`) is applied after that
  write so a controlled filter survives a selection sync. `nil` /
  omitted is not present: native typing is left alone. A native
  `Change` updates the host cache first: Clojure echoing those same
  ids is a no-op; a different Clojure value still overrides native
  state.

  (ui/combobox selected
    {:options [{:id :clj :label \"Clojure\"} {:id :rs :label \"Rust\"}]
     :placeholder \"Language\"
     :on-change set-lang!})
  (ui/combobox picked
    {:options langs :multiple true :on-change set-picked!})
  (ui/combobox selected
    {:options langs :query \"clj\" :on-change set-lang!})
  (ui/combobox selected
    {:options [{:label \"Lisp\"
                :items [{:id :clj :label \"Clojure\"}
                        {:id :cljs :label \"ClojureScript\"}]}
               {:label \"Systems\"
                :items [{:id :rs :label \"Rust\"}]}]
     :on-change set-lang!})"
  ([value]
   {:type :combobox :searchable true :value (wire-selected value) :options []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:options opts) (:items opts))
         searchable (if (contains? opts :searchable)
                      (boolean-state (:searchable opts))
                      true)
         has-query? (contains? opts :query)
         query (:query opts)
         opts (with-selectable-option-callbacks
                (cond-> (-> opts
                            (dissoc :options :items)
                            (assoc :searchable searchable))
                  has-query? (assoc :query (when (some? query) (str query))))
                raw
                [:on-change :on-confirm])]
     (merge-widget {:type :combobox
                    :value (wire-selected value)
                    :options (option-items raw)}
                   opts))))

(defn icon
  "GPUI Kit icon. `name` may be any bundled Lucide kebab keyword such as
  `:check` or `:accessibility`. `:icon-svg` supplies inline UTF-8 SVG and
  takes precedence over `name`; malformed SVG is ignored safely.

  (ui/icon :star)
  (ui/icon :loader {:size :small})"
  ([name]
   {:type :icon :icon (wire-id name)})
  ([name opts]
   (merge-widget {:type :icon :icon (wire-id name)} opts)))

(defn clipboard
  "Copy-to-clipboard button. `:on-copied` receives the copied string.

  (ui/clipboard \"https://example.com\")"
  ([value]
   {:type :clipboard :text (str (or value ""))})
  ([value opts]
   (merge {:type :clipboard :text (str (or value ""))} opts)))

(defn breadcrumb
  "Breadcrumb trail. Non-last items with `:on-click` are links.
  Group `:on-change` receives the clicked item id (original Clojure id).

  (ui/breadcrumb [{:id :home :label \"Home\" :on-click go-home!}
                  {:label \"Project\"}])"
  ([items]
   {:type :breadcrumb :items (option-items items)})
  ([items opts]
   (merge {:type :breadcrumb :items (option-items items)}
          (with-option-callback opts items))))

(defn avatar
  "Avatar. Initials from `:name` or a string. `:src` accepts http URLs,
  absolute filesystem paths, local file URLs, and explicit relative
  paths (`./` or `../`). Bare names such as `images/ada.png` retain
  GPUI's embedded-asset meaning. Remote http URLs load through the
  host HTTP client. `:icon` is the placeholder when there is no image
  (Kit default User).

  (ui/avatar \"Ada Lovelace\")
  (ui/avatar {:name \"Ada Lovelace\" :src \"https://example.com/ada.png\"})
  (ui/avatar \"Ada\" {:src \"https://example.com/ada.png\" :size :large})"
  ([name-or-opts]
   (if (map? name-or-opts)
     (avatar (or (:name name-or-opts) (:text name-or-opts)) name-or-opts)
     {:type :avatar :text (str name-or-opts)}))
  ([name opts]
   (let [opts (or opts {})
         src (when-let [s (:src opts)]
               (let [text (str s)]
                 (when (seq text) text)))
         icon (:icon opts)]
     (cond-> (merge-widget {:type :avatar
                            :text (when (some? name) (str name))}
                           (dissoc opts :name :text :src :icon))
       (some? src) (assoc :src src)
       (some? icon) (assoc :icon (wire-id icon))))))

(defn- avatar-child
  [n]
  (cond
    (= (:type n) :avatar) n
    (and (= (:type n) :label) (seq (:text n))) (avatar (:text n))
    :else nil))

(defn avatar-group
  "Overlapping avatars. Kit `AvatarGroup`. Omitted `:limit` keeps Kit's
  3. `:ellipsis true` adds a ⋯ overflow avatar when there are more
  than the limit.

  (ui/avatar-group {:limit 5 :ellipsis true :size :small}
    (ui/avatar \"Ada\")
    (ui/avatar {:name \"Grace\" :src \"https://example.com/grace.png\"}))
  (ui/avatar-group (map ui/avatar names))"
  [& args]
  (let [[style children] (split-style-children args)]
    (merge-widget {:type :avatar-group
                   :children (into [] (keep avatar-child) (flatten-children children))}
                  style)))

(defn accordion
  "Accordion. `value` is the open item id (`nil` when all closed).
  `on-change` receives that id, or a vector of ids when `:multiple true`.

  Keyword ids round-trip as keywords. Multiple open ids are a JSON
  array on the wire, not a comma-joined string. `:bordered` is Kit
  `Accordion::bordered` (omit = Kit true). Item `:icon` is Kit
  `AccordionItem::icon`. Item `:disabled` is not forwarded: Kit 0.6
  `Accordion::render` overwrites it with the parent accordion's
  disabled flag.

  (ui/accordion open-id
    {:on-change set-open!
     :items [{:id :a :title \"One\" :icon :check :content (ui/label \"…\")}
             {:id :b :title \"Two\" :content (ui/label \"…\")}]})"
  ([value]
   {:type :accordion :value (wire-id value) :items []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:items opts) [])
         items (mapv (fn [item]
                       (let [n (option-item
                                (cond-> item
                                  (and (map? item) (contains? item :title)
                                       (not (contains? item :label)))
                                  (assoc :label (:title item))))]
                         (cond-> n
                           (and (map? item) (contains? item :content))
                           (assoc :content (let [c (:content item)]
                                             (if (ui-node? c)
                                               c
                                               (first (flatten-children [c]))))))))
                     raw)
         opts (with-option-callback (dissoc opts :items) raw)]
     (merge-widget {:type :accordion
                    :value (if (sequential? value)
                             (mapv wire-id value)
                             (wire-id value))
                    :items items}
                   opts))))

(defn- description-item [item]
  (if (map? item)
    (let [label (:label item)
          value (or (:value item) (:text item))]
      (cond-> {:id (str (or (:id item) label ""))
               :label (if (ui-node? label) "" (str (or label "")))
               :text (if (ui-node? value) "" (str (or value "")))}
        (ui-node? label) (assoc :display-content label)
        (ui-node? value) (assoc :content value)
        (contains? item :separator) (assoc :separator (:separator item))
        (some? (:span item)) (assoc :span (:span item))))
    {:id (str item) :label (str item) :text ""}))

(defn description-list
  "Key/value description list. Defaults to a vertical stack (one pair per row).

  `:bordered` is Kit `DescriptionList::bordered` (omit = Kit true).
  `:label-width` is Kit `label_width` in pixels (omit = 120; horizontal
  layout only), not the host wrapper `:width`.

  (ui/description-list [{:label \"Name\" :value \"Ada\"}
                        {:label \"Lang\" :value \"Clojure\"}])
  (ui/description-list items {:orientation :horizontal :columns 2 :label-width 160})"
  ([items]
   (description-list items nil))
  ([items opts]
   (merge-widget {:type :description-list
                  :orientation :vertical
                  :items (mapv description-item items)}
                 (dissoc opts :items))))

(defn- leading-opts
  "Split a trailing args seq into an optional style map and children."
  [args]
  (if (and (seq args)
           (map? (first args))
           (not (ui-node? (first args))))
    [(first args) (rest args)]
    [{} args]))

(defn menu-item
  "Normalize a popup-menu row. `-` / `:-` / `{:separator true}` is a rule.
  Nested `:items` become a submenu."
  [x]
  (cond
    (nil? x) nil
    (or (= x :-) (= x "-") (= x :separator)) {:separator true}
    (and (map? x) (or (true? (:separator x))
                      (= (:id x) :-)
                      (= (:id x) "-")))
    (assoc (select-keys (option-item x) [:disabled :checked :expanded]) :separator true)
    (map? x)
    (let [n (option-item x)]
      (cond-> n
        (true? (:checked x)) (assoc :checked true)
        (some? (:icon x)) (assoc :icon (wire-id (:icon x)))
        (seq (:items x)) (assoc :items (into [] (keep menu-item) (:items x)))))
    :else (option-item x)))

(defn menu-items
  "Normalize popup-menu / context-menu / dropdown-menu / dropdown-button /
  native-menu / command rows."
  [xs]
  (into [] (keep menu-item) xs))

(defn tree-item
  "Normalize a tree row. Nested `:items` are children; `:expanded` is initial."
  [x]
  (let [n (option-item x)]
    (when n
      (cond-> n
        (and (map? x) (true? (:expanded x))) (assoc :expanded true)
        (and (map? x) (seq (:items x)))
        (assoc :items (into [] (keep tree-item) (:items x)))))))

(defn- column-sort-name [x]
  (cond
    (true? x) "default"
    (false? x) nil
    (keyword? x) (name x)
    (some? x) (str x)
    :else nil))

(defn- table-column [x]
  (let [n (option-item x)]
    (cond-> n
      (and (map? x) (some? (:width x))) (assoc :width (:width x))
      (and (map? x) (some? (:span x))) (assoc :span (:span x))
      (and (map? x) (contains? x :selectable)) (assoc :selectable (:selectable x))
      (and (map? x) (some? (:align x)))
      (assoc :align (if (keyword? (:align x)) (name (:align x)) (str (:align x))))
      (or (some? (:sort x)) (true? (:sortable x)))
      (assoc :sort (or (column-sort-name (:sort x))
                       (when (true? (:sortable x)) "default")))
      (some? (:fixed x))
      (assoc :fixed (cond
                      (true? (:fixed x)) "left"
                      (false? (:fixed x)) nil
                      (keyword? (:fixed x)) (name (:fixed x))
                      :else (str (:fixed x))))
      (true? (:fixed-left x)) (assoc :fixed "left")
      (true? (:fixed-right x)) (assoc :fixed "right")
      (and (map? x) (contains? x :resizable)) (assoc :resizable (:resizable x))
      (and (map? x) (contains? x :movable)) (assoc :movable (:movable x))
      (some? (:min-width x)) (assoc :min-width (:min-width x))
      (some? (:max-width x)) (assoc :max-width (:max-width x)))))

(defn- table-header-groups
  [groups]
  (into []
        (keep (fn [row]
                (when (sequential? row)
                  (let [cells (into [] (keep table-column) row)]
                    (when (seq cells) cells)))))
        (or groups [])))

(defn- data-table-cell
  "Keep widget maps for Kit `render_td`; stringify everything else."
  [x]
  (cond
    (nil? x) ""
    (ui-node? x) x
    :else (str x)))

(defn- data-table-cell-id
  [cell]
  (cond
    (string? cell) cell
    (ui-node? cell) (or (:id cell)
                        (:text cell)
                        (when (some? (:value cell)) (str (:value cell)))
                        (:label cell))
    (some? cell) (str cell)
    :else nil))

(defn- data-table-row [x]
  (cond
    (nil? x) nil
    (and (sequential? x) (not (string? x)))
    (data-table-row {:cells (mapv data-table-cell x)})
    (map? x)
    (let [cells (mapv data-table-cell (or (:cells x) []))
          id (or (:id x) (:value x) (data-table-cell-id (first cells)) (:label x))
          label (or (:label x) (data-table-cell-id (first cells)) id)]
      (cond-> {:id (wire-id id)
               :label (when (some? label) (str label))
               :cells cells}
        (empty? cells) (assoc :cells [(str (or label id))])))
    :else {:id (str x) :label (str x) :cells [(str x)]}))

(defn- controlled-overlay-args
  [open?-or-opts args]
  (if (map? open?-or-opts)
    (let [[opts children] (leading-opts (cons open?-or-opts args))
          open? (cond
                  (contains? opts :open?) (boolean-state (:open? opts))
                  (contains? opts :open) (:open opts)
                  :else false)]
      [open? opts children])
    (let [[opts children] (leading-opts args)]
      [(boolean-state open?-or-opts) opts children])))

(defn dialog
  "Modal dialog on the overlay layer. Controlled by `open?` (or `:open?`).

  Not painted inline — the host opens it through GPUI Kit `Root`.
  The open dialog always uses the latest Clojure tree: callback ids,
  title, and body update on the next paint without closing. `:on-close`
  is 0-arg. `:on-ok` / `:on-cancel` are 0-arg. Crate order per action:

  * OK → `:on-ok`, then `:on-close` (and `:on-open-change false`)
  * Cancel, Escape, close button, overlay click → `:on-cancel`, then
    `:on-close` (and `:on-open-change false`)

  The host sends that whole chain as one batch against the same callback
  generation, then fetches one tree. `:on-ok` cannot re-export and rewire
  `:on-close`. Each handler runs at most once per action. `:variant` is
  `:confirm` (OK+Cancel) or omitted (content + close button). Alerts that
  must not dismiss on backdrop use `ui/alert-dialog`. Clicking the dimmed
  overlay dismisses a generic dialog unless `:overlay-closable false`.
  Confirm dialogs follow Kit (not overlay-closable unless you set it).
  `:ok-text` / `:cancel-text` and named `:ok-variant` / `:cancel-variant`
  are Kit `DialogButtonProps`. `:close-button` (omit = Kit true) and
  `:keyboard` (Escape; omit = Kit true) are Kit Dialog chrome.

  Children may include `ui/progress` and `ui/input`, including inside stacks. Inputs keep
  native editing state and use the same callbacks/chrome as in-tree inputs.
  Give each input a stable `:id`; identities are scoped to this dialog.
  `:focus true` requests focus after the dialog opens. Closing releases its
  input state and restores the previous focus. An input with `:on-submit`
  handles Enter without automatically confirming/closing the dialog.
  Give buttons stable `:id` values when rows can be removed or reordered,
  so queued clicks keep targeting the same item after a body update.
  Editors, collections and other widgets also use the production renderer.

  (ui/dialog open?
    {:title \"Delete?\" :variant :confirm :ok-text \"Delete\"
     :ok-variant :danger :on-ok delete! :on-close hide!}
    (ui/label \"This cannot be undone.\"))"
  [open?-or-opts & args]
  (let [[open? opts children]
        (controlled-overlay-args open?-or-opts args)
        opts (-> opts rewrite-open (dissoc :open?) apply-control-size)]
    (merge {:type :dialog
            :open open?
            :children (flatten-children children)}
           opts
           {:open open?})))

(defn alert-dialog
  "Alert dialog overlay. Kit `AlertDialog`: not backdrop-dismissible.

  Same controlled `open?` / `:on-ok` / `:on-cancel` / `:on-close`
  contract as `ui/dialog`. Confirm still closes unless
  `:overlay-closable` is true. Same `:ok-text` / `:cancel-text` /
  `:ok-variant` / `:cancel-variant` / `:close-button` / `:keyboard`
  keys as `ui/dialog`. AlertDialog omit `:close-button` is Kit false.

  (ui/alert-dialog open?
    {:title \"Delete?\" :variant :confirm :ok-text \"Delete\"
     :on-ok delete! :on-close hide!}
    (ui/label \"This cannot be undone.\"))"
  [open?-or-opts & args]
  (let [[open? opts children]
        (controlled-overlay-args open?-or-opts args)
        opts (-> opts rewrite-open (dissoc :open?) apply-control-size)]
    (merge {:type :alert-dialog
            :open open?
            :children (flatten-children children)}
           opts
           {:open open?})))

(defn popover
  "Anchored popover. Controlled by `open?`. `:trigger` is a button (or
  label wrapped as a button). `:on-open-change` receives the new boolean.

  Content is rebuilt each paint from the child nodes (label, button,
  stacks, separator).

  (ui/popover open?
    {:trigger (ui/button \"More\") :on-open-change set-open!}
    (ui/label \"Hint\")
    (ui/button \"Do it\" do!))"
  [open? & args]
  (let [[opts children] (leading-opts args)
        trigger (:trigger opts)
        opts (-> opts
                 (dissoc :trigger)
                 rewrite-open
                 apply-control-size)]
    (cond-> (merge {:type :popover
                    :open (boolean-state open?)
                    :children (flatten-children children)}
                   opts
                   {:open (boolean-state open?)})
      (ui-node? trigger) (assoc :trigger trigger)
      (and (some? trigger) (not (ui-node? trigger)))
      (assoc :trigger (button (str trigger))))))

(defn- rewrite-anchor
  "Clojure `:anchor` becomes wire `:placement` when placement was omitted."
  [opts]
  (cond-> opts
    (and (contains? opts :anchor) (not (contains? opts :placement)))
    (assoc :placement (wire-id (:anchor opts)))
    (contains? opts :anchor) (dissoc :anchor)))

(defn hover-card
  "Hover-triggered card. Kit `HoverCard`. Not click-controlled like
  `ui/popover`. Omitted `:open-delay` / `:close-delay` keep Kit's 0.6s
  / 0.3s. `:placement` (or `:anchor`) is a Kit Anchor (`:top-center`
  default). `:trigger` is any widget, not only a button.
  `:on-open-change` receives the new boolean. Children are the card
  body. `:appearance false` drops Kit's default popover chrome.

  (ui/hover-card {:trigger (ui/link \"https://example.com\" \"@ada\")
                  :open-delay 0.2}
    (ui/label \"Ada Lovelace\")
    (ui/avatar {:name \"Ada\" :src \"https://example.com/ada.png\"}))"
  [& args]
  (let [[opts children] (leading-opts args)
        trigger (:trigger opts)
        opts (-> opts
                 (dissoc :trigger)
                 rewrite-anchor
                 apply-control-size)
        trigger (cond
                  (ui-node? trigger) trigger
                  (string? trigger) (label trigger)
                  (some? trigger) (label (str trigger))
                  :else nil)]
    (cond-> (merge {:type :hover-card
                    :children (flatten-children children)}
                   opts)
      (some? trigger) (assoc :trigger trigger))))

(defn dropdown-menu
  "Button that opens a popup menu.

  `:on-change` receives the original leaf id for a flat item, or a path
  vector `[submenu-id leaf-id]` for a nested item so duplicate leaves
  stay distinct. Item `:on-click` (0-arg) runs before the menu
  `:on-change` for the same selection. Both use the same callback
  generation; the host then fetches one tree.

  (ui/dropdown-menu [{:id :copy :label \"Copy\"} :- {:id :paste :label \"Paste\"}]
                    {:on-change handle!}
                    (ui/button \"Edit\"))"
  ([items trigger]
   (dropdown-menu items nil trigger))
  ([items opts trigger]
   (let [raw (or items [])
         opts (with-nested-option-callback
                (-> (or opts {})
                    (dissoc :items :trigger)
                    rewrite-open
                    apply-control-size)
                raw)
         trigger (cond
                   (ui-node? trigger) trigger
                   (string? trigger) (button trigger)
                   :else (button (str (or trigger "Menu"))))]
     (merge {:type :dropdown-menu
             :items (menu-items raw)
             :trigger trigger}
            opts))))

(defn dropdown-button
  "Split action button plus menu. Kit `DropdownButton`. `:on-change`
  receives the original leaf id, or a path vector for a nested item,
  same batch as `ui/dropdown-menu` (item `:on-click` then menu
  `:on-change`). The action half is `:trigger`
  (a button, or a string wrapped as one). Its `:on-click` fires when that
  half is pressed. Omit the trigger for a menu-only split (Kit-valid).
  Outer `:variant` / `:size` / `:outline` / `:selected` / `:disabled`
  apply to both halves. Unset outer size/variant inherit from the inner
  action Button. `:variant` is Kit ButtonVariants (`:primary`,
  `:secondary`, `:danger`, `:warning`, `:success`, `:info`, `:ghost`,
  `:link`, `:text`). `:placement` (or `:anchor`) is the menu `Anchor`
  (Kit default `top-right`).

  (ui/dropdown-button [{:id :csv :label \"CSV\"} {:id :pdf :label \"PDF\"}]
                      {:on-change handle! :variant :primary :selected true}
                      (ui/button \"Export\" export!))"
  ([items]
   (dropdown-button items nil nil))
  ([items trigger]
   (dropdown-button items nil trigger))
  ([items opts trigger]
   (let [raw (or items [])
         opts (with-nested-option-callback
                (-> (or opts {})
                    (dissoc :items :trigger)
                    rewrite-anchor
                    apply-control-size)
                raw)
         trigger (cond
                   (ui-node? trigger) trigger
                   (string? trigger) (button trigger)
                   (some? trigger) (button (str trigger))
                   :else nil)]
     (cond-> (merge {:type :dropdown-button
                     :items (menu-items raw)}
                    opts)
       (some? trigger) (assoc :trigger trigger)))))

(defn context-menu
  "Right-click menu around a child.

  `:on-change` receives the original leaf id, or a path vector for a
  nested item (same contract as `dropdown-menu`). Same selection batch:
  item `:on-click` then menu `:on-change`, one tree fetch.

  The host is a flex column. Wrapping a `:flex 1` list/table/tree keeps
  leftover height (a block wrapper would collapse those viewports). Put
  `:flex 1` on the child, the menu, or both.

  (ui/context-menu [{:id :copy :label \"Copy\"} {:id :paste :label \"Paste\"}]
                   {:on-change handle!}
                   (ui/data-table {:columns cols :rows rows :flex 1}))"
  ([items child]
   (context-menu items nil child))
  ([items opts child]
   (let [raw (or items [])
         opts (with-nested-option-callback
                (-> (or opts {})
                    (dissoc :items)
                    apply-control-size)
                raw)]
     (merge {:type :context-menu
             :items (menu-items raw)
             :children (flatten-children [child])}
            opts))))

(defn native-menu
  "OS-native popup menu. Kit `NativeMenu`.

  Clojure owns the semantic tree: item ids, labels, order, nesting,
  disabled/checked, icons, and what selecting an item means. The host
  materializes that tree into Kit `NativeMenu` when `:open?` becomes
  true (a presentation snapshot). Selecting an item reports its
  semantic id; Clojure updates state; the next open rebuilds from that
  state. The host does not own checked/toggled menu state.

  Kit requires a GPUI `Action` per row. The host attaches a generic
  Action with a stable menu slot plus semantic `item_path` (submenu
  identities, then the leaf id), then resolves the live Clojure
  callback when that Action is dispatched. It does not capture a
  generated `cb-N` (an unrelated `export-tree` while the OS menu is
  open must not stale the Action). Duplicate leaf ids in different
  submenus stay distinct because the path includes each submenu.

  `:open?` is a show request. The host shows once on the false→true
  edge, then sends `:on-open-change false` so Clojure can consume it.
  The OS menu remaining visible is not tracked (Kit has no dismiss
  callback). `:position [x y]` is window logical pixels; omitted uses
  the current mouse position. Item `:on-click` then menu `:on-change`
  is one batch, same as `ui/dropdown-menu`. Parent `:on-change` receives
  the original leaf id, or a path vector `[submenu-id leaf-id]` when
  the leaf is nested, so duplicate submenu leaves stay distinct.
  Display either shape with `format-option-id`.
  Nested `:items` are submenus. `-` / `:-` is a separator.
  `:disabled true` on a submenu wrapper is forwarded. Kit's
  `NativeMenu::submenu` builder always creates an enabled submenu; the
  host uses `From<gpui::Menu>` when any wrapper is disabled. That
  conversion has no icon field, so a snapshot that contains a disabled
  submenu drops leaf icons. Enabled-only menus keep NativeMenu builders
  and icons.

  Kit's public NativeMenu builders cannot combine a check mark with an
  icon or with disabled. Icon (including icon+disabled) wins over a
  check. When there is no icon, disabled wins over checked — the check
  mark is dropped so the OS row stays inert.

  (ui/native-menu
    [{:id :copy :label \"Copy\"} :- {:id :wrap :label \"Word wrap\" :checked wrap?}]
    {:id \"edit-menu\" :open? open? :position [120 40]
     :on-change handle! :on-open-change #(reset! !open? %)})"
  ([items]
   (native-menu items nil))
  ([items opts]
   (let [raw (or items [])
         opts (with-nested-option-callback
                (-> (or opts {})
                    (dissoc :items)
                    rewrite-open
                    apply-control-size)
                raw)]
     (merge {:type :native-menu
             :items (menu-items raw)}
            opts))))

(defn app-menu-bar
  "Kit's in-window application menu bar. Items are named menus with nested
  `:items`; leaf actions and `:on-change` use the same semantic paths as
  `native-menu`. Intended for Windows/Linux window chrome; also renders on
  macOS when explicitly included. This does not replace the OS menu bar."
  ([items] (app-menu-bar items nil))
  ([items opts]
   (let [raw (or items [])]
     (merge {:type :app-menu-bar :items (menu-items raw)}
            (with-nested-option-callback (or opts {}) raw)))))

(defn command
  "Command palette. Kit `Command` with host-held `CommandState`.

  Clojure owns the entries (ids, labels, groups, disabled/checked,
  icons, keywords). Confirm dispatches the same generic host Action as
  `ui/native-menu` (`slot` + `item_path`), then Clojure's `:on-change`
  receives the original leaf id, or a path vector `[group-id leaf-id]`
  for a grouped leaf so duplicate ids round-trip through controlled
  `:selected`. Kit `on_confirm` is a separate route: `:on-confirm`
  fires after that Action, same payload, in one batch with
  `:on-change`.   `:on-select` is highlight only (arrows / hover),
  not confirmation; the host installs it only when this callback is
  present. Display the payload with `format-option-id`; `name` throws
  on a path vector.

  Nested `:items` are Kit `CommandGroup` sections. Group titles are
  not selectable. Group identities are in the parent-callback id map
  so a path vector can restore both segments (first-wins if a group
  wire id collides with a leaf). Duplicate leaf ids under two groups
  stay distinct on the Action path (group identity then leaf).
  `-` / `:-` is a top-level separator. Search is
  on by default. `:filterable false` keeps the query field but skips
  local filtering (`:on-query` still fires). `:query` is programmatic
  search text (`CommandState::query` / `set_query`). `:selected` /
  `:value` is the highlighted leaf id, or a path vector to
  disambiguate duplicate ids (`CommandState::selected_index`).
  The host consumes Kit `Command::render` (`install_model`) before
  applying those controlled fields, so an initial `:selected` and a
  same-tree item replacement resolve against the current model, not
  the empty default.   Native `:on-select` / `:on-query` hold an echo
  latch until the matching callback-seq tree; that tree's Clojure
  value then wins even when it differs from what native emitted.
  The latch is bound when the callback batch is actually sent
  (including a delayed flush after an in-flight callback), not only
  when the native event first queued. Unrelated `request-render`
  trees do not release it.
  `:focus` focuses the query field when searchable. `:loading` is the
  search-field spinner. `:bordered false` drops Kit's surrounding
  chrome (default true). `:menu-max-h` is Kit `Command::max_h` in px
  (not widget `:height`). `:on-query` receives the search string.
  `:on-cancel` is 0-arg (empty-query Escape). `:empty`, `:header`, and
  `:footer` accept widgets. Items accept `:content` and `:children`.
  `:on-matched-count` receives the native filtered count when it changes.

  (ui/command
    [{:id :copy :label \"Copy\" :icon :copy :keywords [:duplicate]}
     :-
     {:label \"Edit\" :items [{:id :find :label \"Find\"}]}]
    {:id \"palette\" :placeholder \"Type a command…\"
     :menu-max-h 220 :on-change handle! :on-query #(reset! !q %)})"
  ([items]
   (command items nil))
  ([items opts]
   (let [raw (or items [])
         opts (if (map? opts) opts {:on-change opts})
         searchable (if (contains? opts :searchable)
                      (boolean-state (:searchable opts))
                      true)
         opts (-> (or opts {})
                  (dissoc :items)
                  rewrite-selected
                  (assoc :searchable searchable)
                  apply-control-size)
         has-value? (contains? opts :value)
         selected (:value opts)
         opts (with-id-callbacks
                (dissoc opts :value)
                (flatten-tree-items raw)
                [:on-change :on-select :on-confirm])]
     (cond-> (merge {:type :command
                     :items (menu-items raw)}
                    opts)
       has-value? (assoc :value (wire-selected selected))))))

(defn- slot-children
  "One widget or a sequence of widgets for StatusBar `:left` / `:right`."
  [x]
  (cond
    (nil? x) []
    (false? x) []
    (ui-node? x) [x]
    (sequential? x) (flatten-children x)
    :else (flatten-children [x])))

(defn status-bar
  "Horizontal status bar. Kit `StatusBar`. No Action bridge.

  `:left` / `:right` pin widgets to each end. Children are the center
  region (centered when both ends are set). Each slot is any clj-gpui
  widget, or a sequence of them. Kit regions already `overflow_hidden`;
  long text still wraps unless the child sets `:truncate` / `:whitespace
  :nowrap` / `:text-overflow`.

  (ui/status-bar {:left (ui/label \"Ln 1, Col 1\")
                  :right [(ui/kbd \"ctrl-s\") (ui/label \"UTF-8\")]}
    (ui/label \"Ready\"))
  (ui/status-bar {:left (ui/label \"Ln 1\")}
    (ui/shimmer scan-path {:flex 1 :truncate true}))"
  [& args]
  (let [[opts children] (leading-opts args)
        left (slot-children (:left opts))
        right (slot-children (:right opts))
        opts (-> opts (dissoc :left :right) apply-control-size)]
    (cond-> (merge {:type :status-bar
                    :children (flatten-children children)}
                   opts)
      (seq left) (assoc :left left)
      (seq right) (assoc :right right))))

(defn list
  "Virtualized list of `{id, label}` rows. `value` / `:selected` is the
  selected id; `on-change` receives that original Clojure id.

  `:on-change` fires when selection changes (arrow keys, and also the
  selection implied by a confirm). `:on-confirm` fires when the item is
  activated (mouse click or Enter). Kit emits Select for
  arrows and Confirm only for click/Enter; the host maps those to this
  contract. Click/Enter is one batch: `:on-change` then `:on-confirm`
  against the same callback generation, then one tree fetch. Escape /
  Cancel sends `on-change` with `nil`. `:searchable true` filters by
  label and keeps that query when Clojure replaces the rows.
  `:search-placeholder` is Kit `search_placeholder`.
  `:scrollbar false` hides the list scrollbar (omit = Kit true).
  `:selectable false` is Kit `ListState::selectable` (omit = Kit true).
  String `:empty` is `render_empty`. `:loading` / `:has-more` /
  `:on-load-more` (0-arg) / `:load-more-threshold` are the delegate
  load-more surface (Kit default threshold 20). The host latches
  `load_more` only after a callback is sent, and resets that latch
  when rows / `:has-more` / `:loading` change or when `:on-load-more`
  appears (`nil` → present). A regenerated wire id (`cb-1` → `cb-2`)
  for the same handler does not reset it. `:empty`, `:loading-content`,
  and item `:content` accept widgets. Nested `:items` create sections with
  widget `:header` / `:footer`.

  (ui/list items {:selected sel :on-change set-sel! :searchable true :height 200})
  (ui/list items {:searchable true :search-placeholder \"Filter…\"})"
  ([items]
   (list items nil))
  ([items opts]
   (let [raw (or items [])
         opts (-> (or opts {})
                  rewrite-selected
                  apply-control-size)
         selected (:value opts)
         opts (cond-> (with-selectable-option-callbacks
                        (dissoc opts :items :options :value)
                        raw
                        [:on-change :on-confirm])
                (keyword? (:empty opts)) (update :empty name))]
     (merge-widget {:type :list
                    :value (wire-selected selected)
                    :items (option-items raw)}
                   opts))))

(defn data-table
  "Virtualized data table (Kit DataTable). `:columns` are `{id, label, width}`
  maps (not the description-list `:columns` count). `:rows` are
  `{id, cells [...]}`. A cell is a string or any clj-gpui widget,
  including retained inputs, editors, lists, and nested tables. Cell identity
  follows the row and column ids across sorting and reordering.
  `on-change` receives the selected row's original
  id, or `{:row … :col …}` when `:cell-selectable` is on. `:on-confirm`
  (or `:on-double-click`) fires on double-click with that same payload.
  Kit `on_row_left_click` always emits `SelectRow`; when `click_count`
  is 2 it then emits `DoubleClickedRow` from that same call. Cell mode
  uses `SelectCell` / `DoubleClickedCell`. A count-1 click is only
  `:on-change` (deferred to the end of the GPUI effect cycle). A
  count-2 click is `:on-change` then `:on-confirm` as one batch against
  one callback generation, then one tree fetch. Programmatic `:selected`
  does not emit `:on-change`. String `:selected` is a row id; a map
  `{:row :col}` or `[row col]` is Kit `set_selected_cell`.

  `:header-groups` is Kit `group_headers` (rows of `{:label :span}`).
  `:cell-selectable` is Kit `TableState::cell_selectable` (omit = false).
  `:row-header` is the row-index column in cell mode (omit = Kit true).
  Pixel `:row-height` is Kit `Size::Size` (`table_row_height`). Named
  `:size` is control size. Viewport `:height` is the outer wrapper.
  `:export-generation` plus `:on-export` dumps native `headers` / `rows`
  (column order after a header drag). `:on-export` is dump text — it
  does not restore option ids. Widget cells export `text` / `value`
  (a progress bar dumps its number). Row and column ids are separate
  namespaces: a row `:lang` and a column `\"lang\"` both wire to
  `\"lang\"` and restore independently.

  `:stripe` is Kit `DataTable::stripe` (omit = false). `:bordered`
  omit = Kit true. `:scrollbar false` hides both axes (omit = true).
  TableState: `:sortable` / `:col-movable` / `:col-resizable` /
  `:col-fixed` / `:loop-selection` / `:row-selectable` /
  `:col-selectable` (omit = Kit true except where noted). Omitted
  flags restore those Kit defaults on every tree. Column `:sort`
  (`:asc` / `:desc` / `true` for Default) or `:sortable true` opts a
  header into sorting. An initial `:sort :asc` / `:desc` sorts the
  first paint, not only later header clicks. Header click cycles
  Default → Desc → Asc → Default, sorts in-memory by `cell_text`
  (numeric when both parse), remaps the active logical row or cell
  selection by row id (Kit can leave the other slot populated) without
  emitting `:on-change`, and sends `:on-sort` `{:id :sort}`.
  `Default` restores the last Clojure row order. A later row-only tree
  with the same fingerprint keeps native order. Column `:fixed` /
  `:fixed-left` (`true` or `:left`), `:resizable`, `:movable`,
  `:min-width` / `:max-width`. String `:empty` is `render_empty`.
  `:loading` / `:has-more` / `:on-load-more` (0-arg) /
  `:load-more-threshold` (omit = 20). The host latches `load_more`
  only after a callback is sent, and resets that latch when rows /
  `:has-more` / `:loading` change or when `:on-load-more` appears
  (`nil` → present). A regenerated wire id (`cb-1` → `cb-2`) for the
  same handler does not reset it. `:context-menu`, column/group `:content`,
  `:header-style`, `:row-style`, per-row `:style`, `:last-column-content`,
  and `:loading-content` map to native presentation hooks. `:on-visible-rows`
  and `:on-visible-columns` receive exclusive-end `{:start :end}` ranges.
  `:scroll-to-row` / `:scroll-to-column` accept ids or indices; use
  `:scroll-generation` to repeat a request.

  `ui/table` is Kit's declarative (non-virtualized) Table.

  (ui/data-table {:columns [{:id :name :label \"Name\"} {:id :lang :label \"Lang\"}]
                  :rows [{:id :ada :cells [\"Ada\" \"Clojure\"]}]
                  :header-groups [[{:label \"Identity\" :span 2}]]
                  :cell-selectable true
                  :selected {:row :ada :col :lang}
                  :on-change set-sel!})
  (ui/data-table {:columns [{:id :name :label \"Name\"} {:id :done :label \"Done\"}]
                  :rows [{:id :ada :cells [\"Ada\" (ui/progress 72)]}]})"
  [opts]
  (let [opts (if (map? opts) opts {})
        columns (or (:columns opts) (:options opts) [])
        rows (or (:rows opts) (:items opts) [])
        groups (:header-groups opts)
        opts (-> opts
                 (dissoc :columns :rows :items :options :header-groups)
                 rewrite-selected
                 apply-control-size)
        selected (:value opts)
        opts (cond-> (dissoc opts :value)
               (keyword? (:export-generation opts))
               (update :export-generation name))
        opts (with-table-callbacks
               opts
               rows
               columns
               [:on-change :on-confirm :on-double-click])
        opts (cond-> opts
               (fn? (:on-sort opts)) (update :on-sort wrap-sort-callback columns)
               (keyword? (:empty opts)) (update :empty name))]
    (cond-> (merge-widget {:type :data-table
                           :value (wire-table-selected selected)
                           :options (into [] (keep table-column) columns)
                           :items (into [] (keep data-table-row) rows)}
                          opts)
      (seq groups) (assoc :header-groups (table-header-groups groups)))))

(defn- table-type? [x expected]
  (and (ui-node? x) (= (name (:type x)) expected)))

(defn- table-align-name [x]
  (when (some? x)
    (if (keyword? x) (name x) (str x))))

(defn- table-section-opts
  "Wire opts for table sections/cells. `:span` 0/1 is omitted (Kit default)."
  [opts]
  (let [opts (apply-control-size (or opts {}))
        align (:align opts)
        span (:span opts)
        a11y (:accessibility-label opts)]
    (cond-> opts
      (some? align) (assoc :align (table-align-name align))
      (or (nil? span) (not (number? span)) (<= span 1)) (dissoc :span)
      (some? a11y) (assoc :accessibility-label
                          (if (keyword? a11y) (name a11y) (str a11y))))))

(defn table-caption
  "Visible caption below a `ui/table`. Children may be text or widgets.

  (ui/table-caption \"Recent invoices\")"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-caption
           :children (flatten-children children))))

(defn table-head
  "Header cell. `:span` is Kit `col_span` for this cell only. `:align`
  is `:start` / `:center` / `:end`. Children may be any clj-gpui nodes.

  (ui/table-head {:span 2 :align :end} \"Amount\")"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-head
           :children (flatten-children children))))

(defn table-cell
  "Body or footer cell. Same `:span` / `:align` / `:width` as `table-head`.
  Children may be any clj-gpui nodes (avatar, button, stack, badge, …).

  (ui/table-cell {:span 2 :align :end} \"Total\")
  (ui/table-cell (ui/badge 1 (ui/label \"Ada\")))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-cell
           :children (flatten-children children))))

(defn table-row
  "A row of `table-head` and/or `table-cell` children.

  (ui/table-row (ui/table-head \"Name\") (ui/table-head \"Lang\"))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-row
           :children (flatten-children children))))

(defn table-header
  "Header section wrapping `table-row`s.

  (ui/table-header (ui/table-row (ui/table-head \"Name\")))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-header
           :children (flatten-children children))))

(defn table-body
  "Body section wrapping `table-row`s."
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-body
           :children (flatten-children children))))

(defn table-footer
  "Footer section wrapping `table-row`s. A footer cell may span columns
  independently of the body."
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (table-section-opts opts)
           :type :table-footer
           :children (flatten-children children))))

(defn- table-head-from-col [col]
  (cond
    (nil? col) nil
    (table-type? col "table-head") col
    (ui-node? col) (table-head col)
    (map? col)
    (table-head (select-keys col [:span :align :width :id])
                (str (or (:label col) (:text col) (:id col) "")))
    :else (table-head (str col))))

(defn- wrap-table-cell [cell align width]
  (let [inherited (cond-> {}
                    (some? align) (assoc :align align)
                    (some? width) (assoc :width width))]
    (cond
      (nil? cell) (table-cell inherited "")
      (table-type? cell "table-cell") cell
      (ui-node? cell) (table-cell inherited cell)
      (map? cell)
      (let [content (if (contains? cell :content)
                      (:content cell)
                      (or (:text cell) (:label cell) ""))
            opts (-> cell
                     (dissoc :content :text :label :cells)
                     (cond-> (nil? (:align cell)) (merge (select-keys inherited [:align]))
                             (nil? (:width cell)) (merge (select-keys inherited [:width]))))]
        (table-cell opts content))
      :else (table-cell inherited cell))))

(defn- cells-of-row [row]
  (cond
    (nil? row) []
    (and (sequential? row) (not (string? row))) (vec row)
    (map? row) (vec (or (:cells row) []))
    :else [row]))

(defn- table-row-from-data [row aligns widths]
  (if (table-type? row "table-row")
    row
    (apply table-row
           (map-indexed
            (fn [i cell]
              (wrap-table-cell cell (get aligns i) (get widths i)))
            (cells-of-row row)))))

(defn- expand-table-shorthand [opts]
  (let [cols (or (:columns opts) (:options opts) [])
        rows (or (:rows opts) (:items opts) [])
        footer (:footer opts)
        caption (or (:caption opts) (:text opts))
        rest-opts (dissoc opts :columns :rows :items :options :footer :caption :text)
        aligns (mapv #(when (map? %) (table-align-name (:align %))) cols)
        widths (mapv #(when (map? %) (:width %)) cols)
        header (when (seq cols)
                 (table-header (apply table-row (keep table-head-from-col cols))))
        body (when (seq rows)
               (apply table-body (map #(table-row-from-data % aligns widths) rows)))
        foot (when (some? footer)
               (table-footer (table-row-from-data footer aligns widths)))
        cap (when (some? caption)
              (if (table-type? caption "table-caption")
                caption
                (table-caption caption)))
        children (cond-> []
                   header (conj header)
                   body (conj body)
                   foot (conj foot)
                   cap (conj cap))]
    (assoc (table-section-opts rest-opts)
           :type :table
           :children children)))

(defn- table-shorthand? [opts children]
  (and (empty? children)
       (or (contains? opts :columns)
           (contains? opts :rows)
           (contains? opts :footer)
           (contains? opts :caption)
           (contains? opts :options)
           (contains? opts :items)
           (contains? opts :text))))

(defn table
  "Declarative Kit Table. Not virtualized — use `ui/data-table` for
  large row sets.

  Convenience APIs may simplify Kit, but they must not hide it.
  The Kit primitives are always available:

  (ui/table
    (ui/table-header
      (ui/table-row
        (ui/table-head \"Name\")
        (ui/table-head {:align :end} \"Amount\")))
    (ui/table-body
      (ui/table-row
        (ui/table-cell (ui/avatar \"Ada\") (ui/label \"Ada\"))
        (ui/table-cell {:align :end} \"$250\")))
    (ui/table-footer
      (ui/table-row
        (ui/table-cell {:span 2 :align :end} \"Total $250\")))
    (ui/table-caption \"Recent invoices\"))

  `table-head` and `table-cell` accept any clj-gpui children, not only
  strings. `:span` / `:align` / `:width` belong on the individual cell.
  `:accessibility-label` is Kit `Table::accessibility_label` (the name a
  screen reader announces). A visible `:caption` is not used as that name.

  `{:columns … :rows … :footer … :caption …}` remains as shorthand and
  expands into those primitives. Column `:span` applies to the header
  cell only, not every body cell. Column `:align` / `:width` copy onto
  plain string cells. A footer cell may span independently:

  (ui/table {:columns [{:label \"Name\"} {:label \"Amount\" :align :end}]
             :rows [[\"Ada\" \"$250\"] [\"Rich\" \"$150\"]]
             :footer [\"Total\" \"$400\"]
             :caption \"Recent invoices\"
             :accessibility-label \"Recent invoices\"})"
  [& args]
  (let [[opts children] (leading-opts args)]
    (if (table-shorthand? opts children)
      (expand-table-shorthand opts)
      (assoc (table-section-opts (dissoc opts :columns :rows :items :options
                                         :footer :caption))
             :type :table
             :children (flatten-children children)))))

(defn tree
  "Tree of nested `{id, label, items}` rows. `:expanded true` is the initial
  fold; later expand/collapse stays host-local until item identity changes.
  `:selected` is controlled. Nested ids apply when their ancestors are
  expanded (visible). `on-change` receives the clicked node's original id.

  (ui/tree [{:id :src :label \"src\" :expanded true
             :items [{:id :lib :label \"lib.rs\"}]}]
           {:selected :lib :on-change set-node!})"
  ([items]
   (tree items nil))
  ([items opts]
   (let [raw (or items [])
         opts (-> (or opts {})
                  (dissoc :items)
                  rewrite-selected
                  apply-control-size)
         selected (:value opts)
         opts (with-nested-option-callback (dissoc opts :value) raw)]
     (merge-widget {:type :tree
                    :value (wire-selected selected)
                    :items (into [] (keep tree-item) raw)}
                   opts))))

(defn sheet
  "Slide-over sheet on the overlay layer. Controlled by `open?`.

  Kit holds one active sheet. The last open sheet in
  tree order wins. `:placement` is `:left` / `:right` / `:top` /
  `:bottom` (default `:right`). `:footer` is a child node. Overlay
  click dismisses unless `:overlay-closable false`. `:overlay` is the
  dimmer (Kit `Sheet::overlay`; omit = true), distinct from
  `:overlay-closable`. `:resizable` is Kit `Sheet::resizable` (omit =
  true). `:on-close` is 0-arg; `:on-open-change` receives `false` on
  dismiss.

  (ui/sheet open?
    {:title \"Inspect\" :placement :right :overlay false :on-close hide!}
    (ui/label \"Details\"))"
  [open?-or-opts & args]
  (let [[open? opts children]
        (controlled-overlay-args open?-or-opts args)
        footer (:footer opts)
        opts (-> opts
                 (dissoc :footer)
                 rewrite-open
                 apply-control-size)]
    (cond-> (merge {:type :sheet
                    :open open?
                    :children (flatten-children children)}
                   opts
                   {:open open?})
      (ui-node? footer) (assoc :footer footer)
      (and (some? footer) (not (ui-node? footer)))
      (assoc :footer (first (flatten-children [footer]))))))

(defn notification
  "Toast on the overlay stack. Presence in the tree shows it unless
  `:open? false`. `:variant` is `:info` (default), `:success`,
  `:warning`, or `:error`. `:autohide` defaults true. Unchanged
  title/message/variant/autohide/placement/icon is not re-pushed (that
  would reset the hide timer). `:placement` is a Kit Anchor
  (`:top-right`, `:bottom-right`, …). `:icon` is a kebab icon name.
  Dismiss fires 0-arg `:on-close`. Click fires 0-arg `:on-click`.

  (ui/notification {:variant :success :title \"Saved\" :message \"ok\"
                    :placement :bottom-right :icon :check})"
  ([message-or-opts]
   (if (map? message-or-opts)
     (let [opts (rewrite-open (rewrite-anchor (apply-control-size message-or-opts)))]
       (merge {:type :notification} opts))
     {:type :notification :message (str message-or-opts)}))
  ([message opts]
   (merge {:type :notification :message (str message)}
          (rewrite-open (rewrite-anchor (apply-control-size (or opts {})))))))

(defn number-input
  "Numeric field with step buttons. `on-change` receives a number.
  `:min` / `:max` / `:step` clamp stepper clicks. Typed values emit
  when they parse as a number. Kit chrome: `:appearance`, `:prefix` /
  `:suffix` strings, `:icon` as the prefix when `:prefix` is omitted,
  `:focus-ring` (omit = Kit true).

  (ui/number-input 42 {:min 0 :max 100 :step 1 :on-change set!})
  (ui/number-input 12 {:prefix \"$\" :suffix \"USD\"})"
  ([value]
   {:type :number-input :value (or value 0) :text (str (or value 0))})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :number-input
                    :value (or value 0)
                    :text (str (or value 0))}
                   (field-opts on-change-or-opts))
     {:type :number-input
      :value (or value 0)
      :text (str (or value 0))
      :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :number-input
                  :value (or value 0)
                  :text (str (or value 0))
                  :on-change on-change}
                 (field-opts opts))))

(defn rating
  "Star rating. `value` is 0..=`:max` (default 5). `:on-change` receives
  the new integer. Optional `:color` is a hex fill.

  Kit clamps `.value()` to the current max (default 5), so the host
  applies `:max` before `:value`. `(ui/rating 8 {:max 10})` is 8, not 5.

  (ui/rating 3 {:max 5 :on-change set!})"
  ([value]
   {:type :rating :value (or value 0)})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :rating :value (or value 0)} on-change-or-opts)
     {:type :rating :value (or value 0) :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :rating :value (or value 0) :on-change on-change}
                 opts)))

(defn stepper
  "Step progress. `value` is the selected item id. `:on-change` receives
  that original id. `:orientation :vertical` stacks the steps.

  (ui/stepper :pay
    {:items [{:id :cart :label \"Cart\"}
             {:id :pay :label \"Pay\"}
             {:id :done :label \"Done\"}]
     :on-change set-step!})"
  ([value]
   {:type :stepper :value (wire-id value) :items []})
  ([value opts]
   (let [opts (if (map? opts) opts {:on-change opts})
         raw (or (:items opts) (:options opts) [])
         opts (with-id-callbacks (dissoc opts :items :options) raw [:on-change])]
     (merge-widget {:type :stepper
                    :value (wire-id value)
                    :items (option-items raw)}
                   opts))))

(defn pagination
  "Page navigation. `page` is 1-based (Kit default 1). `:total` is the
  page count (Kit default 1; Kit clamps both to ≥1). `:on-change`
  receives the new page number. `:compact true` is prev/next only.
  `:visible-pages` is the max numbered buttons (Kit default 5).

  (ui/pagination 3 {:total 10 :on-change set-page!})
  (ui/pagination 3 {:total 10 :compact true})"
  ([page]
   {:type :pagination :value (or page 1)})
  ([page on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :pagination :value (or page 1)} on-change-or-opts)
     {:type :pagination :value (or page 1) :on-change on-change-or-opts}))
  ([page on-change opts]
   (merge-widget {:type :pagination :value (or page 1) :on-change on-change}
                 opts)))

(defn otp-input
  "Fixed-length digit cells. `:on-change` fires when every cell is
  filled (crate complete-only). `:count` defaults to 6 (clamped 1–12).
  `:masked true` hides digits. `:groups` is Kit `groups` (omit = Kit 2;
  `:groups 0` is forwarded and Kit clamps it to 1).
  `:focus-ring` omit = Kit true. `:on-blur` receives the current string.

  (ui/otp-input code {:count 6 :masked true :on-change set!})
  (ui/otp-input code {:count 6 :groups 3})"
  ([value]
   {:type :otp-input :value (str (or value "")) :text (str (or value ""))})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :otp-input
                    :value (str (or value ""))
                    :text (str (or value ""))}
                   on-change-or-opts)
     {:type :otp-input
      :value (str (or value ""))
      :text (str (or value ""))
      :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :otp-input
                  :value (str (or value ""))
                  :text (str (or value ""))
                  :on-change on-change}
                 opts)))

(defn- featured-color-opts
  "Keep `:featured-colors` as a hex list. Do not copy onto host `:color`.
  `:anchor` becomes wire `:placement` (Kit `ColorPicker::anchor`)."
  [opts]
  (let [opts (rewrite-anchor (or opts {}))
        colors (:featured-colors opts)]
    (cond-> opts
      (sequential? colors)
      (assoc :featured-colors (mapv str colors))
      (keyword? (:icon opts)) (update :icon wire-id))))

(defn color-picker
  "Hex color (`\"#3366ff\"`). `on-change` receives a hex string or `nil`.

  `:featured-colors` is a hex list for Kit `featured_colors`. Omitted
  keeps Kit's default swatches; `[]` shows none. Nested so it is not
  layout/host `:color`. `:icon`, `:accessibility-label`, and
  `:placement` (or `:anchor`) are Kit `icon` / `accessibility_label` /
  `anchor` (omit anchor = Kit `TopLeft`).

  (ui/color-picker \"#3366ff\" {:on-change set!
                                :featured-colors [\"#3366ff\" \"#22c55e\"]})"
  ([value]
   {:type :color-picker :value value})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :color-picker :value value}
                   (featured-color-opts on-change-or-opts))
     {:type :color-picker :value value :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :color-picker :value value :on-change on-change}
                 (featured-color-opts opts))))

(defn date-picker
  "ISO date `\"YYYY-MM-DD\"`. `:range true` (or `:multiple`) uses
  `[start end]` (missing bounds are JSON `null`). `on-change` receives
  that same JSON shape. Display format is `%Y-%m-%d`.
  `:number-of-months` is Kit calendar months (omit = 1).
  `:first-day-of-week` is `sun`…`sat` or 0–6 from Sunday (omit = Sunday;
  changing it recreates the picker). `:appearance` is Kit field chrome
  (omit = true). `:cleanable` is Kit's clear button (omit = false).
  `:focus-ring` is Kit `FocusableExt` (omit = true).

  (ui/date-picker \"2026-09-02\" {:on-change set!})
  (ui/date-picker [\"2026-01-01\" \"2026-01-31\"] {:range true})
  (ui/date-picker date {:number-of-months 2 :first-day-of-week :mon})
  (ui/date-picker date {:cleanable true})"
  ([value]
   {:type :date-picker :value value})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :date-picker :value value} on-change-or-opts)
     {:type :date-picker :value value :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :date-picker :value value :on-change on-change}
                 opts)))

(defn editor
  "Code editor wrapping Kit `Editor` / `EditorState`. Optional `:lsp`
  functions provide native language features; see docs/editor-providers.md. `:language` is a highlighter name (`\"rust\"`, `\"json\"`,
  `\"markdown\"`, `\"clojure\"`; omitted is `\"text\"`). Kit's
  `tree-sitter-languages` bundle and a Clojure grammar are enabled. Clojure
  auto-pairs `()`, `[]`, `{}` and double quotes outside strings/comments,
  and indents after opening delimiters. `:auto-close` and `:smart-indent`
  default to true independently; explicit false is applied live without
  replacing editor state. `:soft-wrap`, `:folding`, `:line-number`, and
  `:indent-guides` default true; `:show-whitespaces` and `:hard-tabs` default
  false. `:tab-size` defaults 2, `:wrapping-indent` is `:same` or `:none`.
  `:scroll-beyond-last-line` and `:cursor-surrounding-lines` take row counts.
  `:selected-range [start end]` uses UTF-8 byte offsets; change
  `:selection-generation` to repeat it. `:diagnostics` contains standard LSP
  diagnostics; `:decorations` contains byte-range highlight maps. See
  docs/editor-providers.md for annotation shapes and update semantics.
  `on-change` receives the string. Multi-cursor
  editing is native: Option-click adds a cursor, Option-drag makes a column
  selection, and Cmd-Option-Up/Down adds a cursor vertically on macOS
  (Ctrl-Option or Shift-Option Up/Down are cross-platform aliases). Kit chrome: `:appearance`, `:bordered` (omit =
  Kit true), `:readonly`, `:accessibility-label`, and `:context-menu`.
  `:search` controls the native search session: `:query`, `:case-insensitive`,
  `:open`, `:replace-mode`, `:action` (`:next`, `:previous`, `:replace`,
  `:replace-all`, `:close`), `:replacement`, and `:generation`. Change the
  generation to repeat an action. `:on-paste` and `:paste-policy` work as on input.

  (ui/editor src {:language \"rust\" :height 200 :on-change set!})
  (ui/editor src {:language \"rust\" :readonly true})"
  ([value]
   {:type :editor :text (str (or value ""))})
  ([value on-change-or-opts]
   (if (map? on-change-or-opts)
     (merge-widget {:type :editor :text (str (or value ""))} on-change-or-opts)
     {:type :editor :text (str (or value "")) :on-change on-change-or-opts}))
  ([value on-change opts]
   (merge-widget {:type :editor :text (str (or value "")) :on-change on-change}
                 opts)))

(defn virtual-list
  "Variable-height virtualized rows `{id, label, height?}`. Default
  row height is 36px. Rows stack vertically unless `:orientation
  :horizontal`. `:selected` / `on-change` restore original ids.

  (ui/virtual-list items {:selected id :on-change set! :height 200})"
  ([items]
   (virtual-list items nil))
  ([items opts]
   (let [raw (or items [])
         opts (-> (or opts {})
                  rewrite-selected
                  apply-control-size)
         selected (:value opts)
         opts (with-option-callback (dissoc opts :items :options :value) raw)]
     (merge-widget {:type :virtual-list
                    :value (wire-id selected)
                    :items (option-items raw)}
                   opts))))

(defn- chart-opts
  "Stringify Kit alignment keys and normalize `:links` / `:series` items."
  [opts]
  (let [opts (or opts {})]
    (cond-> opts
      (keyword? (:alignment opts)) (update :alignment name)
      (keyword? (:node-align opts)) (update :node-align name)
      (keyword? (:value-scale opts)) (update :value-scale name)
      (keyword? (:stroke-style opts)) (update :stroke-style name)
      (keyword? (:fill-gradient opts)) (update :fill-gradient name)
      (keyword? (:fill-gradient-mode opts)) (update :fill-gradient-mode name)
      (some? (:fill opts)) (update :fill chart-fill)
      (seq (:links opts)) (update :links option-items)
      (seq (:series opts)) (update :series option-items))))

(defn- chart-presentation [points opts]
  (mapv (fn [point]
          (reduce (fn [point key]
                    (if-let [f (when (fn? (get opts key)) (get opts key))]
                      (assoc point key (f point))
                      point))
                  (if (map? point) point (option-item point))
                  [:tooltip-title :tooltip-value :tooltip-value-color :tooltip-content :label-color]))
        points))

(defn chart
  "Series chart. `kind` is `:line` (default), `:bar`, `:area`, `:pie`,
  `:radar`, `:candlestick`, `:sankey`, `:radial-bar`, or `:scatter`.

  Convenience helpers (`horizontal-bar-chart`, `radar-chart`, …) stay;
  `ui/chart` itself does not hide Kit 0.6 builders. Points are
  `{id, label, value}` maps (`:values` for multi-series area/radar).
  Bar charts take Kit `:alignment` (`:bottom` default, `:left` for
  horizontal bars growing right). `:labels true` paints values on bars
  or pie slice labels. Bar points may set `:display` (Kit
  `BarChart::label`; omitted formats the value) and `:fill` (hex,
  `{:color}`, or two `{color, at}` stops with `:space :bar|:chart`).
  `:space :bar` is stop 0 = base (zero) and stop 1 = tip when `:angle`
  is omitted; a negative value flips that default angle 180°. An
  explicit `:angle` is bar-local and chooses the gradient direction.
  `:space :chart` remaps those two stops through pixel bounds on the
  alignment value axis and always uses `BarAlignment::gradient_angle`
  (`:angle` is dropped). Chart-level `:fill` is the default when a
  point omits `:fill` / `:color`. `:fill-gradient` still maps to Kit
  `fill_gradient` and replaces `fill`. Radar dimensions may use
  `:values [a b]` (or `:value [a b]`) with `:series` names/colors/fills. Candlesticks use
  `:open` / `:high` / `:low` / `:close`. Sankey nodes are `points`;
  flows are `:links [{:source :target :value}]`.

  Kit-named options include `:name`, `:stroke`, `:stroke-style`
  (`:natural` / `:linear` / `:step-after`), `:dot`, `:tick-margin`
  (clamped to ≥1 on the host), `:x-axis`, `:grid`, `:corner-radii`,
  `:fill-gradient` (stop `at` is unclamped), `:fill` (bar solid/gradient
  fill; `fill-gradient` wins when set), `:inner-radius` (donut),
  `:outer-radius`, `:pad-angle`, `:label-color`, `:label-gap`,
  `:grid-levels`, `:body-width-ratio` (unclamped), `:interactive`
  (Kit hover tooltip; default off), and Sankey `:node-width` /
  `:node-padding` / `:iterations` / `:node-corner-radius` /
  `:link-opacity` / `:min-link-width` / `:label-lines`. Pie slices may
  set per-item `:inner-radius` / `:outer-radius` and `:color` (Kit
  `chart_2` when omitted). Radar `:content` is any clj-gpui widget.

  (ui/chart :line [{:id :a :label \"A\" :value 10}] {:height 180})
  (ui/chart :bar dirs {:alignment :left :labels true :value-axis true})"
  ([kind points]
   (chart kind points nil))
  ([kind points opts]
   (merge-widget {:type :chart
                  :variant (if (keyword? kind) (name kind) (str (or kind "line")))
                  :items (option-items (chart-presentation (or points []) opts))}
                 (chart-opts (apply dissoc opts (filter #(fn? (get opts %))
                                                        [:tooltip-title :tooltip-value :tooltip-value-color :tooltip-content :label-color]))))))

(defn line-chart
  "See `chart` with `:line`. Kit default has no dots; pass `:dot true` to show them."
  ([points] (chart :line points nil))
  ([points opts] (chart :line points opts)))

(defn bar-chart
  "See `chart` with `:bar`. Point `:display` is Kit `BarChart::label`;
  `:fill` is Kit `fill` (hex or a two-stop map). `:fill-gradient` is the
  separate Kit `fill_gradient` builder."
  ([points] (chart :bar points nil))
  ([points opts] (chart :bar points opts)))

(defn horizontal-bar-chart
  "Bar chart with Kit `:alignment :left` (bars grow right).

  Same points as `bar-chart`. Intended for category lists such as
  directory sizes in cljdu.

  (ui/horizontal-bar-chart [{:id :src :label \"src\" :value 412}]
                           {:labels true :value-axis true})"
  ([points] (chart :bar points {:alignment :left}))
  ([points opts] (chart :bar points (merge {:alignment :left} opts))))

(defn area-chart
  "See `chart` with `:area`. Multiple `:values` plus `:series` overlay Kit `y()` series."
  ([points] (chart :area points nil))
  ([points opts] (chart :area points opts)))

(defn pie-chart
  "See `chart` with `:pie`. `:inner-radius` makes a donut; `:labels true` draws slice labels.
  Per-slice `:inner-radius` / `:outer-radius` map to Kit `inner_radius_fn` / `outer_radius_fn`.
  Omit slice `:color` to keep Kit `chart_2`. Omitted `:outer-radius` uses Kit's laid-out chart height × 0.4. With partial per-slice radii, other slices use the node radius or declared/default viewport height × 0.4."
  ([points] (chart :pie points nil))
  ([points opts] (chart :pie points opts)))

(defn radar-chart
  "See `chart` with `:radar`. Dimension `:content` is a Kit `RadarLabel::Element`
  (badge, avatar, and other clj-gpui widgets)."
  ([points] (chart :radar points nil))
  ([points opts] (chart :radar points opts)))

(defn candlestick-chart
  "See `chart` with `:candlestick`. Points need `:open` `:high` `:low` `:close`.
  `:body-width-ratio` and `:x-axis` map to Kit (ratio is not clamped)."
  ([points] (chart :candlestick points nil))
  ([points opts] (chart :candlestick points opts)))

(defn sankey-chart
  "See `chart` with `:sankey`. `points` are nodes; pass `:links` in `opts`.
  Node `:label-lines` is Kit custom `SankeyLabel`s."
  ([points] (chart :sankey points nil))
  ([points opts] (chart :sankey points opts)))

(defn radial-bar-chart
  "See `chart` with `:radial-bar`. Concentric radial progress rings.
  Points are `{:id :label :value :color?}`. Options include `:max`,
  `:inner-radius`, `:outer-radius`, `:start-angle` / `:end-angle` (radians),
  `:track` (default true), `:interactive`, `:appear`, `:appear-key`, and
  `:accessibility-label`."
  ([points] (chart :radial-bar points nil))
  ([points opts] (chart :radial-bar points opts)))

(defn scatter-chart
  "See `chart` with `:scatter`. Points have numeric `:x` and `:y` (or `:value`
  / `:values` for multi-series with `:series`). Options include `:x-domain`,
  `:y-domain`, `:y-axis`, `:y-tick-format`, `:name`, `:stroke`, `:interactive`,
  `:appear`, `:appear-key`, and `:accessibility-label`."
  ([points] (chart :scatter points nil))
  ([points opts] (chart :scatter points opts)))

(defn markdown
  "Markdown `TextView`. `:selectable` is Kit text selection (omit = true).
  `:frontmatter true` enables YAML frontmatter parsing and structured
  rendering; omitted/false preserves ordinary Markdown behavior.
  `:height` or `:flex 1` makes it scroll. `:extensions` provides source-targeted
  block/inline widgets; see docs/widget-composition.md. `:text-style`,
  `:text-motion`, `:stream-fade`, `:scrollable`, `:max-lines`, `:mdx`,
  `:selection-format`, `:code-block-actions`, `:table-actions` and
  `:on-link-click` forward the corresponding native controls.

  (ui/markdown \"# Hello\")
  (ui/markdown body {:selectable false})"
  ([text]
   {:type :markdown :text (str (or text ""))})
  ([text opts]
   (let [body (str (or text ""))
         extensions (:extensions opts)
         extensions (if (fn? extensions) (extensions body) extensions)]
     (cond-> (merge {:type :markdown :text body} (dissoc (or opts {}) :extensions))
       (some? extensions) (assoc :items (option-items extensions))))))

(defn html
  "HTML `TextView`. Same `:selectable` / layout notes as `markdown`.

  (ui/html \"<p>Hi</p>\")"
  ([text]
   {:type :html :text (str (or text ""))})
  ([text opts]
   (merge {:type :html :text (str (or text ""))} (or opts {}))))

(defn sidebar
  "App sidebar of `{id, label, icon?, icon-svg?, style?, label-style?}` rows.
  `:style` applies to the item container and `:label-style` only to its label;
  both preserve native selected/disabled state. `:side` is `:left` (default)
  or `:right`. `:collapsed` shrinks chrome. `:collapsible` is Kit
  `SidebarCollapsible`: `true` / `:icon` (default), `false` / `:none`,
  or `:offcanvas`. `:none` stays expanded and ignores `:collapsed`
  (including the host title). Title text is hidden only for effective
  icon-collapse. `:selected` / `on-change` restore original ids.
  `:title` is a header string.
  The sidebar owns its scrolling; use `:flex 1` to fill remaining height
  or `:height` for a fixed viewport. Do not wrap it in `ui/scroll`.

  (ui/sidebar items {:selected id :side :left :collapsible :offcanvas
                     :on-change set!})"
  ([items]
   (sidebar items nil))
  ([items opts]
   (let [raw (or items [])
         opts (-> (or opts {})
                  (dissoc :items)
                  rewrite-selected
                  apply-control-size)
         selected (:value opts)
         opts (with-nested-option-callback (dissoc opts :value) raw)]
     (merge-widget {:type :sidebar
                    :value (wire-id selected)
                    :items (option-items raw)}
                   opts))))

(defn settings
  "Settings pages. Each page is `{id, label, items}` where `items` are
  fields or groups (`{:label \"Alerts\" :items [fields]}`). Field
  `:variant` is `:switch`, `:checkbox`, `:number`, `:dropdown`,
  `:select`, or `:input`. A dropdown's option `:items` do **not** make
  it a group — set `:variant :dropdown` (or `:select`). Groups are
  wrappers without a field variant. `:on-change` receives
  `{:id field-id :value …}` with original field ids and dropdown
  option ids. `:sidebar-width` is Kit `Settings::sidebar_width` in
  pixels (omit = Kit 250), not the host wrapper `:width`.
  `:sidebar-size-range` is Kit `sidebar_size_range` as `[min max]` or
  `{:min :max}` pixels (omit / reversed / negative = Kit `160..360`).
  `:group-variant` is Kit `with_group_variant` (`:normal` / `:fill` /
  `:outline`; omit = Kit normal). Nested so it is not a field `:variant`.

  (ui/settings pages {:on-change (fn [{:keys [id value]}])
                      :sidebar-width 200
                      :sidebar-size-range [140 280]
                      :group-variant :fill})"
  ([pages]
   (settings pages nil))
  ([pages opts]
   (let [raw (or pages [])
         opts (or opts {})
         opts (cond-> opts
                (not (contains? opts :searchable)) (assoc :searchable true)
                (keyword? (:group-variant opts)) (update :group-variant name))
         opts (assoc opts :on-change (wrap-settings-callback (:on-change opts) raw))]
     (merge-widget {:type :settings :items (option-items raw)}
                   (dissoc opts :items :pages)))))

(defn dock
  "Dock area. Items are `{id, label, side, content}` maps. `:side` is
  `:left`, `:right`, `:bottom`, or `:center` (default). Panel bodies
  accept arbitrary widgets, including retained editors and collections.
  `:selected` selects a panel id. Items also accept `:header`, `:suffix`,
  `:title-style`, `:title-bar`, `:inner-padding`, `:closable`, `:zoomable`,
  `:visible`, `:tab-name`, and `:zoom-control`. `:on-layout-change` emits a
  layout dump which `:dock-layout` restores; `:on-panel-event` reports panel
  lifecycle. `:dock-options` controls locking and dock regions. See
  docs/widget-composition.md.

  (ui/dock {:items [{:id :files :side :left :label \"Files\"
                     :content (ui/markdown \"…\")}]})"
  ([opts]
   (let [opts (if (map? opts) opts {})
         raw (or (:items opts) [])]
     (merge-widget {:type :dock :items (option-items raw)}
                   (dissoc (rewrite-selected opts) :items)))))

(defn resizable
  "Split panes. `:orientation` is `:horizontal` (default) or
  `:vertical`. Child `:width` / `:height` / `:size` is the initial
  panel size in px. `:on-change` receives a vector of px sizes.

  (ui/resizable {:orientation :horizontal :on-change (fn [sizes])}
    child1 child2)"
  [opts-or-child & children]
  (let [[opts kids]
        (if (and (map? opts-or-child) (not (ui-node? opts-or-child)))
          [opts-or-child children]
          [{} (cons opts-or-child children)])]
    (merge-widget {:type :resizable
                   :children (flatten-children kids)}
                  (apply-control-size opts))))

(defn- node-type?
  [x expected]
  (and (ui-node? x) (= (name (:type x)) expected)))

(defn- text-then-opts
  "Split `(text)`, `(text opts)`, `(opts & children)`, or children."
  [args]
  (let [a (first args)
        b (second args)]
    (cond
      (and (string? a) (map? b) (not (ui-node? b)))
      [b (cons a (drop 2 args))]
      :else (leading-opts args))))

(defn- style-slot
  "Nested Kit style / shimmer / jump-button-renderer map. Named `:size`
  becomes `:control-size` so pixel `:size` stays numeric. `:label` is
  rewritten to `:text` so a jump-button renderer can use Kit
  `Button::label` (the scroller `:jump-button-label` is the tooltip)."
  [m]
  (when (map? m)
    (let [m (apply-control-size m)
          label (:label m)
          text (cond
                 (contains? m :text) (:text m)
                 (keyword? label) (name label)
                 (some? label) (str label)
                 :else nil)]
      (cond-> (dissoc m :label)
        (some? text) (assoc :text text)
        (keyword? (:variant m)) (update :variant name)
        (keyword? (:icon m)) (update :icon wire-id)
        (keyword? (:align m)) (update :align name)
        (keyword? (:justify m)) (update :justify name)
        (keyword? (:font-weight m)) (update :font-weight name)
        (keyword? (:font-family m)) (update :font-family str)
        (keyword? (:whitespace m)) (update :whitespace name)
        (keyword? (:text-overflow m)) (update :text-overflow name)
        (keyword? (:overflow m)) (update :overflow name)
        (keyword? (:highlights-match m)) (update :highlights-match name)))))

(defn- chat-opts
  [opts]
  (let [opts (apply-control-size (or opts {}))]
    (cond-> opts
      (keyword? (:alignment opts)) (update :alignment name)
      (keyword? (:variant opts)) (update :variant name)
      (keyword? (:side opts)) (update :side name)
      (keyword? (:status opts)) (update :status name)
      (keyword? (:orientation opts)) (update :orientation name)
      (keyword? (:loading-style opts)) (update :loading-style name)
      (keyword? (:role opts)) (update :role name)
      (some? (:icon opts)) (assoc :icon (wire-id (:icon opts)))
      (contains? opts :scroll-to-item)
      (assoc :scroll-to-item (let [item (:scroll-to-item opts)]
                               (cond
                                 (nil? item) nil
                                 (number? item) item
                                 :else (wire-id item))))
      (keyword? (:scroll-generation opts)) (update :scroll-generation name)
      (some? (:follow-child opts)) (update :follow-child wire-id)
      (keyword? (:follow-generation opts)) (update :follow-generation name)
      (some? (:stack-style opts)) (update :stack-style style-slot)
      (some? (:shimmer-style opts)) (update :shimmer-style style-slot)
      (some? (:separator-style opts)) (update :separator-style style-slot)
      (some? (:content-style opts)) (update :content-style style-slot)
      (some? (:list-style opts)) (update :list-style style-slot)
      (some? (:row-style opts)) (update :row-style style-slot)
      (some? (:jump-button-style opts)) (update :jump-button-style style-slot)
      (some? (:jump-button-renderer opts)) (update :jump-button-renderer style-slot))))

(defn- ensure-slot
  [pred ctor x]
  (cond
    (nil? x) nil
    (pred x) x
    (and (sequential? x) (not (string? x)) (not (ui-node? x))) (apply ctor x)
    :else (ctor x)))

(defn message-avatar
  "Circular sender slot beside a `ui/message`. Children are typically
  `ui/avatar`. Kit `.avatar` wraps any element; this node is
  `.avatar_slot`.

  (ui/message-avatar (ui/avatar \"Ada\"))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :message-avatar
           :children (flatten-children children))))

(defn message-header
  "Muted extra-small metadata row (sender, timestamp). `:content-inset`
  is Kit `content_inset`; omit to inherit from a ghost bubble.

  (ui/message-header \"Ada\" \"10:24 AM\")
  (ui/message-header {:content-inset false} \"Ada\")"
  [& args]
  (let [[opts children] (text-then-opts args)]
    (assoc (chat-opts opts)
           :type :message-header
           :children (flatten-children children))))

(defn message-footer
  "Muted extra-small footer (delivery, actions). Same `:content-inset`
  as `ui/message-header`. This is a child node, not sheet `:footer`.

  (ui/message-footer \"Delivered\")"
  [& args]
  (let [[opts children] (text-then-opts args)]
    (assoc (chat-opts opts)
           :type :message-footer
           :children (flatten-children children))))

(defn message-content
  "Message body. A `ui/bubble` child is Kit `MessageContent::bubble` so
  a Ghost variant still strips header/footer inset. Other children are
  arbitrary widgets.

  (ui/message-content (ui/bubble \"Hello\"))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :message-content
           :children (flatten-children children))))

(defn bubble-content
  "Visible bubble surface (padding, radius, colors). Direct children of
  `ui/bubble` append through Kit `ParentElement` after an explicit
  content slot, so this node's style is kept.

  (ui/bubble-content {:bg \"#1a1b26\"} \"Hello\")"
  [& args]
  (let [[opts children] (text-then-opts args)]
    (assoc (chat-opts opts)
           :type :bubble-content
           :children (flatten-children children))))

(defn bubble-reactions
  "Reaction pill on a bubble edge. `:side` is `:top` / `:bottom`
  (Kit default bottom). `:alignment` is `:start` / `:end` (Kit default
  end). `ui/button` children use Kit `.action` (pill geometry).

  (ui/bubble-reactions \"👍\")
  (ui/bubble-reactions {:side :top} (ui/button \"👍\" tap!))"
  [& args]
  (let [[opts children] (text-then-opts args)]
    (assoc (chat-opts opts)
           :type :bubble-reactions
           :children (flatten-children children))))

(defn bubble
  "Chat surface. `:variant` is `:filled` (default), `:secondary`,
  `:muted`, `:tinted`, `:outline`, `:ghost`, or `:destructive`.
  `:alignment` is `:start` / `:end`; leave unset inside `ui/message`
  so the row owns placement. `:reactions` expands to
  `ui/bubble-reactions`.

  (ui/bubble \"Outgoing\")
  (ui/bubble \"Incoming\" {:variant :secondary})
  (ui/bubble {:variant :ghost :reactions (ui/bubble-reactions \"👍\")}
    \"System\")"
  [& args]
  (let [[opts children] (text-then-opts args)
        reactions (ensure-slot #(node-type? % "bubble-reactions")
                               bubble-reactions
                               (:reactions opts))
        opts (chat-opts (dissoc opts :reactions))
        kids (cond-> (flatten-children children)
               reactions (conj reactions))]
    (assoc opts :type :bubble :children kids)))

(defn bubble-group
  "Vertical stack of bubbles from one sender. Kit default `gap_2`.

  (ui/bubble-group (ui/bubble \"One\") (ui/bubble \"Two\"))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :bubble-group
           :children (flatten-children children))))

(defn- ensure-message-avatar
  [x]
  (cond
    (nil? x) nil
    (node-type? x "message-avatar") x
    (node-type? x "avatar") (message-avatar x)
    (string? x) (message-avatar (avatar x))
    :else (ensure-slot #(node-type? % "message-avatar") message-avatar x)))

(defn message
  "Aligned chat row. Kit `Message`. Named `:avatar`, `:header`,
  `:content`, and `:footer` expand to slot nodes; they are not sheet
  `:footer`. `:alignment` is `:start` (default) or `:end`.   Bare
  children wrap in `ui/message-content`. A `ui/bubble` inside content
  is typed so Ghost still strips header/footer inset. `:stack-style` is
  a nested style map for Kit `with_stack_style`.

  (ui/message {:alignment :end
               :stack-style {:gap 8}
               :avatar (ui/avatar \"You\")
               :header (ui/message-header \"You\" \"10:25 AM\")
               :footer (ui/message-footer \"Delivered\")}
    (ui/bubble \"Outgoing\"))"
  [& args]
  (let [[opts children] (leading-opts args)
        named-avatar (ensure-message-avatar (:avatar opts))
        named-header (ensure-slot #(node-type? % "message-header")
                                  message-header
                                  (:header opts))
        named-content (ensure-slot #(node-type? % "message-content")
                                   message-content
                                   (:content opts))
        named-footer (ensure-slot #(node-type? % "message-footer")
                                  message-footer
                                  (:footer opts))
        opts (chat-opts (dissoc opts :avatar :header :content :footer))
        kids (flatten-children children)
        slot-names #{"message-avatar" "message-header" "message-content" "message-footer"}
        from-kids (group-by #(name (:type %))
                            (filter #(slot-names (name (:type %))) kids))
        rest (vec (remove #(slot-names (name (:type %))) kids))
        avatar (or (first (from-kids "message-avatar")) named-avatar)
        header (or (first (from-kids "message-header")) named-header)
        footer (or (first (from-kids "message-footer")) named-footer)
        contents (cond-> (vec (concat (when named-content [named-content])
                                      (from-kids "message-content")))
                   (seq rest) (conj (apply message-content rest)))
        children (cond-> []
                   avatar (conj avatar)
                   header (conj header)
                   true (into contents)
                   footer (conj footer))]
    (assoc opts :type :message :children (vec children))))

(defn message-group
  "Vertical stack of messages. Kit default `gap_2`.

  (ui/message-group (ui/message …) (ui/message …))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :message-group
           :children (flatten-children children))))

(defn attachment-media-overlay
  "Kit `AttachmentMedia::overlay` — an absolute centered layer. Ordinary
  children of `ui/attachment-media` stay `ParentElement::child`, even
  when `:src` is set.

  (ui/attachment-media {:src \"preview.png\"}
    (ui/attachment-media-overlay (ui/icon :loader)))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :attachment-media-overlay
           :children (flatten-children children))))

(defn attachment-media
  "Attachment preview. `:src` uses the same URL, filesystem-path, and
  embedded-asset rules as `ui/avatar`; prefix relative files with `./`.
  Ordinary children are always `ParentElement::child`. Kit `.overlay`
  is `ui/attachment-media-overlay` or the named `:overlay` slot. Named
  `:size` becomes `:control-size`; omit it so media inherits the parent
  `ui/attachment` size.

  (ui/attachment-media {:src \"preview.png\" :size :lg})
  (ui/attachment-media {:src \"preview.png\"
                        :overlay (ui/icon :loader)})
  (ui/attachment-media (ui/icon :file))"
  [& args]
  (let [[opts children] (leading-opts args)
        src (when-let [s (:src opts)]
              (let [text (str s)]
                (when (seq text) text)))
        overlay (:overlay opts)
        overlays (cond
                   (nil? overlay) []
                   (and (sequential? overlay)
                        (not (string? overlay))
                        (not (ui-node? overlay)))
                   (mapv #(ensure-slot (fn [x] (node-type? x "attachment-media-overlay"))
                                       attachment-media-overlay
                                       %)
                         overlay)
                   :else [(ensure-slot (fn [x] (node-type? x "attachment-media-overlay"))
                                       attachment-media-overlay
                                       overlay)])
        kids (into overlays (flatten-children children))]
    (cond-> (assoc (chat-opts (dissoc opts :src :overlay))
                   :type :attachment-media
                   :children kids)
      (some? src) (assoc :src src))))

(defn attachment-title
  "Attachment title. In-progress status inherits a loading shimmer from
  the parent attachment. `:shimmer-style` is Kit `ShimmerStyle`
  (`:duration`, `:highlight-color`, `:spread` / `:spread-px`,
  `:reverse`, `:once`).

  (ui/attachment-title \"report.pdf\")
  (ui/attachment-title {:shimmer-style {:duration 1.5}} \"report.pdf\")"
  [& args]
  (let [[opts children] (text-then-opts args)
        opts (chat-opts opts)
        kids (flatten-children children)
        text (or (:text opts)
                 (when (and (= 1 (count kids))
                            (node-type? (first kids) "label"))
                   (:text (first kids))))]
    (cond-> (assoc (dissoc opts :text)
                   :type :attachment-title
                   :children (if text [] kids))
      text (assoc :text (str text)))))

(defn attachment-description
  "Attachment description or status line.

  (ui/attachment-description \"Uploading\")"
  [& args]
  (let [[opts children] (text-then-opts args)
        opts (chat-opts opts)
        kids (flatten-children children)
        text (or (:text opts)
                 (when (and (= 1 (count kids))
                            (node-type? (first kids) "label"))
                   (:text (first kids))))]
    (cond-> (assoc (dissoc opts :text)
                   :type :attachment-description
                   :children (if text [] kids))
      text (assoc :text (str text)))))

(defn attachment-content
  "Attachment metadata slot. Typed `ui/attachment-title` /
  `ui/attachment-description` inherit status shimmer.

  (ui/attachment-content
    (ui/attachment-title \"report.pdf\")
    (ui/attachment-description \"Uploading\"))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :attachment-content
           :children (flatten-children children))))

(defn attachment-actions
  "Buttons on an attachment. Painted above the card click layer.

  (ui/attachment-actions (ui/button \"Cancel\" cancel!))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :attachment-actions
           :children (flatten-children children))))

(defn attachment
  "File or image card. `:status` is `:pending`, `:uploading`,
  `:processing`, `:failed`, or `:complete` (default). `:orientation`
  is `:horizontal` (default) or `:vertical`. Whole-card `:on-click`
  needs `:id` as well (Kit). Named size is `control-size`.

  (ui/attachment {:id \"file-1\" :status :uploading :on-click open!}
    (ui/attachment-media {:src \"preview.png\"})
    (ui/attachment-content (ui/attachment-title \"report.pdf\")
                           (ui/attachment-description \"Uploading\"))
    (ui/attachment-actions (ui/button \"Cancel\")))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :attachment
           :children (flatten-children children))))

(defn attachment-group
  "Horizontally scrollable row of attachments. Kit requires an id.

  (ui/attachment-group {:id \"files\"}
    (ui/attachment {:id \"a\"} …))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :attachment-group
           :children (flatten-children children))))

(defn marker-icon
  "Decorative icon slot inside `ui/marker`. `:icon` is a Kit icon name.

  (ui/marker-icon {:icon :info})"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :marker-icon
           :children (flatten-children children))))

(defn marker-content
  "Marker text slot. A string becomes Kit `MarkerContent::text` so a
  shimmer loading style can sweep it.

  (ui/marker-content \"Today\")"
  [& args]
  (let [[opts children] (text-then-opts args)
        opts (chat-opts opts)
        kids (flatten-children children)
        text (or (:text opts)
                 (when (and (= 1 (count kids))
                            (node-type? (first kids) "label"))
                   (:text (first kids))))]
    (cond-> (assoc (dissoc opts :text)
                   :type :marker-content
                   :children (if text [] kids))
      text (assoc :text (str text)))))

(defn marker
  "Conversation status / day separator. `:variant` is `:plain`
  (default), `:separator`, or `:border`. `:loading true` plus
  `:loading-style` `:spinner` (default) or `:shimmer`. `:role :status`
  takes effect with `:id`. `:shimmer-style` is Kit `ShimmerStyle`.
  `:separator-style` is a nested style map for the decorative lines.

  (ui/marker \"Today\" {:variant :separator})
  (ui/marker {:variant :plain :loading true
              :shimmer-style {:duration 1.2 :reverse true}}
    \"Thinking…\")"
  [& args]
  (let [[opts children] (text-then-opts args)
        opts (chat-opts opts)
        kids (flatten-children children)
        text (or (:text opts)
                 (when (and (= 1 (count kids))
                            (node-type? (first kids) "label"))
                   (:text (first kids))))]
    (cond-> (assoc (dissoc opts :text)
                   :type :marker
                   :children (if text [] kids))
      text (assoc :text (str text)))))

(defn message-scroller
  "Virtualized transcript (Kit `MessageScroller`). Host-held
  `MessageScrollerState` follows the tail by default. Children are
  rows (usually `ui/message`). Stable `:id` on each row is required
  for prepend (history) or append without `reset`. Index-only keys
  make prepend look like a replace. Omitted `:scrollbar` /
  `:jump-button` keep Kit true. `:jump-button-transition` is seconds
  (Kit default 0.2). `:bottom-fade` is a hex color. Nested style maps
  `:content-style`, `:list-style`, `:row-style`, and
  `:jump-button-style` are Kit `with_*_style`. Ordinary visual keys
  (`:padding`, `:gap`, `:bg`, `:border`, …) are Kit's MessageScroller
  root `Styled`, not the host viewport wrapper. `:jump-button-label`
  is the jump button tooltip. `:jump-button-renderer` is button chrome
  (`:variant`, `:size`, `:icon`, `:tooltip`, `:label` / `:text`) for
  `with_jump_button_renderer`; `:label` becomes wire `:text` and is
  Kit `Button::label` (visible / accessible name). `:scroll-to-item`
  is Kit `scroll_to_item` (opaque row `:id`, not trimmed, or 0-based
  index). `:scroll-to-end`
  true is Kit `scroll_to_end` (resume tail follow) and wins when both
  are set. Omitted / nil leaves native scroll (user drag, jump button).
  `:scroll-generation` (integer or string) re-applies the same target
  after the user has scrolled away — same shape as nav-stack
  `:replace-generation`. An unresolved or rejected `:scroll-to-item`
  is not marked applied, so the same request can succeed after
  append/load. Requests run after child-list sync. `:follow-child` is
  a row or descendant id whose top stays at the viewport top, including
  after wrapping changes. Target a paragraph row to follow whole paragraphs,
  or a word to follow wrapped lines. Pair with `:scroll-to-item` to realize
  its row. Following reserves a viewport of trailing space so the last row can
  also reach the top. `:follow-resume-delay` (seconds) lets wheel/trackpad
  scrolling suspend following until that delay after the last event;
  scrollbar pointer interaction suspends until release plus the delay.
  Change `:follow-generation` to resume immediately (keep it independent
  of playback-driven `:scroll-generation`). Omit the delay to keep following
  locked, or omit `:follow-child` to allow ordinary manual scrolling. Kit's
  constructor takes an arbitrary row renderer (`IntoElement`); scroller
  rows use the production renderer for arbitrary widgets, including editors
  and collections.

  (ui/message-scroller {:id \"chat\" :height 400
                        :jump-button-label \"Jump tooltip\"
                        :jump-button-renderer {:label \"Latest\"
                                              :variant :primary
                                              :size :small
                                              :icon :arrow-down}
                        :scroll-to-item \"m1\"
                        :scroll-generation 1}
    (ui/message {:id \"m1\"} (ui/bubble \"Hi\")))
  (ui/message-scroller {:id \"chat\" :scroll-to-end true
                        :scroll-generation 2}
    (ui/message {:id \"m1\"} (ui/bubble \"Hi\")))"
  [& args]
  (let [[opts children] (leading-opts args)]
    (assoc (chat-opts opts)
           :type :message-scroller
           :children (flatten-children children))))

(defn- nav-item-op
  [op]
  (cond
    (keyword? op) (name op)
    (string? op) op
    (sequential? op) (mapv nav-item-op op)
    :else op))

(def ^:private nav-item-style-keys
  [:bg :color :border :border-bottom :align :justify :font-weight :font-family
   :whitespace :text-overflow :overflow])

(defn- nav-item-case
  [m]
  (when (map? m)
    (reduce (fn [m k]
              (cond-> m (keyword? (get m k)) (update k name)))
            (cond-> m
              (keyword? (:phase m)) (update :phase name)
              (some? (:operation m)) (update :operation nav-item-op))
            nav-item-style-keys)))

(defn- nav-item-spec
  "Static Kit `NavStack::item` recipe. Not a per-frame callback.
  `:slide` is the showcase recipe. A map / vector of match arms is
  evaluated on the host from live `NavPage` phase, operation, index,
  and eased progress. A Clojure fn (or any non-recipe value) becomes
  `false` so an explicit `:item` still suppresses `:transition-style`."
  [item]
  (cond
    (nil? item) nil
    (boolean? item) item
    (fn? item) false
    (keyword? item) (name item)
    (string? item) item
    (sequential? item) {:match (into [] (keep nav-item-case) item)}
    (map? item) (cond-> (nav-item-case item)
                  (some? (:match item))
                  (update :match #(into [] (keep nav-item-case) %)))
    :else false))

(defn nav-page
  "A page template in a `ui/nav-stack` catalog. `:id` is required
  (keyword or string). Children use the production renderer, including retained inputs,
  editors, lists and tables.

  (ui/nav-page {:id :home} (ui/label \"Home\"))"
  [opts-or-child & children]
  (let [[opts kids]
        (if (and (map? opts-or-child) (not (ui-node? opts-or-child)))
          [opts-or-child children]
          [{} (cons opts-or-child children)])
        opts (apply-control-size opts)
        id (:id opts)]
    (cond-> (assoc (dissoc opts :id)
                   :type :nav-page
                   :children (flatten-children kids))
      (some? id) (assoc :id id))))

(defn nav-stack
  "Kit `NavStack`. `:stack` (or `:value`) is page ids root-first.
  Children are `ui/nav-page` templates, not the live trail. Omitted
  stack is the first page id. An empty `:stack []` clears the stack.
  An explicit trail that names an unknown page id is rejected (the
  native stack is left unchanged); only `[]` means clear.
  Clojure owns the trail; the host preserves the longest matching
  active prefix and applies a plan of Kit `push` / `pop` /
  `forward` / `pop_to_root` / `replace`. Rebuild (`clear` +
  immediate pushes) is last resort: empty current, explicit `[]`,
  or a root id that cannot be `replace`d. Multi-step pops keep
  popped entities on the forward branch (Kit order). Restoring
  that same trail is the same number of `forward` calls, not a
  rebuild. Growing by an id that matches the nearest Kit
  `forward_views()` entry restores that retained page (`forward`)
  unless `:reuse-forward false`, which forces a fresh `push` and
  discards the remainder of the forward branch — the same Kit
  operation you would call yourself. Omitted / true keeps
  automatic `forward` as the convenient default. `:replace-generation`
  is an integer or string token. Changing it while the current page
  id stays the same creates a fresh page entity and calls Kit
  `replace()` (forward is kept, `NavOperation::Replace` uses the
  configured motion). Leaving the token unchanged across rerenders
  is a no-op, so ordinary callback-id regeneration still only
  `replace_live`s the existing page. The host binds the token to
  the current `CljNavPage` entity (not the catalog page id); a later
  navigation to another history entry — including another instance
  of the same page id — keeps the previous entity binding across
  ordinary rerenders. The next generation bump rebinds rather than
  replacing that other entity. Setting the trail to just the root from depth > 2 is one `pop_to_root` transition
  (popped pages join forward, nearest first). `:on-forward-change`
  receives Kit `forward_views()` as a vector of original page ids,
  nearest first (the id `forward` would restore). Empty after first
  mount is not sent; a later Push/Rebuild that clears forward still
  notifies `[]`. Catalog page ids should be unique (duplicate
  templates share a lookup key; the last wins). Repeated ids on
  the active trail are valid and create distinct entities.
  `:transition` is seconds (Kit `Transition` only); omitted is an
  immediate swap. `:motion :immediate` forces Immediate even when
  a transition is set. `:item` is Kit `NavStack::item`: a static
  recipe the host evaluates each frame on the retained `NavPage`
  (`view()`, `index`, `phase`, `operation`, eased `progress`).
  It is not a Clojure callback — `export-tree` is not per-frame.
  `:item :slide` (or `:transition-style :slide`) is the showcase
  slide; a map of `:match` arms (or a vector of those arms)
  Styled-refines the same page (`:left` / `:opacity` number or
  `{:from :to}` lerp by progress, plus the ordinary clj-gpui
  Styled vocabulary: `:padding`, `:bg`, `:color`, `:align`, …).
  An explicit non-nil `:item` wins over `:transition-style`,
  including an unknown name or a dropped Clojure fn (`false` on
  the wire). Those do not fall back to Slide. Omitted both keeps
  Kit's default unchanged `NavPage` renderer. This is a
  host-evaluated recipe, not Kit's arbitrary
  `Fn(NavPage, &mut Window, &mut App) -> AnyElement`. `:overflow :hidden` or
  `:overflow-hidden true` clips; omitted does not. Pages use the production
  renderer and accept arbitrary widgets, including editors and collections.

  (ui/nav-stack {:id \"nav\" :stack [:home :detail] :transition 0.22
                 :item [{:phase :entering :operation [:push :replace]
                         :left {:from 1 :to 0}}
                        {:phase :exiting :operation :pop
                         :left {:from 0 :to 1}}]
                 :overflow :hidden
                 :on-forward-change #(reset! !forward %)}
    (ui/nav-page {:id :home} (ui/label \"Home\"))
    (ui/nav-page {:id :detail} (ui/label \"Detail\")))"
  [& args]
  (let [[opts children] (leading-opts args)
        pages (flatten-children children)
        page-ids (into [] (keep :id) pages)
        opts (with-id-callbacks opts pages [:on-forward-change])
        pages (mapv (fn [page]
                      (cond-> page
                        (contains? page :id) (update :id wire-id)))
                    pages)
        explicit? (or (contains? opts :stack) (contains? opts :value))
        raw (cond
              (contains? opts :stack) (:stack opts)
              (contains? opts :value) (:value opts)
              :else (first page-ids))
        opts (-> opts
                 (dissoc :stack)
                 apply-control-size)
        opts (cond-> opts
               (contains? opts :transition)
               (-> (dissoc :transition)
                   (assoc :duration (:transition opts)))
               (keyword? (:motion opts)) (update :motion name)
               (keyword? (:transition-style opts)) (update :transition-style name)
               (some? (:item opts)) (update :item nav-item-spec)
               (keyword? (:overflow opts)) (update :overflow name)
               (keyword? (:replace-generation opts)) (update :replace-generation name))]
    (cond-> (assoc opts
                   :type :nav-stack
                   :children pages)
      (or explicit? (some? raw)) (assoc :value (wire-selected raw)))))

;; Composable Kit primitives. Child-bearing slots use ordinary UI nodes.

(defn empty
  "Empty state; compose empty-header and empty-content."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty :children (flatten-children children)} opts)))

(defn empty-header
  "Empty state header: empty-media, empty-title and empty-description."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty-header :children (flatten-children children)} opts)))

(defn empty-media
  "Empty media. :variant :icon selects the framed icon presentation."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty-media :children (flatten-children children)} opts)))

(defn empty-title
  "Empty state title."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty-title :children (flatten-children children)} opts)))

(defn empty-description
  "Empty state description."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty-description :children (flatten-children children)} opts)))

(defn empty-content
  "Empty state actions and body."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :empty-content :children (flatten-children children)} opts)))

(defn collapsible
  "Controlled reveal. :open controls :content; children stay visible."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :collapsible :children (flatten-children children)} opts)))

(defn form
  "Native form. :orientation sets label layout; :columns sets the field grid."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :form :children (flatten-children children)} opts)))

(defn field
  "Native form field. :title, :description, :required, :col-span, :col-start and :col-end."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :field :children (flatten-children children)} opts)))

(defn button-group
  "Native button group. :multiple, :compact, :outline, :orientation; :on-change receives selected indices."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :button-group :children (flatten-children children)} opts)))

(defn input-group
  "Native input group: one input or textarea plus input-group-addon children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :input-group :children (flatten-children children)} opts)))

(defn input-group-addon
  "Input addon. :align is :inline-start, :inline-end, :block-start or :block-end."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :input-group-addon :children (flatten-children children)} opts)))

(defn input-group-button
  "Native addon action; inherits group disabled state."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :input-group-button :children (flatten-children children)} opts)))

(defn input-group-text
  "Native input addon text."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :input-group-text :children (flatten-children children)} opts)))

(defn carousel
  "Native carousel. :value is selected index; :on-change receives index; :looping and :orientation."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel :children (flatten-children children)} opts)))

(defn carousel-content
  "Carousel viewport; :track-style styles the inner track."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-content :children (flatten-children children)} opts)))

(defn carousel-item
  "Carousel slide; position follows child order."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-item :children (flatten-children children)} opts)))

(defn carousel-previous
  "Native previous-slide button."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-previous :children (flatten-children children)} opts)))

(defn carousel-next
  "Native next-slide button."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-next :children (flatten-children children)} opts)))

(defn carousel-pagination
  "Carousel pagination container."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-pagination :children (flatten-children children)} opts)))

(defn carousel-pagination-item
  "Carousel dot; :value is its slide index."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :carousel-pagination-item :children (flatten-children children)} opts)))

(defn calendar
  "Inline Kit calendar. Same ISO value and range shape as date-picker."
  ([value] (calendar value {}))
  ([value opts] (merge-widget {:type :calendar :value value} opts)))

(defn radio
  "Standalone native radio. :on-change receives its checked boolean."
  ([checked] (radio checked {}))
  ([checked opts] (merge-widget {:type :radio :checked (boolean-state checked)} opts)))

(defn dialog-content
  "Native Kit dialog-content primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-content :children (flatten-children children)} opts)))

(defn dialog-header
  "Native Kit dialog-header primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-header :children (flatten-children children)} opts)))

(defn dialog-title
  "Native Kit dialog-title primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-title :children (flatten-children children)} opts)))

(defn dialog-description
  "Native Kit dialog-description primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-description :children (flatten-children children)} opts)))

(defn dialog-footer
  "Native Kit dialog-footer primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-footer :children (flatten-children children)} opts)))

(defn sidebar-header
  "Native Kit sidebar-header primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-header :children (flatten-children children)} opts)))

(defn sidebar-footer
  "Native Kit sidebar-footer primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-footer :children (flatten-children children)} opts)))

(defn list-item
  "Native Kit list-item primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :list-item :children (flatten-children children)} opts)))

(defn list-separator-item
  "Native Kit list-separator-item primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :list-separator-item :children (flatten-children children)} opts)))

(defn searchable-list-item
  "Native Kit searchable-list-item primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :searchable-list-item :children (flatten-children children)} opts)))

(defn tab
  "Native Kit tab primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :tab :children (flatten-children children)} opts)))

(defn stepper-item
  "Native Kit stepper-item primitive with arbitrary widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :stepper-item :children (flatten-children children)} opts)))

(defn dialog-close
  "Kit DialogClose. Children or a button :trigger close the enclosing dialog."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-close :children (flatten-children children)} opts)))

(defn dialog-action
  "Kit DialogAction. Activating a child confirms the enclosing dialog."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :dialog-action :children (flatten-children children)} opts)))

(defn sidebar-group
  "Native Kit sidebar-group; accepts options and widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-group :children (flatten-children children)} opts)))

(defn sidebar-menu
  "Native Kit sidebar-menu; accepts options and widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-menu :children (flatten-children children)} opts)))

(defn sidebar-menu-item
  "Native Kit sidebar-menu-item; accepts options and widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-menu-item :children (flatten-children children)} opts)))

(defn sidebar-toggle-button
  "Native Kit sidebar-toggle-button; accepts options and widget children."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :sidebar-toggle-button :children (flatten-children children)} opts)))

(defn toolbar
  "Native command toolbar with wrapping Left/Right focus navigation.
  Controls inherit :size (default :small); buttons receive compact ghost
  styling. :disabled disables toolbar navigation; controls retain their own
  :disabled flags. Labels, separators and spacers keep source order."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :toolbar :children (flatten-children children)} opts)))

(defn toolbar-group
  "Semantic toolbar subgroup. :label or :accessibility-label names the group."
  [& args]
  (let [[opts children] (split-style-children args)]
    (merge-widget {:type :toolbar-group :children (flatten-children children)}
                  (cond-> opts (:label opts) (assoc :accessibility-label (str (:label opts)))))))

(defn time-field
  "Segmented native time editor. Value and :on-change use HH:mm, or HH:mm:ss
  with :time-precision :second. :hour-cycle is :h23 (default) or :h12;
  the wire value always uses 24-hour time. Supports :disabled, :invalid,
  :focus and control :size."
  ([value] (time-field value {}))
  ([value opts] (merge-widget {:type :time-field :value value} opts)))

(defn- questionnaire-question [question]
  (-> question
      (update :id wire-id)
      (update :label #(str (or % (:id question))))
      (update :choices #(mapv (fn [choice]
                                (let [choice (if (map? choice) choice {:id choice :label (str choice)})]
                                  (-> choice
                                      (update :id wire-id)
                                      (update :label (fn [label] (str (or label (:id choice)))))))) %))))

(defn questionnaire
  "Native questionnaire with choices, freeform inputs, validation and navigation.
  :questions is a vector of {:id :label :description :required :multiple
  :disabled :choices [{:id :label :description :disabled :selected}]
  :input {:label :placeholder :disabled}}. Optional :pattern and
  :validation-message validate freeform answers in the host.
  :answers maps question ids to {:choices [ids] :freeform text}.
  :current-item selects a question; :shortcuts is :letters or :numbers.
  :on-change receives {:item :answer :status}; :on-current-change receives
  {:previous :current}; :on-submit and :on-complete receive ordered vectors
  of {:item :answer :status}. IDs in these snapshots are wire strings.
  :questionnaire-errors maps ids to error messages; :questionnaire-action
  is {:action :next|:previous|:skip|:submit|:reset :generation n}.
  Without children, supplies the standard native parts automatically."
  [opts & children]
  (let [opts (cond-> opts
               (contains? opts :questions) (update :questions #(mapv questionnaire-question %))
               (some? (:current-item opts)) (update :current-item wire-id)
               (map? (:questionnaire-errors opts)) (update :questionnaire-errors #(into {} (map (fn [[k v]] [(wire-id k) v])) %))
               (map? (:answers opts)) (update :answers #(into {} (for [[k v] %]
                                                                   [(wire-id k) (update v :choices (fn [xs] (mapv wire-id xs)))]))))]
    (merge-widget {:type :questionnaire :children (flatten-children children)} opts)))

(defn- questionnaire-part [kind args]
  (let [[opts children] (split-style-children args)
        opts (cond-> opts
               (some? (:question opts)) (update :question wire-id)
               (some? (:value opts)) (update :value wire-id))]
    (merge-widget {:type kind :children (flatten-children children)} opts)))

(defn questionnaire-progress
  "Native Questionnaire progress part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-progress args))

(defn questionnaire-item
  "Native Questionnaire item part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-item args))

(defn questionnaire-title
  "Native Questionnaire title part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-title args))

(defn questionnaire-description
  "Native Questionnaire description part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-description args))

(defn questionnaire-choices
  "Native Questionnaire choices part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-choices args))

(defn questionnaire-choice
  "Native Questionnaire choice part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-choice args))

(defn questionnaire-choice-description
  "Native Questionnaire choice-description part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-choice-description args))

(defn questionnaire-input
  "Native Questionnaire input part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-input args))

(defn questionnaire-error
  "Native Questionnaire error part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-error args))

(defn questionnaire-previous
  "Native Questionnaire previous part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-previous args))

(defn questionnaire-next
  "Native Questionnaire next part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-next args))

(defn questionnaire-skip
  "Native Questionnaire skip part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-skip args))

(defn questionnaire-submit
  "Native Questionnaire submit part; :question selects its question id."
  [& args]
  (questionnaire-part :questionnaire-submit args))

(defn questionnaire-actions
  "Native layout for Questionnaire previous, skip, next and submit parts."
  [& args]
  (questionnaire-part :questionnaire-actions args))

(defn color-select
  "Framed color field. Shares color-picker values, featured colors and :on-change.
  Also accepts :placeholder and :accessibility-label."
  ([value] (color-select value {}))
  ([value opts] (assoc (color-picker value opts) :type :color-select)))

(defn diff
  "Readonly unified/Git patch viewer. Stable :id retains selection and scrolling.
  :diff-mode is :unified or :split; :context-lines defaults to 3.
  :diff-options configures parsing/presentation; :diff-action requests navigation.
  :annotations and :gutter-markers contain {:id :value {:path :side :line}
  :content widget}; range decorations use :diff-decorations.
  :on-change reports selection, file folding and conflict events."
  ([patch] (diff patch {}))
  ([patch opts]
   (merge-widget {:type :diff :text (str patch)}
                 (cond-> (dissoc opts :annotations :gutter-markers)
                   (contains? opts :annotations) (assoc :items (:annotations opts))
                   (contains? opts :gutter-markers) (assoc :options (:gutter-markers opts))))))

(defn speech-button
  "Native dictation toggle. :speech-id shares retained state with a waveform or
  indicator. :on-speech receives {:event :text/:error}; no capture until clicked.
  :show-when-unsupported displays a disabled control on unsupported platforms."
  ([] (speech-button {}))
  ([opts] (merge-widget {:type :speech-button} opts)))

(defn speech-waveform
  "Live microphone levels for :speech-id. :variant :liquid selects liquid motion."
  ([opts] (merge-widget {:type :speech-waveform} opts)))

(defn speech-indicator
  "Compact live voice indicator for :speech-id, suitable inside a stop button."
  ([opts] (merge-widget {:type :speech-indicator} opts)))

(defn resize-handle
  "Native standalone divider. :orientation is the resize axis; :placement is
  :leading or :trailing. :on-change receives window coordinates {:x :y} while
  dragging; the application owns the resized dimension."
  ([opts] (merge-widget {:type :resize-handle} opts)))

(defn grid-layout
  "Draggable, resizable dashboard grid (`GridLayout`). Give it a stable `:id`.
  Each item in `items` has `:id`, `:col`, `:row`, `:col-span`, `:row-span`,
  optional `:min-col-span` / `:min-row-span` / `:max-col-span` / `:max-row-span`,
  `:locked`, `:drag-handle-only`, and `:content` (any widget).
  Options: `:columns` (default 12), `:row-height` (px), `:compaction`
  (`:vertical` default, `:horizontal`, or `:none`), `:draggable`, `:resizable`,
  `:prevent-collision`, `:reflow`, `:selected`, `:on-change` (receives updated
  area maps), `:on-select` (receives selected item id or nil),
  `:accessibility-label`, `:accessibility-id`."
  ([items] (grid-layout items nil))
  ([items opts]
   (let [raw (or items [])
         opts (-> (or opts {})
                  rewrite-selected)
         selected (:value opts)
         opts (cond-> (dissoc opts :items :value)
                (keyword? (:compaction opts)) (update :compaction name)
                (false? (:compaction opts)) (assoc :compaction "none")
                (fn? (:on-select opts)) (update :on-select wrap-option-callback raw))]
     (merge-widget {:type :grid-layout
                    :value (wire-id selected)
                    :items (option-items raw)}
                   opts))))

(defn grid-drag-handle
  "Custom drag grip inside a `grid-layout` item with `:drag-handle-only true`.
  Automatically binds to the enclosing grid item; pass `:grid-id` and `:item-id`
  to target an item explicitly."
  [& args]
  (let [[style children] (split-style-children args)
        style (cond-> style
                (some? (:grid-id style)) (update :grid-id wire-id)
                (some? (:item-id style)) (update :item-id wire-id))]
    (assoc style
           :type :grid-drag-handle
           :children (flatten-children children))))

(defn live-region
  "Accessible live region (`LiveRegion`) whose text assistive technology
  announces when it changes without moving focus. Keep `:id` stable.
  Polite by default; pass `{:assertive true}` for urgent status."
  ([text] (live-region text nil))
  ([text opts]
   (merge-widget {:type :live-region :text (str (or text ""))} opts)))
