# Marquee UI & Mobile Standards

This guide defines the visual hierarchy, responsive design, touch ergonomics, and component standards for Marquee's frontend (`ui/` — Vue 3, TypeScript, Tailwind CSS v4, shadcn-vue / `reka-ui`, `lucide-vue-next`).

**All coding agents and contributors creating or modifying views/components under `ui/src/` must follow these standards.**

---

## 1. Target Viewports & Breakpoint Model

Marquee targets **phones, tablets, and desktops in regular web browsers** (iOS Safari, Android Chrome, desktop browsers).

| Tier | Viewport Width | Tailwind Prefix | Shell Layout (`AppShell.vue`) |
| :--- | :--- | :--- | :--- |
| **Phone** | `375px–639px` (test at `390×844`) | default (mobile-first) | Full-width content + slide-over nav drawer (`< md`) |
| **Portrait Tablet** | `640px–1023px` (test at `768×1024`) | `sm:` / `md:` | Collapsible sidebar rail (`w-60` expanded / `w-16` collapsed) at `md:` + content |
| **Desktop / Landscape Tablet** | `>= 1024px` (test at `1280×800`) | `lg:` / `xl:` | Collapsible sidebar rail (`w-60` / `w-16`) + multi-column content |

### Key Breakpoint Rules
1. **Account for the sidebar width at `md:` and `lg:`.** When the `240px` (`w-60`) sidebar is expanded, usable content width is ~`480px` at `768px` (`md:`) and ~`736px` at `1024px` (`lg:`). Size grids accordingly:
   - Never jump to 3+ columns at `sm:` (`640px`).
   - Use `grid-cols-1 sm:grid-cols-2 lg:grid-cols-3` for card/form grids.
   - Reserve 4–5 column layouts (such as KPI strips or widget pickers) for `xl:` (`>= 1280px`).
2. **Settings navigation:** `AppShell.vue` switches the sidebar to Settings navigation on `/settings/*`. On `< md`, `SettingsLayout.vue` provides a compact Back + section `<select>` bar so users can jump between settings pages without opening the drawer.
3. **No duplicate page headings in Settings:** `SettingsLayout.vue` renders the breadcrumb, `h1`, and description. Child settings views should not repeat a second page-level heading directly underneath it (tab-level `h2` headings below `PageTabs` are fine).

---

## 2. Hard Invariants (Zero-Tolerance Rules)

1. **Zero horizontal page overflow** at `390px`, `768px`, and `1280px` (`document.documentElement.scrollWidth <= window.innerWidth`).
2. **No iOS Safari auto-zoom on form controls:** Every `<input>`, `<select>`, and `<textarea>` must use `text-base sm:text-sm` (or `text-base sm:text-xs` for compact toolbars — always at least `16px` on phones). Never hardcode `text-xs` or `text-[11px]` on inputs/selects without a mobile `text-base` default.
3. **Use `dvh`, never `vh`, for full-screen and modal heights:** Use `min-h-dvh` and `max-h-[90dvh]` instead of `min-h-screen` / `max-h-[90vh]` so mobile browser address bars and virtual keyboards do not clip footers or actions.
4. **Minimum touch targets on mobile (`< sm` / `< lg`):** Primary buttons, tabs, icon buttons, and interactive rows must be at least `40px` (`h-10` / `size-10` / `min-h-10`) on phones, relaxing to `sm:h-8` / `sm:size-7` / `sm:min-h-8` on larger viewports. Never ship bare `14–16px` icon `<button>`s or unlabeled `16×16px` checkboxes without a wrapping `<label>` or touch padding.
5. **No hover-only actions or critical hover-only tooltips:** Never hide action buttons behind `opacity-0 group-hover:opacity-100`. Never rely solely on `title="..."` for error messages, disabled reasons, or icon button meanings — always render visible helper/error text (e.g. `line-clamp-2 break-words`) and `aria-label` on icon-only buttons.
6. **Light & dark mode contrast for semantic text:** Never use bare light-on-dark colors (`text-emerald-300/400`, `text-amber-300/400`, `text-sky-300/400`) on text or badges without a light-mode pair. Always pair them (e.g., `text-emerald-700 dark:text-emerald-400`, `text-amber-700 dark:text-amber-300`, `text-sky-700 dark:text-sky-400`) so light themes remain legible.
7. **Never pass Vue reactive proxies to `structuredClone()`:** Vue `ref`/`reactive` props are JS `Proxy` objects, which throw `DataCloneError` in `structuredClone()`. For plain JSON DTOs, use `JSON.parse(JSON.stringify(value))`.

---

## 3. Standard Component & Layout Patterns (Do / Don't)

### 3.1 Top-Level Page Headers
Keep page headers visually consistent between Settings (`SettingsLayout.vue`) and top-level views (`DashboardView`, `QueueView`, `CalendarView`, etc.):
- Use `space-y-6` on the page root container.
- Use a bottom-bordered header (`border-b pb-4`) with `h1` at `text-xl font-semibold tracking-tight` and subtitle at `mt-0.5 text-sm text-muted-foreground`.
- Place page-level actions in a wrapping right-hand flex group (`flex flex-wrap items-center gap-2`) with `h-10 sm:h-8` buttons.

```html
<!-- DO -->
<div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
  <div class="min-w-0">
    <h1 class="text-xl font-semibold tracking-tight">Dashboard</h1>
    <p class="mt-0.5 text-sm text-muted-foreground">Overview across 2 libraries · 148 indexed titles</p>
  </div>
  <div class="flex flex-wrap items-center gap-2 shrink-0">
    <Button size="sm" variant="outline" class="h-10 sm:h-8">Refresh</Button>
  </div>
</div>
```

### 3.2 Card Headers & Padding
`CardHeader` (`p-4 sm:p-6`) and `CardContent` (`p-4 pt-0 sm:p-6 sm:pt-0`) apply responsive padding by default so `390px` phones do not lose `80px+` to nested container padding. Always allow card headers with right-hand buttons/badges to stack or wrap cleanly on phones.

```html
<!-- DO -->
<CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
  <div class="min-w-0 space-y-1">
    <CardTitle class="flex flex-wrap items-center gap-2">...</CardTitle>
    <CardDescription>...</CardDescription>
  </div>
  <div class="flex flex-wrap items-center gap-2 shrink-0">
    <Button size="sm" class="h-10 sm:h-8">Action</Button>
  </div>
</CardHeader>

<!-- DON'T -->
<CardHeader class="flex-row items-center justify-between space-y-0">
  ...
</CardHeader>
```

### 3.3 Status & Feedback Banners
Use consistent styling and ARIA live roles for inline errors and success notices across all views:

```html
<!-- Error Banner -->
<div
  v-if="error"
  role="alert"
  class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
>
  {{ error }}
</div>

<!-- Success / Info Notice -->
<div
  v-if="notice"
  role="status"
  class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
>
  {{ notice }}
</div>
```

### 3.4 Navigation Tabs vs Inline Card Segmented Controls
- **Page / section-level subsections** (e.g., `QualitySettings`, `MediaManagementSettings`, `DownloadClientsSettings`, `QueueView`): Use the shared [`PageTabs.vue`](./src/components/PageTabs.vue) component (`default` active / `ghost` inactive, `border-b border-border pb-3`, optional `#actions` slot, `role="tablist"`, `h-10 sm:h-8`, `overflow-x-auto scrollbar-none`).
- **Card-internal filter switches** (e.g., Dashboard's `All / Movies / TV` or `Missing / Upgrades / Unmatched`): Use a compact segmented container (`rounded-md border bg-background p-0.5 text-xs`) with `role="tablist"`, `role="tab"`, `:aria-selected`, `min-h-10 sm:min-h-7`, and `overflow-x-auto scrollbar-none` so it never overflows a `390px` phone.

```html
<!-- DO: Page-level sections -->
<PageTabs v-model="activeTab" :tabs="tabs" aria-label="Section tabs" />

<!-- DO: Card-internal segmented filter -->
<div class="scrollbar-none max-w-full overflow-x-auto">
  <div role="tablist" aria-label="Filter items" class="flex w-max items-center rounded-md border bg-background p-0.5 text-xs whitespace-nowrap">
    <button
      type="button"
      role="tab"
      :aria-selected="active === 'all'"
      class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 transition-colors"
      :class="active === 'all' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
      @click="active = 'all'"
    >
      All
    </button>
  </div>
</div>
```

### 3.5 Sticky Save / Action Bars
For complex editors with dirty state (such as `QualityProfilesTab.vue`), pin a floating Save/Discard bar at the bottom of the viewport (`sticky bottom-3 z-20`) with `flex-1 sm:flex-none` action buttons on mobile so users never have to hunt for the Save button.

### 3.6 Numeric Metrics, Monospace Strings & `<pre>` Blocks
- Always add `tabular-nums` (alongside `font-mono` where appropriate) on KPI counters, file sizes, transfer speeds, percentages, and progress ratios so numbers align cleanly and do not jitter during live updates.
- Any flex/grid child containing long unbroken text (URLs, paths, API keys, release names, `<pre>`, error details) **must** have `min-w-0 flex-1` on the container and `break-all` (or `truncate` / `line-clamp-2 break-words` / `overflow-x-auto`) on the text element.

```html
<!-- DO -->
<div class="flex items-start justify-between gap-2">
  <div class="min-w-0 flex-1">
    <code class="block break-all text-xs font-mono">{{ url }}</code>
  </div>
  <Button size="sm" class="h-10 sm:h-8 shrink-0">Copy</Button>
</div>
```

### 3.7 Responsive Form Grids
Collapse to 1 column on phones and 2 columns on `sm:`/`md:`. Reserve 3+ columns for `lg:`/`xl:`.

```html
<!-- DO -->
<form class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
  ...
</form>

<!-- DON'T -->
<form class="grid grid-cols-1 gap-3 sm:grid-cols-5">
  ...
</form>
```

### 3.8 Dense Data Tables (4+ Columns)
Wide tables (`MediaDetailView` interactive search, `IndexersSettings`, `DownloadClientsSettings`, `IamSettings`) should not force mobile users to scroll horizontally past 5 columns just to tap `Grab` or `Edit`:
- **Preferred:** Render a stacked mobile card/row list on `< md` (`md:hidden`) and the full `<table>` on `hidden md:block` (wrapped in `overflow-x-auto`).
- **Minimum fallback (for matrices/logs):** Wrap in `overflow-x-auto -mx-4 px-4 sm:mx-0 sm:px-0`, ensure explicit cell padding (`px-3 py-2`), and keep primary actions reachable.

### 3.9 Modals, Dialogs & Popovers
- **Never close modals on outside/backdrop click:** Do not attach `@click.self="closeModal"` (or equivalent) to modal backdrops. Modals must require an explicit user action (`Cancel`, `X`, `Escape`, or submit) so users never lose form state from accidental clicks or drag-selecting text past the modal edge. (Slide-over mobile navigation drawers and lightweight dropdown popovers may still dismiss on outside click.)
- Use `max-h-[90dvh] flex flex-col` on the modal container, with **pinned header**, **`overflow-y-auto flex-1 min-h-0` body**, and **pinned footer** so Save/Cancel buttons never scroll off-screen when a mobile keyboard opens.
- Lock background body scroll while full-screen drawers/modals are open.
- Never anchor a rich results popover (like `GlobalSearch`) to a narrow mobile header input (`absolute left-0 right-0`); use viewport-relative positioning on phones (`fixed inset-x-3 top-14 sm:absolute sm:inset-x-0 sm:top-[calc(100%+0.5rem)]`).
- Avoid `absolute right-0 w-56` dropdowns on buttons that may wrap to the left edge on phones.

### 3.10 Empty & Loading States
- **Actionable empty states:** Distinguish between "not configured / no data yet" (provide a clear next step or CTA link/button, e.g. `Settings → Libraries`) and "current filter returned 0 items" (explain the filter is empty without telling the user to reconfigure the app).
- **Loading states:** Prefer structured skeleton placeholders (using `animate-pulse bg-muted`) over empty spinners for primary page loads so layouts do not jump when data arrives.

---

## 4. Verification Checklist (Before Finishing Any UI Change)

Run through this checklist whenever adding or modifying a view or component in `ui/`:

1. **Static checks:**
   - `npm --prefix ui run typecheck`
   - `npm --prefix ui test`
   - `npm --prefix ui run build`
2. **Responsive & accessibility review (at `390×844` phone, `768×1024` tablet, `1280×800` desktop):**
   - [ ] `document.documentElement.scrollWidth <= window.innerWidth` (0px horizontal overflow)
   - [ ] No clipped buttons, crushed `< 100px` inputs, or overlapping badges/headers
   - [ ] All `<input>`, `<select>`, `<textarea>` render at `>= 16px` on phones (`text-base sm:text-sm`)
   - [ ] All modals/drawers fit within `dvh` with reachable Close/Save/Cancel buttons
   - [ ] Every icon-only button has an `aria-label` and usable mobile touch target (`>= 40px` on `< sm`)
   - [ ] Segmented controls and tab bars use `role="tablist"` / `role="tab"` / `aria-selected`
   - [ ] No hover-only actions or critical hover-only `title` tooltips
   - [ ] Numeric metrics use `tabular-nums` and error text wraps cleanly without truncation hiding the message
   - [ ] Semantic status colors (`emerald`, `amber`, `sky`) include light-mode contrast classes (`-700 dark:-400` / `-300`)
