# Marquee UI & Mobile Standards

This guide defines the responsive design, touch ergonomics, and component standards for Marquee's frontend (`ui/` — Vue 3, TypeScript, Tailwind CSS v4, shadcn-vue / `reka-ui`, `lucide-vue-next`).

**All coding agents and contributors creating or modifying views/components under `ui/src/` must follow these standards.**

---

## 1. Target Viewports & Breakpoint Model

Marquee targets **phones, tablets, and desktops in regular web browsers** (iOS Safari, Android Chrome, desktop browsers).

| Tier | Viewport Width | Tailwind Prefix | Shell Layout |
| :--- | :--- | :--- | :--- |
| **Phone** | `375px–639px` (test at `390×844`) | default (mobile-first) | Full-width content + slide-over nav drawer |
| **Portrait Tablet / Large Phone** | `640px–1023px` (test at `768×1024`) | `sm:` / `md:` | Full-width content + slide-over nav drawer |
| **Desktop / Landscape Tablet** | `>= 1024px` (test at `1280×800`) | `lg:` / `xl:` | Persistent `w-60` (`240px`) sidebar + content |

### Key Breakpoint Rules
1. **Persistent sidebar starts at `lg:` (`1024px`), not `md:` (`768px`).** Portrait tablets (`768px`) use the slide-over drawer so content areas remain wide and usable.
2. **Never jump to 3+ columns at `sm:` (`640px`).** Use `grid-cols-1 sm:grid-cols-2 lg:grid-cols-3` (or `xl:grid-cols-4/5`). At `lg:` with the 240px sidebar open, usable content width is ~736px — size grids accordingly.
3. **Single mobile navigation model:** Do not render a duplicate mobile `<select>` nav bar when `AppShell` already provides the slide-over drawer.
4. **No duplicate page headings in Settings:** `SettingsLayout.vue` renders the section `h1` + description. Child settings views should not repeat a second page-level `h2` + subtitle directly underneath it.

---

## 2. Hard Invariants (Zero-Tolerance Rules)

1. **Zero horizontal page overflow** at `390px`, `768px`, and `1280px` (`document.documentElement.scrollWidth <= window.innerWidth`).
2. **No iOS Safari auto-zoom on form controls:** Every `<input>`, `<select>`, and `<textarea>` must use `text-base sm:text-sm` (at least `16px` on phones). Never hardcode `text-xs` or `text-[11px]` on inputs/selects without a mobile `text-base` default.
3. **Use `dvh`, never `vh`, for full-screen and modal heights:** Use `min-h-dvh` and `max-h-[90dvh]` instead of `min-h-screen` / `max-h-[90vh]` so mobile browser address bars and virtual keyboards do not clip footers or actions.
4. **Minimum touch targets on mobile (`< lg`):** Primary buttons, tabs, icon buttons, and interactive rows should be at least `40px` (`h-10` / `size-10` or `min-h-10`) on mobile, relaxing to `sm:h-8` / `sm:h-9` on desktop where appropriate. Never ship bare `14–16px` icon `<button>`s or unlabeled `16×16px` checkboxes without a wrapping `<label>` or touch padding.
5. **No hover-only actions or critical hover-only tooltips:** Never hide action buttons behind `opacity-0 group-hover:opacity-100`. Never rely solely on `title="..."` for critical disabled reasons or icon button meanings — always provide visible helper text (or inline disclosure) and `aria-label` on icon-only buttons.
6. **Never pass Vue reactive proxies to `structuredClone()`:** Vue `ref`/`reactive` props are JS `Proxy` objects, which throw `DataCloneError` in `structuredClone()`. For plain JSON DTOs, use `JSON.parse(JSON.stringify(value))`.

---

## 3. Standard Component Patterns (Do / Don't)

### 3.1 Card Headers with Action Buttons
Always allow card headers with right-hand buttons/badges to stack or wrap cleanly on phones.

```html
<!-- DO -->
<CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
  <div class="min-w-0 space-y-1">
    <CardTitle class="flex flex-wrap items-center gap-2">...</CardTitle>
    <CardDescription>...</CardDescription>
  </div>
  <div class="flex flex-wrap items-center gap-2 shrink-0">
    <Button size="sm">Action</Button>
  </div>
</CardHeader>

<!-- DON'T -->
<CardHeader class="flex-row items-center justify-between space-y-0">
  ...
</CardHeader>
```

### 3.2 Monospace URLs, File Paths, Torrent Titles & `<pre>` Blocks
Any flex/grid child containing long unbroken text (URLs, paths, API keys, release names, `<pre>`) **must** have `min-w-0 flex-1` on the container and `break-all` (or `truncate` / `overflow-x-auto`) on the text element.

```html
<!-- DO -->
<div class="flex items-start justify-between gap-2">
  <div class="min-w-0 flex-1">
    <code class="block break-all text-xs font-mono">{{ url }}</code>
  </div>
  <Button size="sm" class="shrink-0">Copy</Button>
</div>

<!-- DON'T -->
<div class="flex items-center justify-between">
  <code class="text-xs font-mono">{{ url }}</code>
  <Button size="sm">Copy</Button>
</div>
```

### 3.3 Tab Strips, Multi-Section Settings Pages & Filter Toolbars
Multi-section views and settings pages (e.g. `QualitySettings`, `MediaManagementSettings`, `DownloadClientsSettings`, `QueueView`) should break distinct subsections into tabs using the shared [`PageTabs.vue`](./src/components/PageTabs.vue) component rather than stacking multiple unrelated cards into one long scrollable page. `PageTabs` uses the standard open-button bar (`default` active / `ghost` inactive) with a bottom divider (`border-b border-border pb-3`), an optional `#actions` right-hand slot, `role="tablist"` accessibility, mobile touch targets (`h-9 sm:h-8`), and scrollbar-free horizontal overflow (`overflow-x-auto scrollbar-none`) so tab strips never overflow a `375px` viewport.

```html
<!-- DO: Use the shared PageTabs component for multi-section views & settings -->
<PageTabs v-model="activeTab" :tabs="tabs" aria-label="Section tabs" />

<!-- DO: Wrapping toolbar with full-width mobile search -->
<div class="flex flex-wrap items-center gap-2">
  <Input class="w-full sm:w-64" placeholder="Filter..." />
  <div class="flex flex-wrap items-center gap-2">...</div>
</div>
```

### 3.4 Responsive Form Grids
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

### 3.5 Dense Data Tables (4+ Columns)
Wide tables (`MediaDetailView` interactive search, `IndexersSettings`, `DownloadClientsSettings`, `IamSettings`) should not force mobile users to scroll horizontally past 5 columns just to tap `Grab` or `Edit`:
- **Preferred:** Render a stacked mobile card/row list on `< md` (`md:hidden`) and the full `<table>` on `hidden md:block` (wrapped in `overflow-x-auto`).
- **Minimum fallback (for matrices/logs):** Wrap in `overflow-x-auto -mx-4 px-4 sm:mx-0 sm:px-0`, ensure explicit cell padding (`px-3 py-2`), and keep primary actions reachable.

### 3.6 Modals, Dialogs & Popovers
- **Never close modals on outside/backdrop click:** Do not attach `@click.self="closeModal"` (or equivalent) to modal backdrops. Modals must require an explicit user action (`Cancel`, `X`, `Escape`, or submit) so users never lose form state from accidental clicks or drag-selecting text past the modal edge. (Slide-over mobile navigation drawers and lightweight dropdown popovers may still dismiss on outside click.)
- Use `max-h-[90dvh] flex flex-col` on the modal container, with **pinned header**, **`overflow-y-auto flex-1 min-h-0` body**, and **pinned footer** so Save/Cancel buttons never scroll off-screen when a mobile keyboard opens.
- Lock background body scroll while full-screen drawers/modals are open.
- Never anchor a rich results popover (like `GlobalSearch`) to a narrow mobile header input (`absolute left-0 right-0`); use viewport-relative positioning on phones (`fixed inset-x-3 top-14 sm:absolute sm:inset-x-0 sm:top-[calc(100%+0.5rem)]`).
- Avoid `absolute right-0 w-56` dropdowns on buttons that may wrap to the left edge on phones.

### 3.7 Cards & Padding
`CardHeader` and `CardContent` should use responsive padding (`p-4 sm:p-6`) so `375px` phones do not lose 80px+ to nested container padding.

---

## 4. Verification Checklist (Before Finishing Any UI Change)

Run through this checklist whenever adding or modifying a view or component in `ui/`:

1. **Static checks:**
   - `npm --prefix ui run typecheck`
   - `npm --prefix ui test`
   - `npm --prefix ui run build`
2. **Responsive review (at `390×844` phone, `768×1024` tablet, `1280×800` desktop):**
   - [ ] `document.documentElement.scrollWidth <= window.innerWidth` (0px horizontal overflow)
   - [ ] No clipped buttons, crushed `< 100px` inputs, or overlapping badges/headers
   - [ ] All `<input>`, `<select>`, `<textarea>` render at `>= 16px` on phones (`text-base sm:text-sm`)
   - [ ] All modals/drawers fit within `dvh` with reachable Close/Save/Cancel buttons
   - [ ] Every icon-only button has an `aria-label` and usable mobile touch target (`>= 40px` on `< lg`)
   - [ ] No hover-only actions or critical hover-only tooltips
