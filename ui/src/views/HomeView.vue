<script lang="ts">
import type { LibraryMediaItem } from '@/lib/libraryView'
import type { SearchLibraryOption } from '@/lib/search'

interface BrowseScrubberBucket {
  key: string
  offset: number
  count: number
}

interface LibraryBrowseResponse {
  items: LibraryMediaItem[]
  matching_ids?: string[]
  total_items: number
  library_total_items: number
  library_missing_count: number
  library_total_size_bytes: number
  has_tv_items: boolean
  page: number
  page_size: number
  has_more: boolean
  available_genres: string[]
  available_content_ratings: string[]
  scrubber_buckets: BrowseScrubberBucket[]
}

// Module-scoped caches survive route unmounts (e.g., Dashboard -> Movies -> Dashboard -> Movies)
const libraryBrowseCache = new Map<string, LibraryBrowseResponse>()
let cachedLibraries: SearchLibraryOption[] | null = null
let cachedVirtualLibraries: { id: string; name: string; media_type: string }[] | null = null
</script>

<script setup lang="ts">
import {
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  Check,
  SquareCheck,
  Film,
  FolderPlus,
  LayoutGrid,
  LayoutList,
  List,
  Plus,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Table2,
  X,
} from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import AddMediaModal from '@/components/AddMediaModal.vue'
import LibraryScrubber from '@/components/LibraryScrubber.vue'
import MassEditModal from '@/components/MassEditModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { posterThumbUrl } from '@/lib/format'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { formatRelativeTime } from '@/lib/format'
import {
  buildScrubberModel,
  formatBytes,
  getEpisodeProgressPct,
  getItemHdr,
  getItemResolution,
  getItemSizeBytes,
  groupLibraryItems,
  isItemMissing,
  isItemMonitored,
  makeSectionAnchorId,
  type LibraryDisplayOptions,
  type LibraryFilterState,
  type LibrarySortKey,
  type LibraryViewMode,
  type ScrubberTick,
  type SortDirection,
} from '@/lib/libraryView'
import type { SearchLibraryItem } from '@/lib/search'
import { useAuthStore } from '@/stores/auth'
import { useShellStore } from '@/stores/shell'

const PREFS_STORAGE_KEY = 'marquee.library.viewPrefs.v1'

const { t, locale } = useI18n()
const route = useRoute()
const router = useRouter()
const shell = useShellStore()

const PAGE_SIZE = 60
const items = shallowRef<LibraryMediaItem[]>([])
const libraries = ref<SearchLibraryOption[]>(cachedLibraries ?? [])
const search = ref('')
const debouncedSearch = ref('')
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null
const currentPage = ref(1)
const hasMore = ref(false)
const loadingMore = ref(false)
const totalMatchingItems = ref(0)
const libraryTotalItems = ref(0)
const libraryMissingCount = ref(0)
const libraryTotalSizeBytes = ref(0)
const serverHasTvItems = ref(false)
const serverGenres = ref<string[]>([])
const serverContentRatings = ref<string[]>([])
const scrubberBuckets = ref<BrowseScrubberBucket[]>([])
const loadMoreSentinel = ref<HTMLElement | null>(null)
let loadMoreObserver: IntersectionObserver | null = null
const loading = ref(false)
const scanning = ref(false)
const scanProgress = ref<{ library_name: string; processed: number; total: number; current_title: string } | null>(null)
const lastScanUnmatchedCount = ref(0)
const error = ref<string | null>(null)
const statusNotice = ref<string | null>(null)

// View / Sort / Filter / Display preferences
const viewMode = ref<LibraryViewMode>('poster')
const sortKey = ref<LibrarySortKey>('title')
const sortDir = ref<SortDirection>('asc')
const showFilters = ref(false)
const showDisplayMenu = ref(false)
const activeSectionKey = ref<string | null>(null)

const filters = reactive<LibraryFilterState>({
  genre: '',
  status: '',
  quality: '',
  contentRating: '',
  multiVersion: false,
  seriesStatus: '',
})

const displayOpts = reactive<LibraryDisplayOptions>({
  groupHeaders: true,
  showBadges: true,
  showMonitored: true,
  showScrubber: true,
  density: 2,
})

// Bulk selection
const selectMode = ref(false)
const selectedIds = ref<Set<string>>(new Set())
const bulkBusy = ref(false)

// Add Title & Mass Edit modal state
const showAddModal = ref(false)
const showMassEditModal = ref(false)

let eventSource: EventSource | null = null
let noticeTimer: ReturnType<typeof setTimeout> | null = null

const activeLibraryId = computed(() =>
  typeof route.params.libraryId === 'string' ? route.params.libraryId : '',
)

const activeVirtualLibraryId = computed(() =>
  typeof route.params.virtualLibraryId === 'string' ? route.params.virtualLibraryId : '',
)

const virtualLibraries = ref<{ id: string; name: string; media_type: string }[]>(cachedVirtualLibraries ?? [])

const activeLibrary = computed(() =>
  libraries.value.find((l) => l.id === activeLibraryId.value) ?? null,
)

const activeShellLibrary = computed(() =>
  shell.libraries.find((l) => l.id === activeLibraryId.value) ?? null,
)

const activeVirtualLibrary = computed(() =>
  virtualLibraries.value.find((v) => v.id === activeVirtualLibraryId.value) ??
  shell.virtualLibraries.find((v) => v.id === activeVirtualLibraryId.value) ??
  null,
)

const pageTitle = computed(
  () =>
    activeVirtualLibrary.value?.name ||
    activeLibrary.value?.name ||
    activeShellLibrary.value?.name ||
    t('library.titleFallback'),
)

watch(
  pageTitle,
  (title) => {
    shell.setTitle(title)
  },
  { immediate: true },
)

const activeMediaType = computed<'movies' | 'tv' | 'anime'>(() => {
  const mt =
    activeVirtualLibrary.value?.media_type ||
    activeLibrary.value?.media_type ||
    activeShellLibrary.value?.media_type
  if (mt === 'tv' || mt === 'anime' || mt === 'movies') return mt
  return 'movies'
})

const hasTvItems = computed(() =>
  activeLibrary.value?.media_type === 'tv' ||
  activeLibrary.value?.media_type === 'anime' ||
  activeShellLibrary.value?.media_type === 'tv' ||
  activeShellLibrary.value?.media_type === 'anime' ||
  serverHasTvItems.value,
)

const availableGenres = computed(() => serverGenres.value)
const availableContentRatings = computed(() => serverContentRatings.value)

// Items arrive already filtered & sorted from GET /api/v1/library/browse
const sortedItems = computed(() => items.value)
const groupedItems = computed(() => groupLibraryItems(sortedItems.value, sortKey.value))
const visibleGroupedItems = computed(() => groupedItems.value)

const scrubberModel = computed(() => {
  const virtualGroups = scrubberBuckets.value.map((b) => ({
    key: b.key,
    anchorId: makeSectionAnchorId(b.key),
    items: [] as LibraryMediaItem[],
  }))
  return buildScrubberModel(sortKey.value, sortDir.value, virtualGroups)
})

const hasMoreToRender = computed(() => hasMore.value)

function buildBrowseParams(pageNum: number, idsOnly = false): URLSearchParams {
  const params = new URLSearchParams()
  if (activeLibraryId.value) params.set('library_id', activeLibraryId.value)
  if (activeVirtualLibraryId.value) params.set('virtual_library_id', activeVirtualLibraryId.value)
  if (debouncedSearch.value.trim()) params.set('q', debouncedSearch.value.trim())
  if (filters.genre) params.set('genre', filters.genre)
  if (filters.status) params.set('status', filters.status)
  if (filters.quality) params.set('quality', filters.quality)
  if (filters.contentRating) params.set('content_rating', filters.contentRating)
  if (filters.multiVersion) params.set('multi_version', 'true')
  if (filters.seriesStatus) params.set('series_status', filters.seriesStatus)
  params.set('sort', sortKey.value)
  params.set('order', sortDir.value)
  if (idsOnly) {
    params.set('ids_only', 'true')
  } else {
    params.set('page', String(pageNum))
    params.set('page_size', String(PAGE_SIZE))
  }
  return params
}

async function loadMoreItems() {
  if (!hasMore.value || loadingMore.value || loading.value) return
  const nextPage = currentPage.value + 1
  const seq = loadItemsSeq
  loadingMore.value = true
  try {
    const params = buildBrowseParams(nextPage)
    const res = await apiFetch<LibraryBrowseResponse>(`/api/v1/library/browse?${params.toString()}`)
    if (seq !== loadItemsSeq) return
    const existingIds = new Set(items.value.map((i) => i.id))
    const appended = res.items.filter((i) => !existingIds.has(i.id))
    items.value = [...items.value, ...appended]
    currentPage.value = res.page
    hasMore.value = res.has_more
  } catch {
    // non-fatal on scroll append
  } finally {
    loadingMore.value = false
  }
}

watch(search, (val) => {
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
  if (!val) {
    debouncedSearch.value = ''
    return
  }
  searchDebounceTimer = setTimeout(() => {
    debouncedSearch.value = val
  }, 140)
})

watch([debouncedSearch, sortKey, sortDir, filters], () => {
  void loadItems()
})

const activeFilterCount = computed(() => {
  let count = 0
  if (filters.genre) count++
  if (filters.status) count++
  if (filters.quality) count++
  if (filters.contentRating) count++
  if (filters.multiVersion) count++
  if (filters.seriesStatus) count++
  return count
})

const totalFootprintBytes = computed(() => libraryTotalSizeBytes.value)

const missingCount = computed(() => libraryMissingCount.value)

const posterGridClass = computed(() => {
  switch (displayOpts.density) {
    case 1:
      return 'grid grid-cols-4 gap-1.5 sm:grid-cols-[repeat(auto-fill,minmax(118px,1fr))] sm:gap-2.5'
    case 3:
      return 'grid grid-cols-2 gap-3 sm:grid-cols-[repeat(auto-fill,minmax(185px,1fr))] sm:gap-4'
    default:
      return 'grid grid-cols-3 gap-2 sm:grid-cols-[repeat(auto-fill,minmax(148px,1fr))] sm:gap-3.5'
  }
})

function loadPrefs() {
  try {
    const raw = localStorage.getItem(PREFS_STORAGE_KEY)
    if (!raw) return
    const parsed = JSON.parse(raw)
    if (['poster', 'overview', 'table', 'compact'].includes(parsed.viewMode)) {
      viewMode.value = parsed.viewMode
    }
    if (['title', 'year', 'rating', 'added', 'size', 'runtime', 'progress'].includes(parsed.sortKey)) {
      sortKey.value = parsed.sortKey
    }
    if (parsed.sortDir === 'asc' || parsed.sortDir === 'desc') {
      sortDir.value = parsed.sortDir
    }
    if (parsed.displayOpts) {
      if (typeof parsed.displayOpts.groupHeaders === 'boolean') displayOpts.groupHeaders = parsed.displayOpts.groupHeaders
      if (typeof parsed.displayOpts.showBadges === 'boolean') displayOpts.showBadges = parsed.displayOpts.showBadges
      if (typeof parsed.displayOpts.showMonitored === 'boolean') displayOpts.showMonitored = parsed.displayOpts.showMonitored
      if (typeof parsed.displayOpts.showScrubber === 'boolean') displayOpts.showScrubber = parsed.displayOpts.showScrubber
      if ([1, 2, 3].includes(parsed.displayOpts.density)) displayOpts.density = parsed.displayOpts.density
    }
  } catch {
    // ignore malformed storage
  }
}

function savePrefs() {
  try {
    localStorage.setItem(
      PREFS_STORAGE_KEY,
      JSON.stringify({
        viewMode: viewMode.value,
        sortKey: sortKey.value,
        sortDir: sortDir.value,
        displayOpts: { ...displayOpts },
      }),
    )
  } catch {
    // ignore quota errors
  }
}

watch([viewMode, sortKey, sortDir, () => ({ ...displayOpts })], savePrefs, { deep: true })

function showNotice(msg: string) {
  statusNotice.value = msg
  if (noticeTimer) clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => {
    statusNotice.value = null
  }, 3000)
}

function onSortKeyChange(next: LibrarySortKey) {
  sortKey.value = next
  sortDir.value = next === 'title' ? 'asc' : 'desc'
}

function toggleSortDir() {
  sortDir.value = sortDir.value === 'asc' ? 'desc' : 'asc'
}

function clearAllFilters() {
  search.value = ''
  filters.genre = ''
  filters.status = ''
  filters.quality = ''
  filters.contentRating = ''
  filters.multiVersion = false
  filters.seriesStatus = ''
}

async function onScrubberJump(tick: ScrubberTick) {
  activeSectionKey.value = tick.key
  const existing = document.getElementById(tick.anchorId)
  if (existing) {
    existing.scrollIntoView({ behavior: 'smooth', block: 'start' })
    return
  }
  const bucket = scrubberBuckets.value.find((b) => b.key === tick.key)
  if (!bucket) return
  const targetPage = Math.floor(bucket.offset / PAGE_SIZE) + 1
  const seq = ++loadItemsSeq
  loading.value = true
  try {
    const params = buildBrowseParams(targetPage)
    const res = await apiFetch<LibraryBrowseResponse>(`/api/v1/library/browse?${params.toString()}`)
    if (seq !== loadItemsSeq) return
    applyBrowseResponse(res)
    await nextTick()
    const el = document.getElementById(tick.anchorId)
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'start' })
    } else {
      window.scrollTo({ top: 0, behavior: 'smooth' })
    }
  } finally {
    if (seq === loadItemsSeq) {
      loading.value = false
    }
  }
}

function toggleSelectMode() {
  selectMode.value = !selectMode.value
  if (!selectMode.value) selectedIds.value = new Set()
}

function toggleSelected(id: string) {
  const next = new Set(selectedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selectedIds.value = next
}

async function selectAllVisible() {
  if (totalMatchingItems.value <= items.value.length) {
    selectedIds.value = new Set(items.value.map((i) => i.id))
    return
  }
  try {
    const params = buildBrowseParams(1, true)
    const res = await apiFetch<LibraryBrowseResponse>(`/api/v1/library/browse?${params.toString()}`)
    selectedIds.value = new Set(res.matching_ids ?? items.value.map((i) => i.id))
  } catch {
    selectedIds.value = new Set(items.value.map((i) => i.id))
  }
}

function clearSelection() {
  selectedIds.value = new Set()
}

function handleCardClick(item: LibraryMediaItem, e: MouseEvent) {
  if (selectMode.value) {
    e.preventDefault()
    toggleSelected(item.id)
    return
  }
  router.push(`/media/${item.id}`)
}

const auth = useAuthStore()
const canManageLibrary = computed(() => auth.hasPermission('library.manage'))
const canManageSettings = computed(() => auth.hasPermission('system.settings'))

let loadItemsSeq = 0
let sseRefreshTimer: ReturnType<typeof setTimeout> | null = null

async function bulkSetMonitored(monitored: boolean) {
  const visibleSelected = sortedItems.value.filter((i) => selectedIds.value.has(i.id))
  if (visibleSelected.length === 0) return
  bulkBusy.value = true
  error.value = null
  let updatedTargets = 0
  let failedTargets = 0
  try {
    for (const item of visibleSelected) {
      for (const v of item.versions) {
        if (v.monitored !== monitored) {
          try {
            await apiFetch(`/api/v1/library/items/${item.id}/versions/${v.id}`, {
              method: 'PATCH',
              body: JSON.stringify({ monitored }),
            })
            updatedTargets++
          } catch {
            failedTargets++
          }
        }
      }
    }
    if (updatedTargets > 0) {
      await loadItems()
      const base = monitored
        ? t('library.bulk.monitoredNotice', updatedTargets)
        : t('library.bulk.unmonitoredNotice', updatedTargets)
      const suffix = failedTargets > 0 ? t('library.bulk.failedSuffix', { failed: failedTargets }) : ''
      showNotice(`${base}${suffix}.`)
    }
    if (failedTargets > 0 && updatedTargets === 0) {
      error.value = t('library.bulk.updateFailed', failedTargets)
    }
  } finally {
    bulkBusy.value = false
  }
}

async function bulkRefreshMetadata() {
  const visibleIds = sortedItems.value
    .filter((i) => selectedIds.value.has(i.id))
    .map((i) => i.id)
  if (visibleIds.length === 0) return
  bulkBusy.value = true
  error.value = null
  let refreshed = 0
  let failed = 0
  try {
    for (const id of visibleIds) {
      try {
        await apiFetch(`/api/v1/library/items/${id}/refresh`, { method: 'POST' })
        refreshed++
      } catch {
        failed++
      }
    }
    if (refreshed > 0) {
      await loadItems()
      const base = t('library.bulk.refreshedNotice', refreshed)
      const suffix = failed > 0 ? t('library.bulk.skippedSuffix', { failed }) : ''
      showNotice(`${base}${suffix}.`)
    }
    if (failed > 0 && refreshed === 0) {
      error.value = t('library.bulk.refreshFailed', failed)
    }
  } finally {
    bulkBusy.value = false
  }
}

function applyBrowseResponse(res: LibraryBrowseResponse) {
  items.value = res.items
  currentPage.value = res.page
  hasMore.value = res.has_more
  totalMatchingItems.value = res.total_items
  libraryTotalItems.value = res.library_total_items
  libraryMissingCount.value = res.library_missing_count
  libraryTotalSizeBytes.value = res.library_total_size_bytes
  serverHasTvItems.value = res.has_tv_items
  serverGenres.value = res.available_genres
  serverContentRatings.value = res.available_content_ratings
  scrubberBuckets.value = res.scrubber_buckets
}

async function loadItems() {
  const seq = ++loadItemsSeq
  const params = buildBrowseParams(1)
  const qs = params.toString()
  const cached = libraryBrowseCache.get(qs)
  if (cached) {
    applyBrowseResponse(cached)
    loading.value = false
  } else {
    items.value = []
    totalMatchingItems.value = 0
    libraryTotalItems.value = 0
    hasMore.value = false
    scrubberBuckets.value = []
    loading.value = true
  }
  error.value = null
  try {
    const res = await apiFetch<LibraryBrowseResponse>(`/api/v1/library/browse?${qs}`)
    if (seq !== loadItemsSeq) return
    libraryBrowseCache.set(qs, res)
    applyBrowseResponse(res)
  } catch (err) {
    if (seq !== loadItemsSeq) return
    error.value = err instanceof ApiError ? formatApiError(err, 'library.loadFailed') : t('library.loadFailed')
  } finally {
    if (seq === loadItemsSeq) {
      loading.value = false
    }
  }
}

function scheduleSseReload() {
  libraryBrowseCache.clear()
  if (sseRefreshTimer) clearTimeout(sseRefreshTimer)
  sseRefreshTimer = setTimeout(() => {
    void loadItems()
  }, 500)
}

async function loadLibraries() {
  try {
    const [libs, vlibs] = await Promise.all([
      apiFetch<SearchLibraryOption[]>('/api/v1/libraries'),
      apiFetch<{ id: string; name: string; media_type: string; enabled: boolean }[]>(
        '/api/v1/libraries/virtual?enabled_only=true',
      ).catch(() => []),
    ])
    cachedLibraries = libs
    cachedVirtualLibraries = vlibs
    libraries.value = libs
    virtualLibraries.value = vlibs
  } catch {
    // ignore
  }
}

let scanStatusInFlight = false
async function syncScanStatus() {
  if (scanStatusInFlight) return
  scanStatusInFlight = true
  try {
    const jobs = await apiFetch<
      {
        job_id: string
        library_id: string | null
        library_name: string
        status: string
        processed: number
        total: number
        current_title?: string | null
      }[]
    >('/api/v1/libraries/scan/status')
    const relevant = jobs.find(
      (j) =>
        (j.status === 'running' || j.status === 'queued') &&
        (!activeLibraryId.value || j.library_id === null || j.library_id === activeLibraryId.value),
    )
    if (relevant) {
      scanning.value = true
      scanProgress.value = {
        library_name: relevant.library_name,
        processed: relevant.processed,
        total: relevant.total,
        current_title: relevant.current_title ?? '',
      }
    } else {
      const wasScanning = scanning.value
      scanning.value = false
      scanProgress.value = null
      if (wasScanning) {
        await loadItems()
      }
    }
  } catch {
    // Non-fatal
  } finally {
    scanStatusInFlight = false
  }
}

function isRelevantScanEvent(payload: { library_id?: string | null }): boolean {
  if (!activeLibraryId.value) return true
  return !payload.library_id || payload.library_id === activeLibraryId.value
}

function connectEvents() {
  eventSource?.close()
  eventSource = new EventSource(`${getBasePath()}/api/v1/events`)
  eventSource.addEventListener('connected', () => {
    void syncScanStatus()
  })
  eventSource.addEventListener('scan_started', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      if (!isRelevantScanEvent(payload)) return
      scanning.value = true
      scanProgress.value = {
        library_name: payload.library_name,
        processed: 0,
        total: 0,
        current_title: '',
      }
    } catch {
      // ignore
    }
  })
  eventSource.addEventListener('scan_progress', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      if (!isRelevantScanEvent(payload)) return
      scanning.value = true
      scanProgress.value = {
        library_name: payload.library_name,
        processed: payload.processed,
        total: payload.total,
        current_title: payload.current_title,
      }
    } catch {
      // ignore malformed event
    }
  })
  eventSource.addEventListener('scan_completed', async (ev) => {
    let completedUnmatched = 0
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      if (!isRelevantScanEvent(payload)) return
      completedUnmatched = Number(payload?.summary?.unmatched_count ?? 0)
    } catch {
      // proceed
    }
    scanning.value = false
    scanProgress.value = null
    lastScanUnmatchedCount.value = completedUnmatched
    await loadItems()
  })
  eventSource.addEventListener('scan_failed', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      if (!isRelevantScanEvent(payload)) return
      scanning.value = false
      scanProgress.value = null
      error.value = payload.error ? t('library.scanFailed', { error: payload.error }) : t('library.backgroundScanFailed')
    } catch {
      scanning.value = false
      scanProgress.value = null
      error.value = t('library.backgroundScanFailed')
    }
  })
  eventSource.addEventListener('media_updated', () => {
    scheduleSseReload()
  })
  eventSource.addEventListener('download_imported', () => {
    scheduleSseReload()
  })
}

async function scanNow() {
  scanning.value = true
  error.value = null
  try {
    const base = activeLibraryId.value
      ? `/api/v1/libraries/${activeLibraryId.value}/scan`
      : '/api/v1/libraries/scan-all'
    await apiFetch(`${base}?background=true`, { method: 'POST' })
  } catch (err) {
    scanning.value = false
    error.value = err instanceof ApiError ? formatApiError(err, 'library.scanStartFailed') : t('library.scanStartFailed')
  }
}

async function onMediaAdded(created: SearchLibraryItem) {
  showAddModal.value = false
  await loadItems()
  showNotice(t('library.addedNotice', { title: created.title }))
}

async function onMassEditApplied(summary: string) {
  showMassEditModal.value = false
  selectedIds.value = new Set()
  selectMode.value = false
  await loadItems()
  showNotice(summary)
}

function onDocumentClick(e: MouseEvent) {
  const target = e.target as HTMLElement | null
  if (showDisplayMenu.value && !target?.closest('[data-display-menu]')) {
    showDisplayMenu.value = false
  }
}

onMounted(() => {
  loadPrefs()
  loadItems()
  if (!cachedLibraries) {
    loadLibraries()
  }
  connectEvents()
  document.addEventListener('click', onDocumentClick)
})

watch(loadMoreSentinel, (el) => {
  loadMoreObserver?.disconnect()
  loadMoreObserver = null
  if (!el || typeof IntersectionObserver === 'undefined') return
  loadMoreObserver = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        loadMoreItems()
      }
    },
    { rootMargin: '600px' },
  )
  loadMoreObserver.observe(el)
})

onBeforeUnmount(() => {
  eventSource?.close()
  loadMoreObserver?.disconnect()
  loadMoreObserver = null
  document.removeEventListener('click', onDocumentClick)
  if (noticeTimer) clearTimeout(noticeTimer)
  if (sseRefreshTimer) clearTimeout(sseRefreshTimer)
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
})

watch([activeLibraryId, activeVirtualLibraryId], () => {
  selectedIds.value = new Set()
  activeSectionKey.value = null
  const mt = activeVirtualLibrary.value?.media_type || activeLibrary.value?.media_type
  if (mt === 'movies') {
    if (sortKey.value === 'progress') {
      sortKey.value = 'title'
      sortDir.value = 'asc'
    }
    if (filters.seriesStatus) {
      filters.seriesStatus = ''
    }
  }
  void syncScanStatus()
  loadItems()
})

watch([sortKey, sortDir], () => {
  activeSectionKey.value = null
})

watch([debouncedSearch, filters], () => {
  if (selectedIds.value.size > 0) {
    selectedIds.value = new Set()
  }
})
</script>

<template>
  <div class="w-full space-y-6">
      <!-- Top Summary & Actions Row -->
      <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:flex-wrap sm:items-end sm:justify-between">
        <div class="min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <h1 class="truncate text-xl font-semibold tracking-tight">{{ pageTitle }}</h1>
            <Badge variant="secondary" class="font-mono text-xs tabular-nums">
              {{ totalMatchingItems }}<span v-if="totalMatchingItems !== libraryTotalItems" class="text-muted-foreground"> / {{ libraryTotalItems }}</span>
            </Badge>
          </div>
          <p class="mt-0.5 text-sm text-muted-foreground tabular-nums">
            {{ t('library.summaryFootprint', { size: formatBytes(totalFootprintBytes), missing: missingCount }) }}
          </p>
        </div>

        <div class="flex w-full sm:w-auto flex-wrap items-center gap-2">
          <div class="relative w-full sm:w-60">
            <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2.5 size-3.5 text-muted-foreground" />
            <Input
              v-model="search"
              :placeholder="t('library.filterPlaceholder')"
              class="h-10 sm:h-8 pl-8 text-base sm:text-xs"
            />
          </div>
          <Button
            v-if="canManageLibrary"
            size="sm"
            :variant="selectMode ? 'default' : 'outline'"
            class="h-10 sm:h-8 text-xs"
            @click="toggleSelectMode"
          >
            <SquareCheck class="size-3.5" />
            {{ t('library.select') }}
          </Button>
          <Button
            v-if="canManageLibrary"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 text-xs"
            :disabled="scanning"
            @click="scanNow"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': scanning }" />
            {{ scanning ? t('library.scanning') : t('library.scan') }}
          </Button>
          <Button v-if="canManageLibrary" size="sm" class="h-10 sm:h-8 text-xs" @click="showAddModal = true">
            <Plus class="size-3.5" />
            {{ t('library.addTitle') }}
          </Button>
          <RouterLink
            v-if="canManageSettings"
            to="/settings/libraries"
            :aria-label="t('library.manageLibrariesAria')"
            class="inline-flex h-10 min-w-10 sm:h-8 sm:min-w-0 items-center justify-center gap-1.5 rounded-md bg-secondary px-3 text-xs font-medium text-secondary-foreground transition-colors hover:bg-secondary/80"
          >
            <FolderPlus class="size-3.5" />
            <span class="hidden sm:inline">{{ t('library.manage') }}</span>
          </RouterLink>
        </div>
      </div>

      <!-- Library Control Bar: Sort, Quick Filters, Poster Size, Display Options, View Switcher -->
      <div class="flex flex-wrap items-center justify-between gap-2.5 rounded-xl border bg-card/70 px-3 py-2">
        <div class="flex flex-wrap items-center gap-2">
          <!-- Sort selector + direction -->
          <div class="flex items-center overflow-hidden rounded-md border bg-background">
            <span class="select-none pl-2.5 pr-1 text-xs text-muted-foreground">{{ t('library.sortLabel') }}</span>
            <select
              :value="sortKey"
              :aria-label="t('library.sortAria')"
              class="h-10 sm:h-8 cursor-pointer bg-transparent pr-2 text-base sm:text-xs font-medium focus:outline-none"
              @change="onSortKeyChange(($event.target as HTMLSelectElement).value as LibrarySortKey)"
            >
              <option value="title">{{ t('library.sortOptions.title') }}</option>
              <option value="year">{{ t('library.sortOptions.year') }}</option>
              <option value="rating">{{ t('library.sortOptions.rating') }}</option>
              <option value="added">{{ t('library.sortOptions.added') }}</option>
              <option value="size">{{ t('library.sortOptions.size') }}</option>
              <option value="runtime">{{ t('library.sortOptions.runtime') }}</option>
              <option v-if="hasTvItems" value="progress">{{ t('library.sortOptions.progress') }}</option>
            </select>
            <button
              type="button"
              :title="sortDir === 'asc' ? t('library.sortAscTitle') : t('library.sortDescTitle')"
              :aria-label="sortDir === 'asc' ? t('library.sortAscAria') : t('library.sortDescAria')"
              class="flex h-10 sm:h-8 cursor-pointer items-center justify-center border-l px-2.5 sm:px-2 text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              @click="toggleSortDir"
            >
              <ArrowUpNarrowWide v-if="sortDir === 'asc'" class="size-3.5" />
              <ArrowDownWideNarrow v-else class="size-3.5" />
            </button>
          </div>

          <!-- Filter Drawer Button -->
          <Button
            size="sm"
            :variant="showFilters || activeFilterCount > 0 ? 'secondary' : 'outline'"
            class="h-10 sm:h-8 text-xs"
            :aria-expanded="showFilters"
            @click="showFilters = !showFilters"
          >
            <SlidersHorizontal class="size-3.5" />
            {{ t('library.filters') }}
            <Badge v-if="activeFilterCount > 0" variant="default" class="ml-1 h-4 px-1.5 font-mono text-[10px]">
              {{ activeFilterCount }}
            </Badge>
          </Button>

          <!-- Quick Filter Pills -->
          <div class="hidden items-center gap-1.5 xl:flex">
            <button
              type="button"
              class="cursor-pointer rounded-full border px-2.5 py-1 text-xs transition-colors"
              :class="filters.status === 'missing' ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-accent'"
              @click="filters.status = filters.status === 'missing' ? '' : 'missing'"
            >
              {{ t('library.quickMissing') }}
            </button>
            <button
              type="button"
              class="cursor-pointer rounded-full border px-2.5 py-1 text-xs transition-colors"
              :class="filters.quality === '4K' ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-accent'"
              @click="filters.quality = filters.quality === '4K' ? '' : '4K'"
            >
              4K
            </button>
            <button
              type="button"
              class="cursor-pointer rounded-full border px-2.5 py-1 text-xs transition-colors"
              :class="filters.quality === 'HDR' ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-accent'"
              @click="filters.quality = filters.quality === 'HDR' ? '' : 'HDR'"
            >
              HDR / DV
            </button>
            <button
              type="button"
              class="cursor-pointer rounded-full border px-2.5 py-1 text-xs transition-colors"
              :class="filters.multiVersion ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-accent'"
              @click="filters.multiVersion = !filters.multiVersion"
            >
              {{ t('library.quickMultiVersion') }}
            </button>
            <button
              v-if="hasTvItems"
              type="button"
              class="cursor-pointer rounded-full border px-2.5 py-1 text-xs transition-colors"
              :class="filters.seriesStatus === 'continuing' ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-accent'"
              @click="filters.seriesStatus = filters.seriesStatus === 'continuing' ? '' : 'continuing'"
            >
              {{ t('library.quickContinuing') }}
            </button>
          </div>

          <Button
            v-if="activeFilterCount > 0 || search"
            size="sm"
            variant="ghost"
            class="h-10 sm:h-8 px-2 text-xs text-muted-foreground hover:text-foreground"
            @click="clearAllFilters"
          >
            {{ t('library.reset') }}
          </Button>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <!-- Poster Size Slider -->
          <div
            v-if="viewMode === 'poster'"
            class="hidden h-8 items-center gap-2 rounded-md border bg-background px-2.5 text-xs sm:flex"
          >
            <span class="text-muted-foreground">{{ t('library.size') }}</span>
            <input
              v-model.number="displayOpts.density"
              type="range"
              min="1"
              max="3"
              step="1"
              class="w-16 cursor-pointer accent-primary"
              :aria-label="t('library.posterSizeAria')"
            />
          </div>

          <!-- Display Options Dropdown -->
          <div class="relative" data-display-menu>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8 text-xs"
              :aria-expanded="showDisplayMenu"
              @click="showDisplayMenu = !showDisplayMenu"
            >
              {{ t('library.options') }}
            </Button>
            <div
              v-if="showDisplayMenu"
              class="fixed inset-x-3 top-44 sm:inset-x-auto sm:top-auto sm:absolute sm:right-0 z-40 mt-1.5 sm:w-56 space-y-1.5 rounded-lg border bg-popover p-3 text-xs text-popover-foreground shadow-lg"
            >
              <p class="border-b pb-1.5 font-semibold">{{ t('library.displayOptions') }}</p>
              <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center justify-between py-1 sm:py-0.5">
                <span>{{ t('library.optGroupHeaders') }}</span>
                <input v-model="displayOpts.groupHeaders" type="checkbox" class="accent-primary" />
              </label>
              <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center justify-between py-1 sm:py-0.5">
                <span>{{ t('library.optShowBadges') }}</span>
                <input v-model="displayOpts.showBadges" type="checkbox" class="accent-primary" />
              </label>
              <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center justify-between py-1 sm:py-0.5">
                <span>{{ t('library.optShowMonitored') }}</span>
                <input v-model="displayOpts.showMonitored" type="checkbox" class="accent-primary" />
              </label>
              <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center justify-between py-1 sm:py-0.5">
                <span>{{ t('library.optShowScrubber') }}</span>
                <input v-model="displayOpts.showScrubber" type="checkbox" class="accent-primary" />
              </label>
            </div>
          </div>

          <!-- 4-Way View Mode Switcher -->
          <div role="group" :aria-label="t('library.viewModeAria')" class="flex items-center rounded-md border bg-background p-0.5 text-xs">
            <button
              type="button"
              :title="t('library.viewPosterTitle')"
              :aria-label="t('library.viewPosterTitle')"
              :aria-pressed="viewMode === 'poster'"
              class="flex h-10 min-w-10 sm:h-7 sm:min-w-0 cursor-pointer items-center justify-center gap-1 rounded px-2 transition-colors"
              :class="viewMode === 'poster' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              @click="viewMode = 'poster'"
            >
              <LayoutGrid class="size-3.5" />
              <span class="hidden md:inline">{{ t('library.viewPosterShort') }}</span>
            </button>
            <button
              type="button"
              :title="t('library.viewOverviewTitle')"
              :aria-label="t('library.viewOverviewTitle')"
              :aria-pressed="viewMode === 'overview'"
              class="flex h-10 min-w-10 sm:h-7 sm:min-w-0 cursor-pointer items-center justify-center gap-1 rounded px-2 transition-colors"
              :class="viewMode === 'overview' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              @click="viewMode = 'overview'"
            >
              <LayoutList class="size-3.5" />
              <span class="hidden md:inline">{{ t('library.viewOverviewShort') }}</span>
            </button>
            <button
              type="button"
              :title="t('library.viewTableTitle')"
              :aria-label="t('library.viewTableTitle')"
              :aria-pressed="viewMode === 'table'"
              class="flex h-10 min-w-10 sm:h-7 sm:min-w-0 cursor-pointer items-center justify-center gap-1 rounded px-2 transition-colors"
              :class="viewMode === 'table' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              @click="viewMode = 'table'"
            >
              <Table2 class="size-3.5" />
              <span class="hidden md:inline">{{ t('library.viewTableTitle') }}</span>
            </button>
            <button
              type="button"
              :title="t('library.viewCompactTitle')"
              :aria-label="t('library.viewCompactTitle')"
              :aria-pressed="viewMode === 'compact'"
              class="flex h-10 min-w-10 sm:h-7 sm:min-w-0 cursor-pointer items-center justify-center gap-1 rounded px-2 transition-colors"
              :class="viewMode === 'compact' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              @click="viewMode = 'compact'"
            >
              <List class="size-3.5" />
              <span class="hidden md:inline">{{ t('library.viewCompactShort') }}</span>
            </button>
          </div>
        </div>
      </div>

      <!-- Expandable Filter Drawer -->
      <div
        v-if="showFilters"
        class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:flex lg:flex-wrap lg:items-center rounded-xl border bg-card/50 px-3.5 py-3 text-xs"
      >
        <label class="flex min-w-0 items-center gap-1.5">
          <span class="shrink-0 text-muted-foreground">{{ t('library.filterGenreLabel') }}</span>
          <select v-model="filters.genre" class="h-10 sm:h-8 w-full lg:w-auto min-w-0 rounded-md border bg-background px-2 text-base sm:text-xs">
            <option value="">{{ t('library.filterAllGenres') }}</option>
            <option v-for="g in availableGenres" :key="g" :value="g">{{ g }}</option>
          </select>
        </label>

        <label class="flex min-w-0 items-center gap-1.5">
          <span class="shrink-0 text-muted-foreground">{{ t('library.filterStatusLabel') }}</span>
          <select v-model="filters.status" class="h-10 sm:h-8 w-full lg:w-auto min-w-0 rounded-md border bg-background px-2 text-base sm:text-xs">
            <option value="">{{ t('library.filterAnyStatus') }}</option>
            <option value="available">{{ t('library.filterStatusAvailable') }}</option>
            <option value="missing">{{ t('library.filterStatusMissing') }}</option>
            <option value="cutoff_unmet">{{ t('library.filterStatusUpgrades') }}</option>
            <option value="unmonitored">{{ t('library.filterStatusUnmonitored') }}</option>
          </select>
        </label>

        <label class="flex min-w-0 items-center gap-1.5">
          <span class="shrink-0 text-muted-foreground">{{ t('library.filterQualityLabel') }}</span>
          <select v-model="filters.quality" class="h-10 sm:h-8 w-full lg:w-auto min-w-0 rounded-md border bg-background px-2 text-base sm:text-xs">
            <option value="">{{ t('library.filterAnyQuality') }}</option>
            <option value="4K">4K / 2160p</option>
            <option value="1080p">1080p</option>
            <option value="HDR">HDR / Dolby Vision</option>
          </select>
        </label>

        <label v-if="availableContentRatings.length > 0" class="flex min-w-0 items-center gap-1.5">
          <span class="shrink-0 text-muted-foreground">{{ t('library.filterRatingLabel') }}</span>
          <select v-model="filters.contentRating" class="h-10 sm:h-8 w-full lg:w-auto min-w-0 rounded-md border bg-background px-2 text-base sm:text-xs">
            <option value="">{{ t('library.filterAnyRating') }}</option>
            <option v-for="cr in availableContentRatings" :key="cr" :value="cr">{{ cr }}</option>
          </select>
        </label>

        <label v-if="hasTvItems" class="flex min-w-0 items-center gap-1.5">
          <span class="shrink-0 text-muted-foreground">{{ t('library.filterSeriesLabel') }}</span>
          <select v-model="filters.seriesStatus" class="h-10 sm:h-8 w-full lg:w-auto min-w-0 rounded-md border bg-background px-2 text-base sm:text-xs">
            <option value="">{{ t('library.filterAllSeries') }}</option>
            <option value="continuing">{{ t('library.filterSeriesContinuing') }}</option>
            <option value="ended">{{ t('library.filterSeriesEnded') }}</option>
          </select>
        </label>

        <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center gap-2 py-1 sm:py-0">
          <input v-model="filters.multiVersion" type="checkbox" class="accent-primary" />
          <span>{{ t('library.filterMultiVersionOnly') }}</span>
        </label>
      </div>

      <!-- Live SSE Scan Progress Banner -->
      <div v-if="scanning" class="space-y-2 rounded-lg border bg-card p-3.5 text-xs">
        <div class="flex items-center justify-between gap-2">
          <span class="min-w-0 flex-1 truncate font-medium">
            {{ t('library.scanningBanner', { name: scanProgress?.library_name ?? t('nav.libraries') }) }}
            <span v-if="scanProgress?.current_title" class="text-muted-foreground">
              — {{ scanProgress.current_title }}
            </span>
          </span>
          <span v-if="scanProgress && scanProgress.total > 0" class="shrink-0 font-mono tabular-nums text-muted-foreground">
            {{ scanProgress.processed }} / {{ scanProgress.total }}
          </span>
        </div>
        <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
          <div
            class="h-full bg-primary transition-all duration-300"
            :style="{
              width:
                scanProgress && scanProgress.total > 0
                  ? `${Math.min(100, Math.round((scanProgress.processed / scanProgress.total) * 100))}%`
                  : '35%',
            }"
          />
        </div>
      </div>

      <div
        v-if="!scanning && lastScanUnmatchedCount > 0"
        role="status"
        class="flex flex-col gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-2.5 text-sm text-amber-800 dark:text-amber-300 sm:flex-row sm:items-center sm:justify-between"
      >
        <span class="min-w-0 break-words">
          {{ t('library.scanUnmatchedNotice', { count: lastScanUnmatchedCount }) }}
        </span>
        <div class="flex items-center gap-2 shrink-0">
          <Button size="sm" variant="outline" class="h-10 sm:h-7" as-child>
            <RouterLink :to="activeLibraryId ? `/unmatched?library_id=${activeLibraryId}` : '/unmatched'">
              {{ t('library.reviewUnmatched') }}
            </RouterLink>
          </Button>
          <button
            type="button"
            class="shrink-0 cursor-pointer rounded p-1 hover:bg-amber-500/20"
            :aria-label="t('common.dismiss')"
            @click="lastScanUnmatchedCount = 0"
          >
            <X class="size-4" />
          </button>
        </div>
      </div>

      <div
        v-if="error"
        role="alert"
        class="flex items-start justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
      >
        <span class="min-w-0 break-words">{{ error }}</span>
        <button
          type="button"
          class="shrink-0 cursor-pointer rounded p-1 text-destructive/80 hover:bg-destructive/15 hover:text-destructive"
          :aria-label="t('common.dismissError')"
          @click="error = null"
        >
          <X class="size-4" />
        </button>
      </div>

      <div
        v-if="statusNotice"
        role="status"
        class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
      >
        {{ statusNotice }}
      </div>

      <!-- Loading Skeleton State -->
      <div
        v-if="loading && items.length === 0"
        aria-busy="true"
        class="grid grid-cols-3 gap-2 sm:gap-3 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
      >
        <span class="sr-only">{{ t('library.loadingLibrary') }}</span>
        <div v-for="n in 12" :key="n" class="overflow-hidden rounded-xl border bg-card">
          <div class="aspect-[2/3] w-full animate-pulse bg-muted" />
          <div class="space-y-1.5 p-2.5">
            <div class="h-3.5 w-3/4 animate-pulse rounded bg-muted" />
            <div class="h-3 w-1/2 animate-pulse rounded bg-muted" />
          </div>
        </div>
      </div>

      <!-- Empty Library State -->
      <div
        v-else-if="!loading && libraryTotalItems === 0"
        class="flex min-h-[50dvh] flex-col items-center justify-center rounded-xl border border-dashed p-6 sm:p-10 text-center"
      >
        <Film class="size-10 text-muted-foreground/60" />
        <h2 class="mt-3 text-base font-medium">{{ t('library.emptyTitle') }}</h2>
        <p class="mt-1 max-w-sm text-sm text-muted-foreground">
          {{
            canManageSettings
              ? t('library.emptyDescriptionAdmin')
              : t('library.emptyDescriptionUser')
          }}
        </p>
        <div class="mt-4 flex flex-wrap items-center justify-center gap-2">
          <Button v-if="canManageLibrary" size="sm" class="h-10 sm:h-8" @click="showAddModal = true">
            <Plus class="size-3.5" />
            {{ t('library.addTitle') }}
          </Button>
          <RouterLink v-if="canManageSettings" to="/settings/libraries">
            <Button size="sm" :variant="canManageLibrary ? 'outline' : 'default'" class="h-10 sm:h-8">
              {{ t('library.configureLibraries') }}
            </Button>
          </RouterLink>
        </div>
      </div>

      <!-- Empty Filter State -->
      <div
        v-else-if="!loading && totalMatchingItems === 0"
        class="flex min-h-[36dvh] flex-col items-center justify-center rounded-xl border border-dashed p-6 sm:p-10 text-center"
      >
        <h2 class="text-sm font-medium">{{ t('library.noMatchesTitle') }}</h2>
        <p class="mt-1 text-xs text-muted-foreground">
          {{ t('library.noMatchesDescription') }}
        </p>
        <Button size="sm" variant="outline" class="mt-3 h-10 sm:h-8" @click="clearAllFilters">
          {{ t('library.resetFilters') }}
        </Button>
      </div>

      <!-- Main Grouped Library Content + Side Scrubber Rail -->
      <div v-else class="flex items-start gap-1.5 sm:gap-4">
        <div class="min-w-0 flex-1 space-y-6 sm:space-y-7" :class="selectMode ? 'pb-32 sm:pb-20' : 'pb-16'">
          <section
            v-for="(group, groupIdx) in visibleGroupedItems"
            :id="group.anchorId"
            :key="group.key"
            class="scroll-mt-20 space-y-2.5 sm:space-y-3 [content-visibility:auto] [contain-intrinsic-size:auto_320px]"
          >
            <!-- Section Divider Header with Horizontal Line -->
            <div
              v-if="displayOpts.groupHeaders"
              class="sticky top-14 z-10 flex items-center gap-3 bg-background/95 py-2 backdrop-blur-xs"
            >
              <span class="text-sm font-bold tracking-wide text-foreground">
                {{ group.key }}
              </span>
              <div class="h-px flex-1 bg-border" />
              <span class="rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] tabular-nums text-muted-foreground">
                {{ group.items.length }}
              </span>
            </div>

            <!-- VIEW 1: POSTER GRID -->
            <div v-if="viewMode === 'poster'" :class="posterGridClass">
              <component
                :is="selectMode ? 'div' : RouterLink"
                v-for="item in group.items"
                :key="item.id"
                :to="selectMode ? undefined : `/media/${item.id}`"
                :role="selectMode ? 'checkbox' : undefined"
                :aria-checked="selectMode ? selectedIds.has(item.id) : undefined"
                :aria-label="selectMode ? t('library.selectItemAria', { title: item.title }) : undefined"
                :tabindex="selectMode ? 0 : undefined"
                class="group relative block cursor-pointer overflow-hidden border bg-card transition-all select-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring [content-visibility:auto] [contain-intrinsic-size:110px_200px]"
                :class="[
                  displayOpts.density === 1 ? 'rounded-lg sm:rounded-xl' : 'rounded-xl',
                  selectedIds.has(item.id)
                    ? 'border-primary ring-2 ring-primary ring-offset-2 ring-offset-background shadow-md'
                    : selectMode
                      ? 'border-border hover:border-primary/70'
                      : 'hover:border-primary/50',
                ]"
                @click="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.space.prevent="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.enter.prevent="selectMode ? toggleSelected(item.id) : undefined"
              >
                <div class="relative aspect-[2/3] w-full bg-muted">
                  <img
                    v-if="item.poster_url"
                    :src="posterThumbUrl(item.poster_url)"
                    :alt="item.title"
                    class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                    loading="lazy"
                    decoding="async"
                  />
                  <div v-else class="flex h-full items-center justify-center p-2 sm:p-4 text-center text-[11px] sm:text-xs text-muted-foreground">
                    {{ item.title }}
                  </div>

                  <!-- Selected poster tint overlay -->
                  <div
                    v-if="selectMode && selectedIds.has(item.id)"
                    class="pointer-events-none absolute inset-0 bg-primary/20 transition-colors"
                  />

                  <!-- Top-left: Checkbox badge & Monitored dot -->
                  <div
                    class="absolute z-10 flex items-center gap-1.5"
                    :class="displayOpts.density === 1 ? 'left-1.5 top-1.5 sm:left-2 sm:top-2' : 'left-2 top-2'"
                  >
                    <span
                      v-if="selectMode"
                      class="inline-flex size-6 items-center justify-center rounded-md border-2 transition-colors shadow-sm"
                      :class="
                        selectedIds.has(item.id)
                          ? 'border-primary bg-primary text-primary-foreground shadow-md'
                          : 'border-white/85 bg-black/60 text-transparent backdrop-blur-xs group-hover:border-primary'
                      "
                    >
                      <Check class="size-4" :stroke-width="3" />
                    </span>
                    <span
                      v-if="displayOpts.showMonitored"
                      :title="isItemMonitored(item) ? t('library.monitored') : t('library.unmonitored')"
                      class="rounded-full border border-black/50 shadow-xs"
                      :class="[
                        displayOpts.density === 1 ? 'size-2 sm:size-2.5' : 'size-2.5',
                        isItemMonitored(item) ? 'bg-emerald-500' : 'bg-zinc-500/80',
                      ]"
                    />
                  </div>

                  <!-- Top-right: Quality / HDR / Multi-Version Badges -->
                  <div
                    v-if="displayOpts.showBadges"
                    class="absolute flex flex-col items-end gap-0.5 sm:gap-1"
                    :class="displayOpts.density === 1 ? 'right-1 top-1 sm:right-2 sm:top-2' : 'right-1.5 top-1.5 sm:right-2 sm:top-2'"
                  >
                    <Badge
                      v-if="isItemMissing(item)"
                      variant="destructive"
                      class="shadow-xs"
                      :class="displayOpts.density === 1 ? 'px-1 py-0 text-[8px] sm:px-2 sm:py-0.5 sm:text-[10px]' : 'px-1.5 py-0 text-[9px] sm:px-2 sm:py-0.5 sm:text-[10px]'"
                    >
                      {{ t('library.missing') }}
                    </Badge>
                    <Badge
                      v-else-if="getItemResolution(item)"
                      variant="secondary"
                      class="bg-background/85 backdrop-blur-xs"
                      :class="displayOpts.density === 1 ? 'px-1 py-0 text-[8px] sm:px-2 sm:py-0.5 sm:text-[10px]' : 'px-1.5 py-0 text-[9px] sm:px-2 sm:py-0.5 sm:text-[10px]'"
                    >
                      {{ getItemResolution(item) }}
                    </Badge>
                    <Badge
                      v-if="getItemHdr(item)"
                      variant="secondary"
                      class="bg-background/85 text-amber-700 dark:text-amber-400 backdrop-blur-xs"
                      :class="displayOpts.density === 1 ? 'hidden sm:inline-flex text-[10px]' : 'px-1.5 py-0 text-[9px] sm:px-2 sm:py-0.5 sm:text-[10px]'"
                    >
                      {{ getItemHdr(item) }}
                    </Badge>
                    <Badge
                      v-if="item.versions.length > 1"
                      variant="secondary"
                      class="bg-background/85 text-sky-700 dark:text-sky-400 backdrop-blur-xs"
                      :class="displayOpts.density === 1 ? 'hidden sm:inline-flex text-[10px]' : 'px-1.5 py-0 text-[9px] sm:px-2 sm:py-0.5 sm:text-[10px]'"
                    >
                      {{ t('library.versionsShort', { count: item.versions.length }) }}
                    </Badge>
                  </div>

                  <!-- Bottom TV Episode Progress Bar -->
                  <div
                    v-if="item.media_type !== 'movies' && (item.episode_count ?? 0) > 0"
                    class="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/80 via-black/40 to-transparent"
                    :class="displayOpts.density === 1 ? 'p-1.5 pt-3 sm:p-2 sm:pt-5' : 'p-1.5 pt-4 sm:p-2 sm:pt-5'"
                  >
                    <div
                      class="mb-1 flex items-center justify-between font-mono text-[9px] sm:text-[10px] tabular-nums text-white/90"
                      :class="displayOpts.density === 1 ? 'hidden sm:flex' : 'flex'"
                    >
                      <span>{{ t('library.episodesShort', { available: item.available_episode_count ?? 0, total: item.episode_count }) }}</span>
                      <span>{{ getEpisodeProgressPct(item) }}%</span>
                    </div>
                    <div class="h-1 w-full overflow-hidden rounded-full bg-white/25">
                      <div
                        class="h-full rounded-full"
                        :class="getEpisodeProgressPct(item) === 100 ? 'bg-emerald-400' : 'bg-amber-400'"
                        :style="{ width: `${getEpisodeProgressPct(item)}%` }"
                      />
                    </div>
                  </div>
                </div>

                <div :class="displayOpts.density === 1 ? 'p-1 sm:p-2' : 'p-1.5 sm:p-2'">
                  <p
                    class="truncate font-medium leading-snug"
                    :class="displayOpts.density === 1 ? 'text-[10px] sm:text-xs' : 'text-[11px] sm:text-xs'"
                  >
                    {{ item.title }}
                  </p>
                  <div
                    class="mt-0.5 items-center justify-between gap-1 text-[10px] sm:text-[11px] text-muted-foreground"
                    :class="displayOpts.density === 1 ? 'hidden sm:flex' : 'flex'"
                  >
                    <span class="shrink-0 tabular-nums">{{ item.year || '—' }}</span>
                    <span
                      v-if="item.media_type === 'movies' && getItemSizeBytes(item) > 0"
                      class="hidden sm:inline truncate font-mono text-[10px] tabular-nums"
                    >
                      {{ formatBytes(getItemSizeBytes(item)) }}
                    </span>
                    <span v-else class="hidden sm:inline truncate capitalize">{{ item.status || item.media_type }}</span>
                  </div>
                </div>
              </component>
            </div>

            <!-- VIEW 2: OVERVIEW CARDS -->
            <div v-else-if="viewMode === 'overview'" class="grid grid-cols-1 gap-3 xl:grid-cols-2 2xl:grid-cols-3">
              <component
                :is="selectMode ? 'div' : RouterLink"
                v-for="item in group.items"
                :key="item.id"
                :to="selectMode ? undefined : `/media/${item.id}`"
                :role="selectMode ? 'checkbox' : undefined"
                :aria-checked="selectMode ? selectedIds.has(item.id) : undefined"
                :aria-label="selectMode ? t('library.selectItemAria', { title: item.title }) : undefined"
                :tabindex="selectMode ? 0 : undefined"
                class="flex cursor-pointer gap-4 rounded-xl border bg-card p-3.5 transition-all select-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                :class="
                  selectedIds.has(item.id)
                    ? 'border-primary bg-primary/5 ring-2 ring-primary ring-offset-2 ring-offset-background shadow-md'
                    : 'hover:border-primary/50'
                "
                @click="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.space.prevent="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.enter.prevent="selectMode ? toggleSelected(item.id) : undefined"
              >
                <div class="relative aspect-[2/3] w-20 shrink-0 overflow-hidden rounded-lg bg-muted sm:w-24">
                  <img
                    v-if="item.poster_url"
                    :src="posterThumbUrl(item.poster_url)"
                    :alt="item.title"
                    class="h-full w-full object-cover"
                    loading="lazy"
                    decoding="async"
                  />
                  <div v-else class="flex h-full items-center justify-center p-2 text-center text-[11px] text-muted-foreground">
                    {{ item.title }}
                  </div>
                  <div
                    v-if="selectMode && selectedIds.has(item.id)"
                    class="pointer-events-none absolute inset-0 bg-primary/20"
                  />
                  <span
                    v-if="selectMode"
                    class="absolute left-1.5 top-1.5 inline-flex size-6 items-center justify-center rounded-md border-2 shadow-sm transition-colors"
                    :class="
                      selectedIds.has(item.id)
                        ? 'border-primary bg-primary text-primary-foreground shadow-md'
                        : 'border-white/85 bg-black/60 text-transparent backdrop-blur-xs'
                    "
                  >
                    <Check class="size-4" :stroke-width="3" />
                  </span>
                </div>

                <div class="flex min-w-0 flex-1 flex-col justify-between gap-2">
                  <div>
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <div class="flex min-w-0 items-center gap-2">
                        <h3 class="truncate text-sm font-semibold">{{ item.title }}</h3>
                        <span v-if="item.year" class="text-xs text-muted-foreground">({{ item.year }})</span>
                        <Badge v-if="item.content_rating" variant="outline" class="text-[10px]">
                          {{ item.content_rating }}
                        </Badge>
                      </div>
                      <Badge
                        :variant="isItemMonitored(item) ? 'secondary' : 'outline'"
                        class="text-[10px]"
                        :class="isItemMonitored(item) ? 'text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
                      >
                        {{ isItemMonitored(item) ? t('library.monitored') : t('library.unmonitored') }}
                      </Badge>
                    </div>
                    <p class="mt-1.5 line-clamp-2 text-xs text-muted-foreground">
                      {{ item.overview || t('library.noOverview') }}
                    </p>
                  </div>

                  <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-2 text-xs">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <Badge
                        v-for="v in item.versions"
                        :key="v.id"
                        variant="secondary"
                        class="font-mono text-[10px]"
                      >
                        {{ v.label }}{{ v.edition ? ` · ${v.edition}` : '' }}
                      </Badge>
                      <span
                        v-for="g in item.genres.slice(0, 3)"
                        :key="g"
                        class="text-[11px] text-muted-foreground"
                      >
                        #{{ g }}
                      </span>
                    </div>
                    <div class="flex items-center gap-3 font-mono text-[11px] text-muted-foreground">
                      <span v-if="item.media_type !== 'movies' && (item.episode_count ?? 0) > 0">
                        {{ t('library.seasonsEpisodesShort', { seasons: item.season_count, available: item.available_episode_count, total: item.episode_count }) }}
                      </span>
                      <span v-else-if="item.runtime_mins">{{ t('library.runtimeMins', { mins: item.runtime_mins }) }}</span>
                      <span>{{ getItemSizeBytes(item) > 0 ? formatBytes(getItemSizeBytes(item)) : t('library.missing') }}</span>
                    </div>
                  </div>
                </div>
              </component>
            </div>

            <!-- VIEW 3: DETAIL LIST (TABLE) -->
            <div v-else-if="viewMode === 'table'" class="-mx-4 overflow-x-auto px-4 sm:mx-0 sm:px-0">
              <table class="w-full border-collapse text-left text-xs">
                <thead v-if="groupIdx === 0">
                  <tr class="text-muted-foreground">
                    <th v-if="selectMode" class="w-9 py-2 pl-3 pr-1" />
                    <th class="px-3 py-2 font-medium">{{ t('library.table.title') }}</th>
                    <th class="px-3 py-2 font-medium whitespace-nowrap">{{ t('library.table.year') }}</th>
                    <th class="px-3 py-2 font-medium whitespace-nowrap">{{ t('library.table.rating') }}</th>
                    <th class="px-3 py-2 font-medium whitespace-nowrap">{{ hasTvItems ? t('library.table.versionsProgress') : t('library.table.versionsQuality') }}</th>
                    <th class="px-3 py-2 font-medium whitespace-nowrap">{{ t('library.table.size') }}</th>
                    <th class="px-3 py-2 font-medium whitespace-nowrap">{{ t('library.table.added') }}</th>
                    <th class="px-3 py-2 text-right font-medium whitespace-nowrap">{{ t('library.table.status') }}</th>
                  </tr>
                </thead>
                <tbody>
                  <tr
                    v-for="item in group.items"
                    :key="item.id"
                    class="cursor-pointer transition-colors hover:bg-accent/50"
                    :class="selectedIds.has(item.id) ? 'bg-accent/70' : ''"
                    @click="handleCardClick(item, $event)"
                  >
                    <td v-if="selectMode" class="rounded-l-lg py-2 pl-3 pr-1">
                      <input
                        type="checkbox"
                        :checked="selectedIds.has(item.id)"
                        :aria-label="t('library.selectItemAria', { title: item.title })"
                        class="cursor-pointer accent-primary"
                        @click.stop="toggleSelected(item.id)"
                      />
                    </td>
                    <td class="px-3 py-2" :class="selectMode ? '' : 'rounded-l-lg'">
                      <div class="flex items-center gap-2.5">
                        <img
                          v-if="item.poster_url"
                          :src="posterThumbUrl(item.poster_url, 'w185')"
                          :alt="item.title"
                          class="h-9 w-6 shrink-0 rounded object-cover"
                          loading="lazy"
                          decoding="async"
                        />
                        <div v-else class="h-9 w-6 shrink-0 rounded bg-muted" />
                        <div class="min-w-0">
                          <component
                            :is="selectMode ? 'span' : RouterLink"
                            :to="selectMode ? undefined : `/media/${item.id}`"
                            class="block max-w-[240px] truncate font-medium text-foreground"
                            :class="selectMode ? '' : 'hover:underline'"
                            @click="selectMode ? undefined : $event.stopPropagation()"
                          >
                            {{ item.title }}
                          </component>
                          <p class="max-w-[240px] truncate text-[11px] text-muted-foreground">
                            {{ item.genres.slice(0, 3).join(', ') || item.media_type }}
                          </p>
                        </div>
                      </div>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap font-mono text-muted-foreground">{{ item.year || '—' }}</td>
                    <td class="px-3 py-2 whitespace-nowrap font-mono text-muted-foreground">{{ item.content_rating || 'NR' }}</td>
                    <td class="px-3 py-2">
                      <div v-if="item.media_type !== 'movies' && (item.episode_count ?? 0) > 0" class="w-32 space-y-1">
                        <div class="flex justify-between font-mono text-[11px]">
                          <span>{{ item.available_episode_count }}/{{ item.episode_count }}</span>
                          <span>{{ getEpisodeProgressPct(item) }}%</span>
                        </div>
                        <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                          <div
                            class="h-full"
                            :class="getEpisodeProgressPct(item) === 100 ? 'bg-emerald-500' : 'bg-amber-500'"
                            :style="{ width: `${getEpisodeProgressPct(item)}%` }"
                          />
                        </div>
                      </div>
                      <div v-else class="flex flex-wrap gap-1">
                        <Badge
                          v-for="v in item.versions"
                          :key="v.id"
                          variant="secondary"
                          class="font-mono text-[10px]"
                        >
                          {{ v.label }}
                        </Badge>
                      </div>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap font-mono text-muted-foreground">
                      {{ getItemSizeBytes(item) > 0 ? formatBytes(getItemSizeBytes(item)) : '—' }}
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap text-muted-foreground">
                      {{ item.created_at ? formatRelativeTime(item.created_at, Date.now(), locale) : '—' }}
                    </td>
                    <td class="rounded-r-lg px-3 py-2 whitespace-nowrap text-right">
                      <Badge
                        :variant="isItemMissing(item) ? 'destructive' : 'secondary'"
                        class="text-[10px]"
                        :class="!isItemMissing(item) ? 'text-emerald-700 dark:text-emerald-400' : ''"
                      >
                        {{ isItemMissing(item) ? t('library.missing') : t('library.available') }}
                      </Badge>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>

            <!-- VIEW 4: COMPACT LIST -->
            <div v-else class="space-y-0.5">
              <component
                :is="selectMode ? 'div' : RouterLink"
                v-for="item in group.items"
                :key="item.id"
                :to="selectMode ? undefined : `/media/${item.id}`"
                :role="selectMode ? 'checkbox' : undefined"
                :aria-checked="selectMode ? selectedIds.has(item.id) : undefined"
                :aria-label="selectMode ? t('library.selectItemAria', { title: item.title }) : undefined"
                :tabindex="selectMode ? 0 : undefined"
                class="flex min-h-10 sm:min-h-0 cursor-pointer items-center justify-between gap-3 rounded-lg border px-3 py-2.5 sm:py-1.5 text-xs transition-colors select-none hover:bg-accent/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                :class="
                  selectedIds.has(item.id)
                    ? 'border-primary bg-primary/10'
                    : 'border-transparent'
                "
                @click="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.space.prevent="selectMode ? toggleSelected(item.id) : undefined"
                @keydown.enter.prevent="selectMode ? toggleSelected(item.id) : undefined"
              >
                <div class="flex min-w-0 items-center gap-2.5">
                  <span
                    v-if="selectMode"
                    class="inline-flex size-5 shrink-0 items-center justify-center rounded border-2 transition-colors"
                    :class="
                      selectedIds.has(item.id)
                        ? 'border-primary bg-primary text-primary-foreground'
                        : 'border-muted-foreground/60 bg-background text-transparent'
                    "
                  >
                    <Check class="size-3.5" :stroke-width="3" />
                  </span>
                  <span
                    class="size-2 shrink-0 rounded-full"
                    :class="isItemMonitored(item) ? 'bg-emerald-500' : 'bg-muted-foreground/40'"
                  />
                  <span class="truncate font-medium">{{ item.title }}</span>
                  <span v-if="item.year" class="shrink-0 font-mono text-muted-foreground">{{ item.year }}</span>
                </div>
                <div class="flex shrink-0 items-center gap-3 font-mono text-[11px] text-muted-foreground">
                  <span class="hidden sm:inline">{{ getItemResolution(item) || t('library.missing') }}</span>
                  <span v-if="item.media_type !== 'movies' && (item.episode_count ?? 0) > 0">
                    {{ item.available_episode_count }}/{{ item.episode_count }}
                  </span>
                  <span v-else>{{ getItemSizeBytes(item) > 0 ? formatBytes(getItemSizeBytes(item)) : '—' }}</span>
                  <span class="w-10 text-right">{{ item.content_rating || 'NR' }}</span>
                </div>
              </component>
            </div>
          </section>

          <!-- Progressive Load Sentinel for Large Libraries -->
          <div
            v-if="hasMoreToRender"
            ref="loadMoreSentinel"
            class="flex items-center justify-center py-4"
          >
            <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="loadingMore" @click="loadMoreItems">
              {{ t('common.loading') }} ({{ items.length }} / {{ totalMatchingItems }})
            </Button>
          </div>
        </div>

        <!-- Dynamic Context-Aware Side Scrubber Rail -->
        <LibraryScrubber
          v-if="displayOpts.showScrubber && scrubberBuckets.length > 1"
          :model="scrubberModel"
          :active-key="activeSectionKey"
          @jump="onScrubberJump"
        />
      </div>
    </div>

    <!-- Floating Bulk Action Bar -->
    <div
      v-if="selectMode"
      class="fixed inset-x-0 bottom-0 z-40 border-t bg-card/95 px-4 pt-2.5 pb-[max(0.625rem,env(safe-area-inset-bottom))] backdrop-blur-xs transition-[left] duration-200"
      :class="shell.sidebarCollapsed ? 'lg:left-16' : 'lg:left-60'"
    >
      <div class="flex w-full flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <span class="font-semibold">{{ t('library.bulk.selectedCount', { count: selectedIds.size }) }}</span>
          <Button size="sm" variant="ghost" class="h-10 sm:h-8 px-2 text-xs text-primary" @click="selectAllVisible">
            {{ t('library.bulk.selectAll', { count: totalMatchingItems }) }}
          </Button>
          <Button size="sm" variant="ghost" class="h-10 sm:h-8 px-2 text-xs text-muted-foreground" @click="clearSelection">
            {{ t('library.bulk.clear') }}
          </Button>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="default" class="h-10 sm:h-8 text-xs" :disabled="bulkBusy || selectedIds.size === 0" @click="showMassEditModal = true">
            {{ t('library.bulk.editSelected') }}
          </Button>
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="bulkBusy || selectedIds.size === 0" @click="bulkSetMonitored(true)">
            {{ t('library.bulk.monitor') }}
          </Button>
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="bulkBusy || selectedIds.size === 0" @click="bulkSetMonitored(false)">
            {{ t('library.bulk.unmonitor') }}
          </Button>
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="bulkBusy || selectedIds.size === 0" @click="bulkRefreshMetadata">
            {{ t('library.bulk.refreshMetadata') }}
          </Button>
          <Button size="sm" variant="ghost" class="h-10 sm:h-8 text-xs" @click="toggleSelectMode">
            {{ t('library.bulk.done') }}
          </Button>
        </div>
      </div>
    </div>

    <AddMediaModal
      :open="showAddModal"
      :default-media-type="activeMediaType"
      :default-library-id="activeLibraryId || undefined"
      :libraries="libraries"
      @close="showAddModal = false"
      @added="onMediaAdded"
    />

    <MassEditModal
      :open="showMassEditModal"
      :selected-ids="Array.from(selectedIds)"
      :library-id="activeLibraryId || null"
      :media-type="activeMediaType"
      :root-folders="activeLibrary?.root_folders"
      @close="showMassEditModal = false"
      @applied="onMassEditApplied"
    />
</template>
