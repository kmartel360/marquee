<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { useI18n } from 'vue-i18n'
import {
  Compass,
  Film,
  LoaderCircle,
  RefreshCw,
  SlidersHorizontal,
  Sparkles,
  Tv,
  X,
} from 'lucide-vue-next'
import AddMediaModal, { type AddMediaCandidate } from '@/components/AddMediaModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch } from '@/lib/api'
import { posterThumbUrl } from '@/lib/format'
import type { SearchLibraryItem, SearchLibraryOption } from '@/lib/search'
import { useAuthStore } from '@/stores/auth'

type ShelfKey = 'foryou' | 'digital' | 'physical' | 'theaters' | 'upcoming' | 'tv'

interface DiscoverItem {
  tmdb_id: number
  media_type: string
  title: string
  year: number | null
  release_date: string | null
  overview: string | null
  poster_url: string | null
  backdrop_url: string | null
  vote_average: number | null
  in_library: boolean
  media_item_id: string | null
  has_file: boolean
  reason: string | null
}

interface DiscoverShelf {
  key: ShelfKey
  items: DiscoverItem[]
}

interface DiscoverShelvesResponse {
  tmdb_configured: boolean
  plex_synced: boolean
  shelves: DiscoverShelf[]
}

const SHELF_STORAGE_KEY = 'marquee.discover.shelves.v1'
const ALL_SHELVES: ShelfKey[] = ['foryou', 'digital', 'physical', 'theaters', 'upcoming', 'tv']

const { t } = useI18n()
const auth = useAuthStore()
const canManage = computed(() => auth.hasPermission('library.manage'))

const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const tmdbConfigured = ref(true)
const plexSynced = ref(false)
const shelvesData = ref<Record<string, DiscoverItem[]>>({})
const libraries = ref<SearchLibraryOption[]>([])

const enabledShelves = ref<ShelfKey[]>(loadSavedShelves())
const showCustomize = ref(false)
const hideOwned = ref(false)
const filterQuery = ref('')

const showAddModal = ref(false)
const addTarget = ref<AddMediaCandidate | null>(null)

function loadSavedShelves(): ShelfKey[] {
  try {
    const raw = localStorage.getItem(SHELF_STORAGE_KEY)
    if (!raw) return ['foryou', 'digital', 'physical', 'theaters', 'tv']
    const parsed = JSON.parse(raw)
    if (Array.isArray(parsed)) {
      const valid = parsed.filter((k): k is ShelfKey => ALL_SHELVES.includes(k))
      if (valid.length > 0) return valid
    }
  } catch {
    // ignore
  }
  return ['foryou', 'digital', 'physical', 'theaters', 'tv']
}

function saveShelves() {
  try {
    localStorage.setItem(SHELF_STORAGE_KEY, JSON.stringify(enabledShelves.value))
  } catch {
    // ignore
  }
}

function toggleShelf(key: ShelfKey) {
  if (enabledShelves.value.includes(key)) {
    if (enabledShelves.value.length <= 1) return
    enabledShelves.value = enabledShelves.value.filter((k) => k !== key)
  } else {
    enabledShelves.value = ALL_SHELVES.filter(
      (k) => k === key || enabledShelves.value.includes(k),
    )
    if (!shelvesData.value[key]) {
      void loadDiscover()
    }
  }
  saveShelves()
}

function visibleItemsFor(key: ShelfKey): DiscoverItem[] {
  const list = shelvesData.value[key] ?? []
  const q = filterQuery.value.trim().toLowerCase()
  return list.filter((item) => {
    if (hideOwned.value && item.has_file) return false
    if (q && !item.title.toLowerCase().includes(q)) return false
    return true
  })
}

async function loadDiscover() {
  loading.value = true
  error.value = null
  try {
    const keys = enabledShelves.value.join(',')
    const [res, libs] = await Promise.all([
      apiFetch<DiscoverShelvesResponse>(`/api/v1/discover/shelves?shelves=${encodeURIComponent(keys)}&limit=14`),
      libraries.value.length === 0
        ? apiFetch<SearchLibraryOption[]>('/api/v1/libraries').catch(() => [])
        : Promise.resolve(libraries.value),
    ])
    tmdbConfigured.value = res.tmdb_configured
    plexSynced.value = res.plex_synced
    const nextMap: Record<string, DiscoverItem[]> = { ...shelvesData.value }
    for (const s of res.shelves) {
      nextMap[s.key] = s.items
    }
    shelvesData.value = nextMap
    libraries.value = libs
  } catch (err) {
    error.value =
      err instanceof ApiError
        ? formatApiError(err, 'discover.loadFailed')
        : t('discover.loadFailed')
  } finally {
    loading.value = false
  }
}

function openAddModal(item: DiscoverItem) {
  addTarget.value = {
    tmdb_id: item.tmdb_id,
    media_type: item.media_type === 'movies' ? 'movies' : 'tv',
    title: item.title,
    year: item.year,
    poster_url: item.poster_url,
    overview: item.overview,
  }
  showAddModal.value = true
}

async function onMediaAdded(created: SearchLibraryItem) {
  showAddModal.value = false
  addTarget.value = null
  notice.value = t('library.addedNotice', { title: created.title })
  await loadDiscover()
}

onMounted(() => {
  void loadDiscover()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Page Header -->
    <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
      <div class="min-w-0">
        <div class="flex flex-wrap items-center gap-2">
          <h1 class="text-xl font-semibold tracking-tight">{{ t('discover.title') }}</h1>
          <Badge
            v-if="plexSynced"
            variant="outline"
            class="border-amber-500/40 bg-amber-500/10 text-[11px] text-amber-700 dark:text-amber-300"
          >
            {{ t('discover.plexSynced') }}
          </Badge>
        </div>
        <p class="mt-0.5 text-sm text-muted-foreground">
          {{ t('discover.subtitle') }}
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <Button
          size="sm"
          :variant="showCustomize ? 'default' : 'outline'"
          class="h-10 sm:h-8"
          @click="showCustomize = !showCustomize"
        >
          <SlidersHorizontal class="mr-1.5 size-3.5" />
          {{ t('discover.customizeShelves') }}
        </Button>
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8"
          :disabled="loading"
          @click="loadDiscover"
        >
          <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': loading }" />
          {{ t('common.refresh') }}
        </Button>
      </div>
    </div>

    <!-- Shelf Customizer Drawer -->
    <Card v-if="showCustomize" class="border-primary/40 bg-card/80">
      <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
        <div>
          <CardTitle class="text-sm">{{ t('discover.customizeHeading') }}</CardTitle>
          <CardDescription class="text-xs">{{ t('discover.customizeDesc') }}</CardDescription>
        </div>
        <Button size="sm" variant="ghost" class="h-10 sm:h-8 self-end sm:self-auto" @click="showCustomize = false">
          {{ t('common.close') }}
        </Button>
      </CardHeader>
      <CardContent>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
          <label
            v-for="key in ALL_SHELVES"
            :key="key"
            class="flex min-h-11 cursor-pointer items-start gap-2.5 rounded-md border p-2.5 text-xs transition-colors"
            :class="enabledShelves.includes(key) ? 'border-primary/60 bg-accent/50' : 'bg-background/40 hover:bg-accent/30'"
          >
            <input
              type="checkbox"
              :checked="enabledShelves.includes(key)"
              class="mt-0.5 size-4 shrink-0 accent-primary"
              @change="toggleShelf(key)"
            />
            <div class="min-w-0">
              <p class="font-medium">{{ t(`discover.shelves.${key}.title`) }}</p>
              <p class="text-[11px] text-muted-foreground">{{ t(`discover.shelves.${key}.desc`) }}</p>
            </div>
          </label>
        </div>
      </CardContent>
    </Card>

    <!-- Filter Bar -->
    <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
      <Input
        v-model="filterQuery"
        type="search"
        :placeholder="t('discover.filterPlaceholder')"
        class="h-10 max-w-sm text-base sm:h-8 sm:text-sm"
      />
      <label class="inline-flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-2 text-xs text-muted-foreground">
        <input v-model="hideOwned" type="checkbox" class="size-4 accent-primary" />
        <span>{{ t('discover.hideOwned') }}</span>
      </label>
    </div>

    <!-- Error / Notice -->
    <div
      v-if="error"
      role="alert"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="flex items-center justify-between gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      <span class="min-w-0 break-words">{{ notice }}</span>
      <button
        type="button"
        class="shrink-0 rounded p-1 hover:bg-emerald-500/20"
        :aria-label="t('common.dismiss')"
        @click="notice = null"
      >
        <X class="size-4" />
      </button>
    </div>

    <!-- TMDB Not Configured -->
    <Card v-if="!loading && !tmdbConfigured">
      <CardContent class="flex flex-col items-center justify-center gap-2 py-12 text-center">
        <Compass class="size-8 text-muted-foreground" />
        <p class="text-sm font-medium">{{ t('discover.tmdbRequired') }}</p>
        <Button size="sm" variant="outline" class="mt-1 h-10 sm:h-8" as-child>
          <RouterLink to="/settings/metadata">{{ t('discover.configureTmdb') }}</RouterLink>
        </Button>
      </CardContent>
    </Card>

    <!-- Loading -->
    <div v-else-if="loading && Object.keys(shelvesData).length === 0" class="flex items-center justify-center py-12 text-sm text-muted-foreground">
      <LoaderCircle class="mr-2 size-4 animate-spin" />
      {{ t('common.loading') }}
    </div>

    <!-- Shelves -->
    <div v-else class="space-y-6">
      <Card v-for="key in enabledShelves" :key="key">
        <CardHeader class="flex flex-col gap-1 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
          <div class="min-w-0">
            <CardTitle class="flex items-center gap-1.5 text-sm">
              <Sparkles v-if="key === 'foryou'" class="size-4 text-amber-500" />
              {{ t(`discover.shelves.${key}.title`) }}
            </CardTitle>
            <CardDescription class="text-xs">
              {{ t(`discover.shelves.${key}.desc`) }}
            </CardDescription>
          </div>
          <span class="shrink-0 text-xs tabular-nums text-muted-foreground">
            {{ visibleItemsFor(key).length }}
          </span>
        </CardHeader>
        <CardContent>
          <div v-if="visibleItemsFor(key).length === 0" class="py-6 text-center text-xs text-muted-foreground">
            {{ t('discover.emptyShelf') }}
          </div>
          <div v-else class="grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6 xl:grid-cols-7">
            <div
              v-for="item in visibleItemsFor(key)"
              :key="`${key}:${item.media_type}:${item.tmdb_id}`"
              class="group overflow-hidden rounded-lg border bg-background transition-colors hover:border-primary/60"
            >
              <component
                :is="item.in_library && item.media_item_id ? RouterLink : 'button'"
                :to="item.in_library && item.media_item_id ? `/media/${item.media_item_id}` : undefined"
                :type="item.in_library && item.media_item_id ? undefined : 'button'"
                class="block w-full text-left cursor-pointer"
                @click="!item.in_library && canManage ? openAddModal(item) : undefined"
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
                  <div v-else class="flex h-full flex-col items-center justify-center gap-1.5 p-2 text-center text-[11px] text-muted-foreground">
                    <Film v-if="item.media_type === 'movies'" class="size-5 opacity-50" />
                    <Tv v-else class="size-5 opacity-50" />
                    <span class="line-clamp-2">{{ item.title }}</span>
                  </div>

                  <div class="absolute left-1.5 top-1.5">
                    <Badge
                      v-if="item.has_file"
                      class="bg-emerald-600/90 px-1.5 py-0 text-[10px] text-white"
                    >
                      {{ t('discover.statusOnDisk') }}
                    </Badge>
                    <Badge
                      v-else-if="item.in_library"
                      class="bg-amber-500/90 px-1.5 py-0 text-[10px] text-amber-950"
                    >
                      {{ t('discover.statusWanted') }}
                    </Badge>
                    <Badge
                      v-else-if="canManage"
                      class="bg-primary/90 px-1.5 py-0 text-[10px] text-primary-foreground"
                    >
                      {{ t('discover.statusAdd') }}
                    </Badge>
                  </div>

                  <Badge
                    v-if="item.vote_average"
                    variant="secondary"
                    class="absolute right-1.5 top-1.5 bg-background/85 px-1.5 py-0 text-[10px] tabular-nums backdrop-blur-xs"
                  >
                    ★ {{ item.vote_average.toFixed(1) }}
                  </Badge>
                </div>

                <div class="p-2 space-y-1">
                  <p class="truncate text-xs font-medium" :title="item.title">{{ item.title }}</p>
                  <p class="truncate text-[11px] text-muted-foreground">
                    {{ item.year || '—' }}
                  </p>
                  <p
                    v-if="item.reason"
                    class="truncate rounded bg-purple-500/10 px-1.5 py-0.5 text-[10px] text-purple-700 dark:text-purple-300"
                    :title="item.reason"
                  >
                    {{ item.reason }}
                  </p>
                </div>
              </component>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>

    <AddMediaModal
      :open="showAddModal"
      :target="addTarget"
      :libraries="libraries"
      @close="showAddModal = false; addTarget = null"
      @added="onMediaAdded"
    />
  </div>
</template>
