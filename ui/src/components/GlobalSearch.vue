<script setup lang="ts">
import {
  ArrowRight,
  Check,
  Film,
  LoaderCircle,
  Plus,
  Search,
  Sparkles,
  Star,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { formatApiError } from '@/i18n/errors'
import {
  type DiscoverSearchItem,
  mediaTypeLabel,
  type SearchLibraryItem,
  unifiedSearch,
} from '@/lib/search'

import { useAuthStore } from '@/stores/auth'

const { t, te } = useI18n()
const route = useRoute()
const router = useRouter()
const auth = useAuthStore()
const canManageLibrary = computed(() => auth.hasPermission('library.manage'))

const containerRef = ref<HTMLElement | null>(null)
const inputRef = ref<HTMLInputElement | null>(null)

const query = ref('')
const isOpen = ref(false)
const loading = ref(false)
const error = ref<string | null>(null)
const tmdbConfigured = ref(true)
const tmdbError = ref<string | null>(null)
const libraryResults = ref<SearchLibraryItem[]>([])
const discoverResults = ref<DiscoverSearchItem[]>([])
const activeIndex = ref(-1)

let debounceTimer: ReturnType<typeof setTimeout> | null = null
let abortController: AbortController | null = null

const trimmedQuery = computed(() => query.value.trim())

const visibleLibrary = computed(() => libraryResults.value.slice(0, 5))
const visibleDiscover = computed(() => discoverResults.value.slice(0, 6))

type FlatItem =
  | { kind: 'library'; item: SearchLibraryItem }
  | { kind: 'discover'; item: DiscoverSearchItem }
  | { kind: 'view-all' }

const flatItems = computed<FlatItem[]>(() => {
  const list: FlatItem[] = []
  for (const item of visibleLibrary.value) {
    list.push({ kind: 'library', item })
  }
  for (const item of visibleDiscover.value) {
    list.push({ kind: 'discover', item })
  }
  if (trimmedQuery.value.length > 0) {
    list.push({ kind: 'view-all' })
  }
  return list
})

const hasAnyResults = computed(
  () => visibleLibrary.value.length > 0 || visibleDiscover.value.length > 0,
)

const showDropdown = computed(
  () => isOpen.value && trimmedQuery.value.length >= 2,
)

function translateMediaType(mediaType: string): string {
  const key = `common.mediaTypes.${mediaType}`
  return te(key) ? t(key) : mediaTypeLabel(mediaType)
}

function iconForMediaType(mediaType: string) {
  switch (mediaType) {
    case 'tv':
      return Tv
    case 'anime':
      return Sparkles
    default:
      return Film
  }
}

async function runSearch(q: string) {
  abortController?.abort()
  const controller = new AbortController()
  abortController = controller
  loading.value = true
  error.value = null
  tmdbError.value = null

  try {
    const res = await unifiedSearch(q, {
      limit: 8,
      signal: controller.signal,
    })
    // Ignore if query changed or this request was superseded while in-flight
    if (controller.signal.aborted || trimmedQuery.value !== q) return
    libraryResults.value = res.library
    discoverResults.value = res.discover
    tmdbConfigured.value = res.tmdb_configured
    tmdbError.value = res.tmdb_error
    activeIndex.value = -1
  } catch (err) {
    if (controller.signal.aborted || (err instanceof DOMException && err.name === 'AbortError')) {
      return
    }
    error.value = formatApiError(err, 'globalSearch.searchFailed')
  } finally {
    if (!controller.signal.aborted && trimmedQuery.value === q) {
      loading.value = false
    }
  }
}

function scheduleSearch() {
  if (debounceTimer) clearTimeout(debounceTimer)
  const q = trimmedQuery.value
  if (q.length < 2) {
    abortController?.abort()
    loading.value = false
    error.value = null
    tmdbError.value = null
    libraryResults.value = []
    discoverResults.value = []
    activeIndex.value = -1
    return
  }
  loading.value = true
  debounceTimer = setTimeout(() => {
    runSearch(q)
  }, 220)
}

function closeDropdown() {
  isOpen.value = false
  activeIndex.value = -1
}

function clearSearch() {
  query.value = ''
  libraryResults.value = []
  discoverResults.value = []
  error.value = null
  tmdbError.value = null
  activeIndex.value = -1
  inputRef.value?.focus()
}

function goToMedia(id: string) {
  closeDropdown()
  router.push(`/media/${id}`)
}

function goToSearchPage(addTarget?: DiscoverSearchItem) {
  const q = trimmedQuery.value
  if (!q) return
  closeDropdown()
  const nextQuery: Record<string, string> = { q }
  if (addTarget) {
    nextQuery.add = `${addTarget.media_type}:${addTarget.tmdb_id}`
  }
  router.push({ name: 'search', query: nextQuery })
}

function activateItem(entry: FlatItem) {
  if (entry.kind === 'library') {
    goToMedia(entry.item.id)
  } else if (entry.kind === 'discover') {
    if (entry.item.library_item_id) {
      goToMedia(entry.item.library_item_id)
    } else {
      goToSearchPage(entry.item)
    }
  } else {
    goToSearchPage()
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    closeDropdown()
    inputRef.value?.blur()
    return
  }

  if (e.key === 'ArrowDown') {
    if (!showDropdown.value || flatItems.value.length === 0) return
    e.preventDefault()
    activeIndex.value = (activeIndex.value + 1) % flatItems.value.length
    return
  }

  if (e.key === 'ArrowUp') {
    if (!showDropdown.value || flatItems.value.length === 0) return
    e.preventDefault()
    activeIndex.value =
      activeIndex.value <= 0 ? flatItems.value.length - 1 : activeIndex.value - 1
    return
  }

  if (e.key === 'Enter') {
    e.preventDefault()
    if (showDropdown.value && activeIndex.value >= 0 && flatItems.value[activeIndex.value]) {
      activateItem(flatItems.value[activeIndex.value])
    } else if (trimmedQuery.value.length > 0) {
      goToSearchPage()
    }
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault()
    inputRef.value?.focus()
    inputRef.value?.select()
    isOpen.value = true
    return
  }

  if (
    e.key === '/' &&
    !e.metaKey &&
    !e.ctrlKey &&
    !e.altKey &&
    document.activeElement !== inputRef.value
  ) {
    const tag = (document.activeElement as HTMLElement | null)?.tagName
    const editable = (document.activeElement as HTMLElement | null)?.isContentEditable
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || editable) return
    e.preventDefault()
    inputRef.value?.focus()
    isOpen.value = true
  }
}

function onClickOutside(e: MouseEvent) {
  if (containerRef.value && !containerRef.value.contains(e.target as Node)) {
    closeDropdown()
  }
}

watch(query, scheduleSearch)

// Keep top bar synced when navigating to /search?q=...
watch(
  () => [route.name, route.query.q],
  ([name, q]) => {
    if (name === 'search' && typeof q === 'string' && q !== query.value) {
      query.value = q
    }
  },
  { immediate: true },
)

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown)
  document.addEventListener('mousedown', onClickOutside)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
  document.removeEventListener('mousedown', onClickOutside)
  if (debounceTimer) clearTimeout(debounceTimer)
  abortController?.abort()
})
</script>

<template>
  <div ref="containerRef" class="relative w-full max-w-md">
    <div class="relative flex items-center">
      <LoaderCircle
        v-if="loading && showDropdown"
        class="pointer-events-none absolute left-3 size-4 animate-spin text-muted-foreground"
      />
      <Search
        v-else
        class="pointer-events-none absolute left-3 size-4 text-muted-foreground"
      />

      <input
        ref="inputRef"
        v-model="query"
        type="search"
        role="combobox"
        :aria-label="t('globalSearch.inputAria')"
        :aria-expanded="showDropdown"
        aria-autocomplete="list"
        :placeholder="t('globalSearch.inputPlaceholder')"
        class="h-10 sm:h-9 w-full rounded-md border border-input bg-background/80 pl-9 pr-14 text-base sm:text-sm text-foreground shadow-xs transition-colors placeholder:text-muted-foreground focus-visible:border-ring focus-visible:bg-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40 [&::-webkit-search-cancel-button]:hidden"
        @focus="isOpen = true"
        @keydown="onKeydown"
      />

      <button
        v-if="query.length > 0"
        type="button"
        :aria-label="t('globalSearch.clearSearchAria')"
        class="absolute right-1.5 flex size-8 sm:size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
        @click="clearSearch"
      >
        <X class="size-3.5" />
      </button>
      <kbd
        v-else
        class="pointer-events-none absolute right-2.5 hidden select-none items-center gap-0.5 rounded border bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground sm:inline-flex"
      >
        Ctrl K
      </kbd>
    </div>

    <!-- Live Results Popover -->
    <div
      v-if="showDropdown"
      role="listbox"
      class="fixed inset-x-3 top-14 z-50 max-h-[75dvh] overflow-y-auto rounded-lg border bg-popover text-popover-foreground shadow-xl sm:absolute sm:inset-x-0 sm:top-[calc(100%+0.5rem)]"
    >
      <div v-if="error" class="p-3 text-xs text-destructive">
        {{ error }}
      </div>

      <template v-else>
        <!-- Library Matches -->
        <div v-if="visibleLibrary.length > 0" class="p-1.5">
          <div class="px-2.5 py-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            {{ t('globalSearch.inYourLibrary') }}
          </div>
          <button
            v-for="(item, idx) in visibleLibrary"
            :key="item.id"
            type="button"
            role="option"
            :aria-selected="activeIndex === idx"
            class="flex w-full items-center gap-3 rounded-md px-2.5 py-2 text-left transition-colors cursor-pointer"
            :class="
              activeIndex === idx
                ? 'bg-accent text-accent-foreground'
                : 'hover:bg-accent/60'
            "
            @mouseenter="activeIndex = idx"
            @click="goToMedia(item.id)"
          >
            <div class="flex h-11 w-8 shrink-0 items-center justify-center overflow-hidden rounded bg-muted">
              <img
                v-if="item.poster_url"
                :src="item.poster_url"
                :alt="item.title"
                class="h-full w-full object-cover"
              />
              <component
                :is="iconForMediaType(item.media_type)"
                v-else
                class="size-4 text-muted-foreground"
              />
            </div>

            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-sm font-medium">{{ item.title }}</span>
                <span v-if="item.year" class="shrink-0 text-xs text-muted-foreground">
                  ({{ item.year }})
                </span>
              </div>
              <div class="mt-0.5 flex flex-wrap items-center gap-1">
                <Badge variant="outline" class="px-1.5 py-0 text-[10px]">
                  {{ translateMediaType(item.media_type) }}
                </Badge>
                <Badge
                  v-for="v in item.versions.slice(0, 3)"
                  :key="v.id"
                  variant="secondary"
                  class="px-1.5 py-0 text-[10px]"
                >
                  {{ v.label }}
                </Badge>
              </div>
            </div>
          </button>
        </div>

        <!-- Divider if both sections have items -->
        <div
          v-if="visibleLibrary.length > 0 && visibleDiscover.length > 0"
          class="border-t"
        />

        <!-- Discover (TMDB) Matches -->
        <div v-if="visibleDiscover.length > 0" class="p-1.5">
          <div class="px-2.5 py-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            {{ t('globalSearch.moviesAndTv') }}
          </div>
          <button
            v-for="(item, dIdx) in visibleDiscover"
            :key="`${item.media_type}-${item.tmdb_id}`"
            type="button"
            role="option"
            :aria-selected="activeIndex === visibleLibrary.length + dIdx"
            class="flex w-full items-center gap-3 rounded-md px-2.5 py-2 text-left transition-colors cursor-pointer"
            :class="
              activeIndex === visibleLibrary.length + dIdx
                ? 'bg-accent text-accent-foreground'
                : 'hover:bg-accent/60'
            "
            @mouseenter="activeIndex = visibleLibrary.length + dIdx"
            @click="
              item.library_item_id
                ? goToMedia(item.library_item_id)
                : goToSearchPage(item)
            "
          >
            <div class="flex h-11 w-8 shrink-0 items-center justify-center overflow-hidden rounded bg-muted">
              <img
                v-if="item.poster_url"
                :src="item.poster_url"
                :alt="item.title"
                class="h-full w-full object-cover"
              />
              <component
                :is="iconForMediaType(item.media_type)"
                v-else
                class="size-4 text-muted-foreground"
              />
            </div>

            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-sm font-medium">{{ item.title }}</span>
                <span v-if="item.year" class="shrink-0 text-xs text-muted-foreground">
                  ({{ item.year }})
                </span>
              </div>
              <div class="mt-0.5 flex items-center gap-1.5 text-xs text-muted-foreground">
                <Badge variant="outline" class="px-1.5 py-0 text-[10px]">
                  {{ translateMediaType(item.media_type) }}
                </Badge>
                <span
                  v-if="item.vote_average"
                  class="inline-flex items-center gap-0.5 text-[11px]"
                >
                  <Star class="size-3 fill-amber-400 text-amber-400" />
                  {{ item.vote_average.toFixed(1) }}
                </span>
                <span v-if="item.overview" class="truncate text-[11px]">
                  {{ item.overview }}
                </span>
              </div>
            </div>

            <div class="shrink-0">
              <Badge
                v-if="item.library_item_id"
                variant="secondary"
                class="gap-1 bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400"
              >
                <Check class="size-3" />
                {{ t('globalSearch.inLibrary') }}
              </Badge>
              <span
                v-else-if="canManageLibrary"
                class="inline-flex items-center gap-0.5 rounded-md border bg-background px-2 py-1 text-[11px] font-medium text-foreground"
              >
                <Plus class="size-3" />
                {{ t('globalSearch.add') }}
              </span>
            </div>
          </button>
        </div>

        <!-- Empty state -->
        <div
          v-if="!loading && !hasAnyResults"
          class="px-4 py-6 text-center text-sm text-muted-foreground"
        >
          {{ t('globalSearch.noResults', { query: trimmedQuery }) }}
        </div>

        <!-- TMDB not configured hint -->
        <div
          v-if="!loading && !tmdbConfigured"
          class="border-t bg-muted/30 px-3 py-2 text-xs text-muted-foreground"
        >
          {{ t('globalSearch.tmdbNotConfiguredPrefix') }}
          <RouterLink
            to="/settings/metadata"
            class="font-medium text-foreground underline underline-offset-2"
            @click="closeDropdown"
          >
            {{ t('globalSearch.tmdbNotConfiguredLink') }}
          </RouterLink>
          {{ t('globalSearch.tmdbNotConfiguredSuffix') }}
        </div>

        <!-- TMDB transient warning -->
        <div
          v-else-if="!loading && tmdbError"
          class="border-t bg-muted/30 px-3 py-2 text-xs text-amber-700 dark:text-amber-400"
        >
          {{ t('globalSearch.tmdbUnavailable', { error: tmdbError }) }}
        </div>

        <!-- Footer: View all results -->
        <div class="border-t p-1.5">
          <button
            type="button"
            role="option"
            :aria-selected="activeIndex === flatItems.length - 1"
            class="flex w-full items-center justify-between rounded-md px-2.5 py-2 text-xs font-medium transition-colors cursor-pointer"
            :class="
              activeIndex === flatItems.length - 1
                ? 'bg-accent text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/60 hover:text-foreground'
            "
            @mouseenter="activeIndex = flatItems.length - 1"
            @click="goToSearchPage()"
          >
            <span class="truncate">{{ t('globalSearch.viewAllResults', { query: trimmedQuery }) }}</span>
            <ArrowRight class="size-3.5 shrink-0" />
          </button>
        </div>
      </template>
    </div>
  </div>
</template>
