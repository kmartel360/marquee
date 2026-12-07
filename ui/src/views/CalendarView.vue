<script setup lang="ts">
import {
  Calendar as CalendarIcon,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  Film,
  List,
  RefreshCw,
  Search,
  Sparkles,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'

export interface CalendarEvent {
  id: string
  kind: 'episode' | 'movie'
  media_type: 'movies' | 'tv' | 'anime' | string
  release_kind: 'air_date' | 'in_cinemas' | 'digital' | 'physical' | string
  date: string
  air_timestamp: string | null
  media_item_id: string
  media_title: string
  year: number | null
  poster_url: string | null
  network_name: string | null
  episode_id: string | null
  season_number: number | null
  episode_number: number | null
  episode_title: string | null
  overview: string | null
  library_ids: string[]
  monitored: boolean
  has_file: boolean
  downloading: boolean
  status: 'downloaded' | 'downloading' | 'missing' | 'upcoming' | 'unmonitored' | string
}

interface CalendarResponse {
  start: string
  end: string
  events: CalendarEvent[]
}

interface LibraryOption {
  id: string
  name: string
  media_type: string
}

type CalendarViewMode = 'month' | 'week' | 'agenda'

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

const viewMode = ref<CalendarViewMode>('month')
const anchorDate = ref<Date>(startOfDay(new Date()))
const mediaTypeFilter = ref<'all' | 'movies' | 'tv' | 'anime'>('all')
const libraryFilter = ref('')
const includeUnmonitored = ref(false)
const searchQuery = ref('')

const libraries = ref<LibraryOption[]>([])
const events = ref<CalendarEvent[]>([])
const loading = ref(false)
const error = ref<string | null>(null)
const selectedEvent = ref<CalendarEvent | null>(null)
const copiedIcal = ref(false)

let loadSeq = 0
let copyTimer: ReturnType<typeof setTimeout> | null = null

function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate())
}

function formatYmd(d: Date): string {
  const y = d.getFullYear()
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${y}-${m}-${day}`
}

function addDays(d: Date, n: number): Date {
  const out = new Date(d)
  out.setDate(out.getDate() + n)
  return out
}

const todayYmd = computed(() => formatYmd(startOfDay(new Date())))

const dateRange = computed<{ start: Date; end: Date; startStr: string; endStr: string }>(() => {
  const a = anchorDate.value
  if (viewMode.value === 'month') {
    const firstOfMonth = new Date(a.getFullYear(), a.getMonth(), 1)
    const lastOfMonth = new Date(a.getFullYear(), a.getMonth() + 1, 0)
    const start = addDays(firstOfMonth, -firstOfMonth.getDay())
    const end = addDays(lastOfMonth, 6 - lastOfMonth.getDay())
    return { start, end, startStr: formatYmd(start), endStr: formatYmd(end) }
  }
  if (viewMode.value === 'week') {
    const start = addDays(a, -a.getDay())
    const end = addDays(start, 6)
    return { start, end, startStr: formatYmd(start), endStr: formatYmd(end) }
  }
  // Agenda: 7 days back through 35 days ahead from anchor
  const start = addDays(a, -7)
  const end = addDays(a, 35)
  return { start, end, startStr: formatYmd(start), endStr: formatYmd(end) }
})

const rangeTitle = computed(() => {
  const a = anchorDate.value
  if (viewMode.value === 'month') {
    return a.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })
  }
  const { start, end } = dateRange.value
  const opts: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric' }
  const endOpts: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric' }
  return `${start.toLocaleDateString(undefined, opts)} – ${end.toLocaleDateString(undefined, endOpts)}`
})

const gridDays = computed(() => {
  const days: { date: Date; ymd: string; inMonth: boolean; isToday: boolean }[] = []
  const currentMonth = anchorDate.value.getMonth()
  let cur = dateRange.value.start
  const endYmd = dateRange.value.endStr
  while (formatYmd(cur) <= endYmd && days.length < 49) {
    const ymd = formatYmd(cur)
    days.push({
      date: cur,
      ymd,
      inMonth: cur.getMonth() === currentMonth,
      isToday: ymd === todayYmd.value,
    })
    cur = addDays(cur, 1)
  }
  return days
})

const filteredEvents = computed(() => {
  const q = searchQuery.value.trim().toLowerCase()
  if (!q) return events.value
  return events.value.filter(
    (ev) =>
      ev.media_title.toLowerCase().includes(q) ||
      (ev.episode_title || '').toLowerCase().includes(q) ||
      (ev.network_name || '').toLowerCase().includes(q),
  )
})

const eventsByDate = computed(() => {
  const map = new Map<string, CalendarEvent[]>()
  for (const ev of filteredEvents.value) {
    const list = map.get(ev.date)
    if (list) list.push(ev)
    else map.set(ev.date, [ev])
  }
  return map
})

const agendaGroups = computed(() => {
  const entries = Array.from(eventsByDate.value.entries()).sort(([a], [b]) => a.localeCompare(b))
  return entries.map(([ymd, list]) => {
    const [y, m, d] = ymd.split('-').map(Number)
    const dt = new Date(y, (m || 1) - 1, d || 1)
    const label = dt.toLocaleDateString(undefined, {
      weekday: 'long',
      month: 'short',
      day: 'numeric',
      year: 'numeric',
    })
    return { ymd, label, isToday: ymd === todayYmd.value, items: list }
  })
})

const icalFeedPath = computed(() => {
  const params = new URLSearchParams()
  if (mediaTypeFilter.value !== 'all') params.set('media_type', mediaTypeFilter.value)
  if (libraryFilter.value) params.set('library_id', libraryFilter.value)
  if (includeUnmonitored.value) params.set('include_unmonitored', 'true')
  const qs = params.toString()
  return `${getBasePath()}/api/v1/calendar/feed.ics${qs ? `?${qs}` : ''}`
})

function pad2(n: number | null): string {
  return String(n ?? 0).padStart(2, '0')
}

function releaseKindLabel(kind: string): string {
  switch (kind) {
    case 'in_cinemas':
      return 'In Cinemas'
    case 'digital':
      return 'Digital'
    case 'physical':
      return 'Physical'
    default:
      return 'Airs'
  }
}

function statusLabel(status: string): string {
  switch (status) {
    case 'downloaded':
      return 'On Disk'
    case 'downloading':
      return 'Downloading'
    case 'missing':
      return 'Missing'
    case 'upcoming':
      return 'Upcoming'
    default:
      return 'Unmonitored'
  }
}

function statusPillClass(status: string): string {
  switch (status) {
    case 'downloaded':
      return 'border-emerald-500/40 bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
    case 'downloading':
      return 'border-sky-500/40 bg-sky-500/15 text-sky-700 dark:text-sky-400'
    case 'missing':
      return 'border-destructive/40 bg-destructive/15 text-destructive'
    case 'upcoming':
      return 'border-primary/40 bg-primary/15 text-primary'
    default:
      return 'border-border bg-muted/50 text-muted-foreground'
  }
}

function formatAirTime(iso: string | null): string | null {
  if (!iso) return null
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return null
  return d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
}

function shiftPeriod(dir: -1 | 1) {
  const a = anchorDate.value
  if (viewMode.value === 'month') {
    anchorDate.value = new Date(a.getFullYear(), a.getMonth() + dir, 1)
  } else if (viewMode.value === 'week') {
    anchorDate.value = addDays(a, dir * 7)
  } else {
    anchorDate.value = addDays(a, dir * 14)
  }
}

function goToday() {
  anchorDate.value = startOfDay(new Date())
}

async function copyIcalUrl() {
  const fullUrl =
    typeof window !== 'undefined'
      ? `${window.location.origin}${icalFeedPath.value}`
      : icalFeedPath.value
  const ok = await copyToClipboard(fullUrl)
  if (ok) {
    copiedIcal.value = true
    if (copyTimer) clearTimeout(copyTimer)
    copyTimer = setTimeout(() => {
      copiedIcal.value = false
    }, 2000)
  } else {
    error.value = 'Could not copy iCal URL to clipboard — please copy it from the .ics link.'
  }
}

async function loadLibraries() {
  try {
    libraries.value = await apiFetch<LibraryOption[]>('/api/v1/libraries')
  } catch {
    // Non-fatal
  }
}

async function loadEvents() {
  const seq = ++loadSeq
  loading.value = true
  error.value = null
  try {
    const params = new URLSearchParams({
      start: dateRange.value.startStr,
      end: dateRange.value.endStr,
      include_unmonitored: String(includeUnmonitored.value),
    })
    if (mediaTypeFilter.value !== 'all') {
      params.set('media_type', mediaTypeFilter.value)
    }
    if (libraryFilter.value) {
      params.set('library_id', libraryFilter.value)
    }
    const res = await apiFetch<CalendarResponse>(`/api/v1/calendar?${params.toString()}`)
    if (seq !== loadSeq) return
    events.value = res.events
  } catch (err) {
    if (seq !== loadSeq) return
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load calendar'
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

watch(
  [dateRange, mediaTypeFilter, libraryFilter, includeUnmonitored],
  () => {
    loadEvents()
  },
)

watch(selectedEvent, (ev) => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = ev ? 'hidden' : ''
  }
})

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && selectedEvent.value) {
    selectedEvent.value = null
  }
}

onMounted(() => {
  loadLibraries()
  loadEvents()
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  if (copyTimer) clearTimeout(copyTimer)
  if (typeof document !== 'undefined') {
    document.body.style.overflow = ''
  }
  window.removeEventListener('keydown', onGlobalKeydown)
})
</script>

<template>
  <div class="w-full space-y-5">
    <!-- Header -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <div class="flex flex-wrap items-center gap-2">
          <h1 class="text-lg font-semibold tracking-tight">Calendar</h1>
          <Badge variant="secondary" class="font-mono text-xs">
            {{ filteredEvents.length }} {{ filteredEvents.length === 1 ? 'release' : 'releases' }}
          </Badge>
        </div>
        <p class="text-xs text-muted-foreground">
          Upcoming episodes and movie release dates across your libraries.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" @click="copyIcalUrl">
          <Check v-if="copiedIcal" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
          <Copy v-else class="size-3.5" />
          {{ copiedIcal ? 'Copied iCal URL' : 'Copy iCal URL' }}
        </Button>
        <Button as-child size="sm" variant="outline" class="h-10 sm:h-8 text-xs">
          <a :href="icalFeedPath" download="marquee-calendar.ics">
            <Download class="size-3.5" />
            .ics
          </a>
        </Button>
        <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="loading" @click="loadEvents">
          <RefreshCw class="size-3.5" :class="{ 'animate-spin': loading }" />
          Refresh
        </Button>
      </div>
    </div>

    <!-- Navigation + View Mode + Filters -->
    <div class="flex flex-col gap-3 rounded-lg border bg-card p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex min-w-0 flex-wrap items-center gap-1.5">
          <Button
            size="icon"
            variant="outline"
            class="size-10 sm:size-8"
            aria-label="Previous period"
            @click="shiftPeriod(-1)"
          >
            <ChevronLeft class="size-4" />
          </Button>
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" @click="goToday">
            Today
          </Button>
          <Button
            size="icon"
            variant="outline"
            class="size-10 sm:size-8"
            aria-label="Next period"
            @click="shiftPeriod(1)"
          >
            <ChevronRight class="size-4" />
          </Button>
          <h2 class="ml-1.5 text-sm font-semibold sm:text-base">{{ rangeTitle }}</h2>
        </div>

        <div class="flex items-center gap-1 rounded-md border bg-background p-0.5 text-xs">
          <button
            type="button"
            class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
            :class="viewMode === 'month' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
            @click="viewMode = 'month'"
          >
            <span class="inline-flex items-center gap-1">
              <CalendarIcon class="size-3.5" />
              Month
            </span>
          </button>
          <button
            type="button"
            class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
            :class="viewMode === 'week' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
            @click="viewMode = 'week'"
          >
            Week
          </button>
          <button
            type="button"
            class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
            :class="viewMode === 'agenda' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
            @click="viewMode = 'agenda'"
          >
            <span class="inline-flex items-center gap-1">
              <List class="size-3.5" />
              Agenda
            </span>
          </button>
        </div>
      </div>

      <div class="flex flex-wrap items-center gap-2 border-t pt-3">
        <div class="relative w-full sm:w-56">
          <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2.5 size-3.5 text-muted-foreground" />
          <Input
            v-model="searchQuery"
            aria-label="Filter calendar releases"
            placeholder="Filter title or episode…"
            class="h-10 sm:h-8 pl-8 text-base sm:text-sm"
          />
        </div>

        <select
          v-model="mediaTypeFilter"
          aria-label="Filter by media type"
          class="h-10 sm:h-8 max-w-full min-w-0 rounded-md border border-input bg-background px-2.5 text-base sm:text-sm"
        >
          <option value="all">All Media Types</option>
          <option value="movies">Movies</option>
          <option value="tv">TV Shows</option>
          <option value="anime">Anime</option>
        </select>

        <select
          v-if="libraries.length > 0"
          v-model="libraryFilter"
          aria-label="Filter by library"
          class="h-10 sm:h-8 max-w-full min-w-0 rounded-md border border-input bg-background px-2.5 text-base sm:text-sm"
        >
          <option value="">All Libraries</option>
          <option v-for="lib in libraries" :key="lib.id" :value="lib.id">
            {{ lib.name }}
          </option>
        </select>

        <label class="flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-1.5 rounded-md border bg-background px-2.5 text-xs">
          <input v-model="includeUnmonitored" type="checkbox" class="size-4 accent-primary" />
          <span>Show Unmonitored</span>
        </label>

        <!-- Compact Legend -->
        <div class="ml-auto hidden md:flex items-center gap-2 text-[11px] text-muted-foreground">
          <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-emerald-400" />On Disk</span>
          <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-sky-400" />Downloading</span>
          <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-destructive" />Missing</span>
          <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-primary" />Upcoming</span>
        </div>
      </div>
    </div>

    <div
      v-if="error"
      role="alert"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
    >
      {{ error }}
    </div>

    <!-- Desktop Month / Week 7-Column Grid -->
    <div v-if="viewMode !== 'agenda'" class="hidden md:block overflow-hidden rounded-lg border bg-card">
      <div class="grid grid-cols-7 border-b bg-muted/40 text-center text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
        <div v-for="dayName in WEEKDAYS" :key="dayName" class="py-2">
          {{ dayName }}
        </div>
      </div>
      <div class="grid grid-cols-7 divide-x divide-y">
        <div
          v-for="cell in gridDays"
          :key="cell.ymd"
          class="min-h-28 p-2 space-y-1.5 transition-colors"
          :class="[
            viewMode === 'month' && !cell.inMonth ? 'bg-muted/20 text-muted-foreground/60' : '',
            cell.isToday ? 'bg-primary/5' : '',
          ]"
        >
          <div class="flex items-center justify-between text-xs">
            <span
              class="inline-flex size-6 items-center justify-center rounded-full font-mono text-[11px]"
              :class="cell.isToday ? 'bg-primary font-bold text-primary-foreground' : 'text-muted-foreground'"
            >
              {{ cell.date.getDate() }}
            </span>
            <span
              v-if="(eventsByDate.get(cell.ymd)?.length ?? 0) > 0"
              class="font-mono text-[10px] text-muted-foreground"
            >
              {{ eventsByDate.get(cell.ymd)?.length }}
            </span>
          </div>
          <div class="space-y-1">
            <button
              v-for="ev in eventsByDate.get(cell.ymd) ?? []"
              :key="ev.id"
              type="button"
              class="block w-full cursor-pointer rounded border px-1.5 py-1 text-left text-[11px] leading-tight transition-opacity hover:opacity-90"
              :class="statusPillClass(ev.status)"
              @click="selectedEvent = ev"
            >
              <div class="flex items-center justify-between gap-1 font-medium">
                <span class="truncate">{{ ev.media_title }}</span>
                <span v-if="ev.kind === 'episode'" class="shrink-0 font-mono text-[10px] opacity-90">
                  S{{ pad2(ev.season_number) }}E{{ pad2(ev.episode_number) }}
                </span>
              </div>
              <div class="truncate text-[10px] opacity-80">
                <template v-if="ev.kind === 'episode'">
                  {{ ev.episode_title || `Episode ${ev.episode_number}` }}
                </template>
                <template v-else>
                  {{ releaseKindLabel(ev.release_kind) }}
                </template>
              </div>
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- Agenda View (always on mobile < md, and on desktop when viewMode === 'agenda') -->
    <div :class="viewMode === 'agenda' ? 'space-y-4' : 'space-y-4 md:hidden'">
      <div
        v-if="loading && agendaGroups.length === 0"
        class="flex items-center justify-center gap-2 rounded-lg border border-dashed py-14 text-sm text-muted-foreground"
      >
        <RefreshCw class="size-4 animate-spin" />
        Loading calendar…
      </div>

      <div
        v-else-if="!loading && agendaGroups.length === 0"
        class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
      >
        <CalendarIcon class="size-8 text-muted-foreground/50" />
        <p class="mt-2.5 text-sm font-medium">No releases in this window</p>
        <p class="mt-1 max-w-sm text-xs text-muted-foreground">
          Try switching the date range or enabling <span class="font-medium text-foreground">Show Unmonitored</span> to see unmonitored titles.
        </p>
      </div>

      <Card v-for="group in agendaGroups" :key="group.ymd">
        <CardHeader class="px-4 py-3 sm:px-6">
          <div class="flex items-center justify-between gap-2">
            <CardTitle class="text-sm flex items-center gap-2">
              <span>{{ group.label }}</span>
              <Badge v-if="group.isToday" variant="default" class="text-[10px]">Today</Badge>
            </CardTitle>
            <Badge variant="secondary" class="font-mono text-[10px]">
              {{ group.items.length }}
            </Badge>
          </div>
        </CardHeader>
        <CardContent class="divide-y px-4 pb-4 pt-0 sm:px-6 sm:pb-6 sm:pt-0 text-xs">
          <div
            v-for="ev in group.items"
            :key="ev.id"
            class="flex items-start justify-between gap-3 py-3 first:pt-1 last:pb-1"
          >
            <div class="flex min-w-0 flex-1 items-start gap-3">
              <div class="hidden sm:block h-14 w-10 shrink-0 overflow-hidden rounded border bg-muted">
                <img
                  v-if="ev.poster_url"
                  :src="ev.poster_url"
                  :alt="ev.media_title"
                  class="h-full w-full object-cover"
                />
                <div v-else class="flex h-full w-full items-center justify-center text-muted-foreground">
                  <Film v-if="ev.media_type === 'movies'" class="size-4" />
                  <Sparkles v-else-if="ev.media_type === 'anime'" class="size-4" />
                  <Tv v-else class="size-4" />
                </div>
              </div>
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <RouterLink
                    :to="`/media/${ev.media_item_id}`"
                    class="font-semibold text-sm text-foreground hover:text-primary hover:underline break-words"
                  >
                    {{ ev.media_title }}
                  </RouterLink>
                  <Badge v-if="ev.kind === 'episode'" variant="outline" class="font-mono text-[10px]">
                    S{{ pad2(ev.season_number) }}E{{ pad2(ev.episode_number) }}
                  </Badge>
                  <Badge v-else variant="outline" class="text-[10px]">
                    {{ releaseKindLabel(ev.release_kind) }}
                  </Badge>
                  <Badge variant="outline" class="text-[10px]" :class="statusPillClass(ev.status)">
                    {{ statusLabel(ev.status) }}
                  </Badge>
                </div>
                <p v-if="ev.episode_title" class="font-medium text-foreground/90 break-words">
                  {{ ev.episode_title }}
                </p>
                <div class="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-muted-foreground">
                  <span v-if="ev.network_name">{{ ev.network_name }}</span>
                  <span v-if="formatAirTime(ev.air_timestamp)">· {{ formatAirTime(ev.air_timestamp) }}</span>
                  <span class="uppercase">{{ ev.media_type }}</span>
                </div>
                <p v-if="ev.overview" class="line-clamp-2 text-[11px] text-muted-foreground">
                  {{ ev.overview }}
                </p>
              </div>
            </div>
            <Button as-child size="sm" variant="ghost" class="h-10 sm:h-8 shrink-0 text-xs">
              <RouterLink :to="`/media/${ev.media_item_id}`" :aria-label="`Open ${ev.media_title}`">
                <ExternalLink class="size-3.5" />
                <span class="hidden sm:inline">View</span>
              </RouterLink>
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- Event Quick-Detail Modal (from Month/Week grid click) -->
    <div
      v-if="selectedEvent"
      role="dialog"
      aria-modal="true"
      :aria-label="selectedEvent.media_title"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
        <CardHeader class="shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base break-words">{{ selectedEvent.media_title }}</CardTitle>
            <CardDescription class="flex flex-wrap items-center gap-1.5 text-xs">
              <span v-if="selectedEvent.kind === 'episode'" class="font-mono">
                S{{ pad2(selectedEvent.season_number) }}E{{ pad2(selectedEvent.episode_number) }}
              </span>
              <span v-else>{{ releaseKindLabel(selectedEvent.release_kind) }}</span>
              <span>· {{ selectedEvent.date }}</span>
              <span v-if="formatAirTime(selectedEvent.air_timestamp)">
                · {{ formatAirTime(selectedEvent.air_timestamp) }}
              </span>
            </CardDescription>
          </div>
          <Button
            size="icon"
            variant="ghost"
            class="size-10 sm:size-8 shrink-0"
            aria-label="Close event details"
            @click="selectedEvent = null"
          >
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="flex-1 min-h-0 space-y-3 overflow-y-auto p-4 sm:p-6 text-xs">
          <div class="flex flex-wrap items-center gap-1.5">
            <Badge variant="outline" :class="statusPillClass(selectedEvent.status)">
              {{ statusLabel(selectedEvent.status) }}
            </Badge>
            <Badge variant="secondary" class="uppercase text-[10px]">
              {{ selectedEvent.media_type }}
            </Badge>
            <Badge v-if="selectedEvent.network_name" variant="outline" class="text-[10px]">
              {{ selectedEvent.network_name }}
            </Badge>
          </div>
          <p v-if="selectedEvent.episode_title" class="text-sm font-medium text-foreground">
            {{ selectedEvent.episode_title }}
          </p>
          <p v-if="selectedEvent.overview" class="leading-relaxed text-muted-foreground">
            {{ selectedEvent.overview }}
          </p>
        </CardContent>
        <div class="flex shrink-0 justify-end gap-2 border-t px-4 py-3 sm:px-6">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" @click="selectedEvent = null">
            Close
          </Button>
          <Button as-child size="sm" class="min-h-10 sm:min-h-9">
            <RouterLink :to="`/media/${selectedEvent.media_item_id}`">
              <ExternalLink class="size-3.5" />
              Open Media Details
            </RouterLink>
          </Button>
        </div>
      </Card>
    </div>
  </div>
</template>
