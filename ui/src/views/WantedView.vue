<script setup lang="ts">
import {
  ChevronLeft,
  ChevronRight,
  Film,
  LoaderCircle,
  RefreshCw,
  Search,
  Sparkles,
  Tv,
} from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import PageTabs from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { useShellStore } from '@/stores/shell'

const { t } = useI18n()

interface PaginationMeta {
  page: number
  page_size: number
  total: number
  total_pages: number
}

interface WantedMissingItem {
  kind: 'movie' | 'episode'
  media_item_id: string
  version_target_id: string
  library_id: string
  media_type: string
  title: string
  year: number | null
  tmdb_id: number | null
  episode_id: string | null
  season_number: number | null
  episode_number: number | null
  episode_title: string | null
  air_date: string | null
}

interface WantedCutoffItem {
  media_item_id: string
  version_target_id: string
  library_id: string
  media_type: string
  title: string
  year: number | null
  tmdb_id: number | null
  quality_profile_id: string | null
  quality_profile_name: string | null
  file_count: number
}

interface PaginatedResponse<T> {
  data?: T[]
  meta?: PaginationMeta
  items?: T[]
  pagination?: PaginationMeta
}

const shell = useShellStore()

const activeTab = ref<'missing' | 'cutoff'>('missing')
const mediaTypeFilter = ref<string>('')
const libraryFilter = ref<string>('')
const page = ref(1)
const pageSize = 25

const loading = ref(false)
const error = ref('')
const notice = ref('')

const missingItems = ref<WantedMissingItem[]>([])
const cutoffItems = ref<WantedCutoffItem[]>([])
const pagination = ref<PaginationMeta>({
  page: 1,
  page_size: pageSize,
  total: 0,
  total_pages: 1,
})

const selectedKeys = ref<Set<string>>(new Set())
const searchingKey = ref<string | null>(null)
const batchSearching = ref(false)
const batchProgress = ref('')

const tabs = computed(() => [
  { id: 'missing', label: t('wanted.tabMissing') },
  { id: 'cutoff', label: t('wanted.tabCutoff') },
])

function itemKey(item: WantedMissingItem | WantedCutoffItem): string {
  if ('episode_id' in item && item.episode_id) {
    return `${item.version_target_id}:${item.episode_id}`
  }
  return item.version_target_id
}

const currentKeys = computed(() =>
  activeTab.value === 'missing'
    ? missingItems.value.map(itemKey)
    : cutoffItems.value.map(itemKey),
)

const allSelected = computed(
  () => currentKeys.value.length > 0 && currentKeys.value.every((k) => selectedKeys.value.has(k)),
)

function toggleSelectAll() {
  if (allSelected.value) {
    selectedKeys.value = new Set()
  } else {
    selectedKeys.value = new Set(currentKeys.value)
  }
}

function toggleKey(key: string) {
  const next = new Set(selectedKeys.value)
  if (next.has(key)) next.delete(key)
  else next.add(key)
  selectedKeys.value = next
}

async function fetchWanted() {
  loading.value = true
  error.value = ''
  selectedKeys.value = new Set()
  try {
    const params = new URLSearchParams()
    params.set('page', String(page.value))
    params.set('page_size', String(pageSize))
    if (mediaTypeFilter.value) params.set('media_type', mediaTypeFilter.value)
    if (libraryFilter.value) params.set('library_id', libraryFilter.value)

    if (activeTab.value === 'missing') {
      const res = await apiFetch<PaginatedResponse<WantedMissingItem>>(
        `/api/v1/wanted/missing?${params.toString()}`,
      )
      missingItems.value = res.data ?? res.items ?? []
      pagination.value = res.meta ?? res.pagination ?? {
        page: page.value,
        page_size: pageSize,
        total: missingItems.value.length,
        total_pages: 1,
      }
    } else {
      const res = await apiFetch<PaginatedResponse<WantedCutoffItem>>(
        `/api/v1/wanted/cutoff?${params.toString()}`,
      )
      cutoffItems.value = res.data ?? res.items ?? []
      pagination.value = res.meta ?? res.pagination ?? {
        page: page.value,
        page_size: pageSize,
        total: cutoffItems.value.length,
        total_pages: 1,
      }
    }
  } catch (e) {
    error.value = formatApiError(e, t('wanted.loadFailed'))
  } finally {
    loading.value = false
  }
}

async function triggerAutoSearchForMissing(item: WantedMissingItem): Promise<boolean> {
  const payload: Record<string, unknown> = {
    media_item_id: item.media_item_id,
    version_target_id: item.version_target_id,
    search_type: item.media_type === 'movies' ? 'movie' : 'tvsearch',
  }
  if (item.episode_id) {
    payload.episode_ids = [item.episode_id]
    payload.season = item.season_number
    payload.episode = item.episode_number
  }
  const res = await apiFetch<{ grabbed?: boolean }>('/api/v1/indexers/auto-search', {
    method: 'POST',
    body: JSON.stringify(payload),
  })
  return Boolean(res?.grabbed)
}

async function triggerAutoSearchForCutoff(item: WantedCutoffItem): Promise<boolean> {
  const payload: Record<string, unknown> = {
    media_item_id: item.media_item_id,
    version_target_id: item.version_target_id,
    search_type: item.media_type === 'movies' ? 'movie' : 'tvsearch',
  }
  const res = await apiFetch<{ grabbed?: boolean }>('/api/v1/indexers/auto-search', {
    method: 'POST',
    body: JSON.stringify(payload),
  })
  return Boolean(res?.grabbed)
}

async function searchSingleMissing(item: WantedMissingItem) {
  const key = itemKey(item)
  searchingKey.value = key
  error.value = ''
  notice.value = ''
  try {
    const grabbed = await triggerAutoSearchForMissing(item)
    notice.value = grabbed
      ? t('wanted.grabbedRelease', { title: item.title })
      : t('wanted.noReleaseGrabbed', { title: item.title })
  } catch (e) {
    error.value = formatApiError(e, t('wanted.searchFailedFor', { title: item.title }))
  } finally {
    searchingKey.value = null
  }
}

async function searchSingleCutoff(item: WantedCutoffItem) {
  const key = itemKey(item)
  searchingKey.value = key
  error.value = ''
  notice.value = ''
  try {
    const grabbed = await triggerAutoSearchForCutoff(item)
    notice.value = grabbed
      ? t('wanted.grabbedUpgrade', { title: item.title })
      : t('wanted.noUpgradeGrabbed', { title: item.title })
  } catch (e) {
    error.value = formatApiError(e, t('wanted.upgradeSearchFailedFor', { title: item.title }))
  } finally {
    searchingKey.value = null
  }
}

async function searchSelected() {
  if (selectedKeys.value.size === 0 || batchSearching.value) return
  batchSearching.value = true
  error.value = ''
  notice.value = ''
  let grabbedCount = 0
  let doneCount = 0

  try {
    if (activeTab.value === 'missing') {
      const targets = missingItems.value.filter((i) => selectedKeys.value.has(itemKey(i)))
      for (const item of targets) {
        doneCount += 1
        batchProgress.value = t('wanted.batchProgress', { done: doneCount, total: targets.length })
        try {
          if (await triggerAutoSearchForMissing(item)) grabbedCount += 1
        } catch {
          // Continue remaining searches
        }
      }
      notice.value = t('wanted.batchMissingSummary', { total: targets.length, grabbed: grabbedCount })
    } else {
      const targets = cutoffItems.value.filter((i) => selectedKeys.value.has(itemKey(i)))
      for (const item of targets) {
        doneCount += 1
        batchProgress.value = t('wanted.batchProgress', { done: doneCount, total: targets.length })
        try {
          if (await triggerAutoSearchForCutoff(item)) grabbedCount += 1
        } catch {
          // Continue remaining searches
        }
      }
      notice.value = t('wanted.batchCutoffSummary', { total: targets.length, grabbed: grabbedCount })
    }
  } finally {
    batchSearching.value = false
    batchProgress.value = ''
  }
}

function formatEpCode(s: number | null, e: number | null): string {
  if (s === null || e === null) return ''
  return `S${String(s).padStart(2, '0')}E${String(e).padStart(2, '0')}`
}

watch([activeTab, mediaTypeFilter, libraryFilter], () => {
  page.value = 1
  void fetchWanted()
})

watch(page, () => {
  void fetchWanted()
})

onMounted(() => {
  void shell.refreshLibraries()
  void fetchWanted()
})
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
      <div class="min-w-0">
        <h1 class="text-xl font-semibold tracking-tight">{{ t('wanted.title') }}</h1>
        <p class="mt-0.5 text-sm text-muted-foreground">
          {{ t('wanted.subtitle') }}
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <Button
          size="sm"
          variant="default"
          class="h-10 sm:h-8 text-xs"
          :disabled="batchSearching || selectedKeys.size === 0"
          @click="searchSelected"
        >
          <LoaderCircle v-if="batchSearching" class="mr-1.5 size-3.5 animate-spin" />
          <Search v-else class="mr-1.5 size-3.5" />
          {{ batchProgress || t('wanted.searchSelected', { count: selectedKeys.size }) }}
        </Button>
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8 text-xs"
          :disabled="loading"
          @click="fetchWanted"
        >
          <RefreshCw class="mr-1.5 size-3.5" :class="loading ? 'animate-spin' : ''" />
          {{ t('common.refresh') }}
        </Button>
      </div>
    </div>

    <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('wanted.tabsAria')" />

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
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Filters & Select All -->
    <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
      <div class="flex flex-wrap items-center gap-2">
        <select
          v-model="mediaTypeFilter"
          :aria-label="t('wanted.filterMediaTypeAria')"
          class="h-10 rounded-md border border-input bg-background px-3 text-base sm:h-8 sm:text-xs"
        >
          <option value="">{{ t('wanted.allTypes') }}</option>
          <option value="movies">{{ t('common.movies') }}</option>
          <option value="tv">{{ t('common.tvShows') }}</option>
          <option value="anime">{{ t('common.anime') }}</option>
        </select>

        <select
          v-model="libraryFilter"
          :aria-label="t('wanted.filterLibraryAria')"
          class="h-10 rounded-md border border-input bg-background px-3 text-base sm:h-8 sm:text-xs"
        >
          <option value="">{{ t('wanted.allLibraries') }}</option>
          <option v-for="lib in shell.libraries" :key="lib.id" :value="lib.id">
            {{ lib.name }}
          </option>
        </select>
      </div>

      <div class="flex items-center justify-between gap-3 text-xs text-muted-foreground sm:justify-end">
        <label v-if="currentKeys.length > 0" class="flex items-center gap-2 cursor-pointer py-1">
          <input
            type="checkbox"
            :checked="allSelected"
            class="accent-primary"
            @change="toggleSelectAll"
          />
          <span>{{ t('wanted.selectPage', { count: currentKeys.length }) }}</span>
        </label>
        <span>{{ t('wanted.totalCount', { count: pagination.total }) }}</span>
      </div>
    </div>

    <!-- Loading / Empty -->
    <div v-if="loading && currentKeys.length === 0" class="flex items-center justify-center py-12 text-sm text-muted-foreground">
      <LoaderCircle class="mr-2 size-4 animate-spin" />
      {{ t('wanted.loading') }}
    </div>

    <Card v-else-if="currentKeys.length === 0">
      <CardContent class="py-10 text-center text-sm text-muted-foreground">
        {{ activeTab === 'missing' ? t('wanted.emptyMissing') : t('wanted.emptyCutoff') }}
      </CardContent>
    </Card>

    <!-- Missing List -->
    <div v-else-if="activeTab === 'missing'" class="space-y-2">
      <div
        v-for="item in missingItems"
        :key="itemKey(item)"
        class="flex flex-col gap-2 rounded-lg border bg-card p-3 sm:flex-row sm:items-center sm:justify-between"
      >
        <div class="flex min-w-0 items-start gap-3">
          <label class="flex items-center pt-0.5 cursor-pointer">
            <input
              type="checkbox"
              :checked="selectedKeys.has(itemKey(item))"
              class="accent-primary"
              @change="toggleKey(itemKey(item))"
            />
          </label>
          <div class="min-w-0 space-y-0.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <Film v-if="item.kind === 'movie'" class="size-3.5 shrink-0 text-muted-foreground" />
              <Tv v-else class="size-3.5 shrink-0 text-muted-foreground" />
              <RouterLink
                :to="`/media/${item.media_item_id}`"
                class="truncate text-sm font-medium hover:underline"
              >
                {{ item.title }}
              </RouterLink>
              <span v-if="item.year" class="text-xs text-muted-foreground">({{ item.year }})</span>
              <Badge v-if="item.kind === 'episode'" variant="secondary" class="font-mono text-[10px]">
                {{ formatEpCode(item.season_number, item.episode_number) }}
              </Badge>
            </div>
            <p class="truncate text-xs text-muted-foreground">
              <span v-if="item.episode_title">{{ item.episode_title }}</span>
              <span v-if="item.episode_title && item.air_date"> · </span>
              <span v-if="item.air_date">{{ t('wanted.airedDate', { date: item.air_date }) }}</span>
              <span v-if="item.kind === 'movie'">{{ t('wanted.missingMovieFile') }}</span>
            </p>
          </div>
        </div>
        <div class="flex items-center justify-end gap-2 shrink-0">
          <Button
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 text-xs"
            :disabled="batchSearching || searchingKey === itemKey(item)"
            @click="searchSingleMissing(item)"
          >
            <LoaderCircle v-if="searchingKey === itemKey(item)" class="mr-1.5 size-3.5 animate-spin" />
            <Search v-else class="mr-1.5 size-3.5" />
            {{ t('wanted.search') }}
          </Button>
        </div>
      </div>
    </div>

    <!-- Cutoff Unmet List -->
    <div v-else class="space-y-2">
      <div
        v-for="item in cutoffItems"
        :key="itemKey(item)"
        class="flex flex-col gap-2 rounded-lg border bg-card p-3 sm:flex-row sm:items-center sm:justify-between"
      >
        <div class="flex min-w-0 items-start gap-3">
          <label class="flex items-center pt-0.5 cursor-pointer">
            <input
              type="checkbox"
              :checked="selectedKeys.has(itemKey(item))"
              class="accent-primary"
              @change="toggleKey(itemKey(item))"
            />
          </label>
          <div class="min-w-0 space-y-0.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <Sparkles class="size-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
              <RouterLink
                :to="`/media/${item.media_item_id}`"
                class="truncate text-sm font-medium hover:underline"
              >
                {{ item.title }}
              </RouterLink>
              <span v-if="item.year" class="text-xs text-muted-foreground">({{ item.year }})</span>
              <Badge v-if="item.quality_profile_name" variant="outline" class="text-[10px]">
                {{ item.quality_profile_name }}
              </Badge>
            </div>
            <p class="text-xs text-muted-foreground">
              {{ t('wanted.cutoffFileCount', { count: item.file_count }) }}
            </p>
          </div>
        </div>
        <div class="flex items-center justify-end gap-2 shrink-0">
          <Button
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 text-xs"
            :disabled="batchSearching || searchingKey === itemKey(item)"
            @click="searchSingleCutoff(item)"
          >
            <LoaderCircle v-if="searchingKey === itemKey(item)" class="mr-1.5 size-3.5 animate-spin" />
            <Search v-else class="mr-1.5 size-3.5" />
            {{ t('wanted.searchUpgrade') }}
          </Button>
        </div>
      </div>
    </div>

    <!-- Pagination -->
    <div
      v-if="pagination.total_pages > 1"
      class="flex items-center justify-between border-t pt-3 text-xs text-muted-foreground"
    >
      <span>{{ t('wanted.pageOf', { page: pagination.page, total: pagination.total_pages }) }}</span>
      <div class="flex items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8 text-xs"
          :disabled="page <= 1 || loading"
          @click="page -= 1"
        >
          <ChevronLeft class="mr-1 size-3.5" />
          {{ t('wanted.prev') }}
        </Button>
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8 text-xs"
          :disabled="page >= pagination.total_pages || loading"
          @click="page += 1"
        >
          {{ t('wanted.next') }}
          <ChevronRight class="ml-1 size-3.5" />
        </Button>
      </div>
    </div>
  </div>
</template>
