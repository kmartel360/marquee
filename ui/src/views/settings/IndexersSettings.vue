<script setup lang="ts">
import {
  ArrowRight,
  Check,
  Download,
  Pencil,
  Plug,
  Plus,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import IndexerFormModal from '@/components/IndexerFormModal.vue'
import ReleaseProfileModal, { type ReleaseProfileItem } from '@/components/ReleaseProfileModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

interface IndexerItem {
  id: string
  name: string
  protocol: string
  base_url: string
  has_api_key: boolean
  categories: number[]
  enabled: boolean
  enable_rss?: boolean
  enable_interactive_search?: boolean
  enable_automatic_search?: boolean
  priority: number
  rate_limit_per_min: number
  minimum_seeders: number
  tags?: string[]
  download_client_id?: string | null
  api_path?: string
  additional_params?: string | null
  retention_days?: number | null
  allow_insecure_tls?: boolean
  prowlarr_synced?: boolean
  seed_ratio_limit: number | null
  seed_time_limit_mins: number | null
  season_pack_seed_time_mins: number | null
  freeleech_mode: string
  skip_stalled_strikes: boolean
  total_queries: number
  total_failures: number
  consecutive_failures: number
  avg_response_ms: number
  last_error: string | null
  backoff_until: string | null
  healthy: boolean
}

interface QualityProfileLite {
  id: string
  name: string
}

interface DownloadClientLite {
  id: string
  name: string
  protocol: string
  enabled: boolean
}

interface ScoredRelease {
  release_token: string
  release: {
    indexer_name: string
    protocol: string
    title: string
    guid: string
    download_url: string
    size_bytes: number | null
    seeders: number | null
    peers: number | null
  }
  evaluation: {
    quality: string
    custom_format_score: number
    matched_formats: { id: string; name: string; score: number }[]
  } | null
  accepted: boolean
  rejection_reasons: string[]
}

interface SearchResponse {
  query_used: string
  profile_name: string | null
  indexer_statuses: {
    indexer_name: string
    protocol: string
    status: string
    results_count: number
    elapsed_ms: number
    error: string | null
  }[]
  releases: ScoredRelease[]
}

const indexers = ref<IndexerItem[]>([])
const sortedIndexers = computed(() =>
  [...indexers.value].sort((a, b) => a.priority - b.priority || a.name.localeCompare(b.name)),
)
const releaseProfiles = ref<ReleaseProfileItem[]>([])
const rpModalOpen = ref(false)
const editingReleaseProfile = ref<ReleaseProfileItem | null>(null)
const busyRpId = ref<string | null>(null)
const profiles = ref<QualityProfileLite[]>([])
const downloadClients = ref<DownloadClientLite[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

function isProwlarrSynced(idx: IndexerItem): boolean {
  return Boolean(
    idx.prowlarr_synced || (idx.tags ?? []).some((tag) => tag.toLowerCase() === 'prowlarr'),
  )
}

const prowlarrCount = computed(() => indexers.value.filter(isProwlarrSynced).length)
const nativeCount = computed(() => indexers.value.length - prowlarrCount.value)

// Add / Edit Indexer Modal State (shared IndexerFormModal)
const modalOpen = ref(false)
const editingIndexer = ref<IndexerItem | null>(null)
const busyIndexerId = ref<string | null>(null)
const deleteTarget = ref<IndexerItem | null>(null)
const deletingIndexer = ref(false)

// Interactive Search
const searchQuery = ref('')
const searchType = ref<'search' | 'movie' | 'tvsearch'>('movie')
const searchProfileId = ref('')
const searching = ref(false)
const grabbingToken = ref<string | null>(null)
const searchResult = ref<SearchResponse | null>(null)

async function load() {
  error.value = null
  try {
    const [idx, prof, clients, rps] = await Promise.all([
      apiFetch<IndexerItem[]>('/api/v1/indexers'),
      apiFetch<QualityProfileLite[]>('/api/v1/quality/profiles'),
      apiFetch<DownloadClientLite[]>('/api/v1/downloads/clients').catch(() => []),
      apiFetch<ReleaseProfileItem[]>('/api/v1/indexers/release-profiles').catch(() => []),
    ])
    indexers.value = idx
    profiles.value = prof
    downloadClients.value = Array.isArray(clients) ? clients : []
    releaseProfiles.value = Array.isArray(rps) ? rps : []
    if (!searchProfileId.value && prof.length > 0) {
      searchProfileId.value = prof[0].id
    }
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.loadFailed'))
  }
}

onMounted(load)

function openAddModal() {
  editingIndexer.value = null
  modalOpen.value = true
}

function openEditModal(idx: IndexerItem) {
  editingIndexer.value = idx
  modalOpen.value = true
}

function closeModal() {
  modalOpen.value = false
  editingIndexer.value = null
}

function openAddReleaseProfile() {
  editingReleaseProfile.value = null
  rpModalOpen.value = true
}

function openEditReleaseProfile(rp: ReleaseProfileItem) {
  editingReleaseProfile.value = rp
  rpModalOpen.value = true
}

function closeReleaseProfileModal() {
  rpModalOpen.value = false
  editingReleaseProfile.value = null
}

async function onReleaseProfileSaved() {
  closeReleaseProfileModal()
  await load()
  notice.value = t('settingsIndexers.rpSavedNotice')
}

async function toggleReleaseProfile(rp: ReleaseProfileItem) {
  busyRpId.value = rp.id
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/release-profiles/${rp.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: rp.name,
        enabled: !rp.enabled,
        required: rp.required,
        ignored: rp.ignored,
        indexer_id: rp.indexer_id,
        tags: rp.tags,
      }),
    })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.rpUpdateFailed'))
  } finally {
    busyRpId.value = null
  }
}

async function deleteReleaseProfile(rp: ReleaseProfileItem) {
  busyRpId.value = rp.id
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/release-profiles/${rp.id}`, { method: 'DELETE' })
    await load()
    notice.value = t('settingsIndexers.rpDeletedNotice', { name: rp.name })
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.rpDeleteFailed'))
  } finally {
    busyRpId.value = null
  }
}

function indexerNameById(id: string | null): string {
  if (!id) return t('settingsIndexers.rpAnyIndexer')
  return indexers.value.find((i) => i.id === id)?.name ?? t('settingsIndexers.rpUnknownIndexer')
}

async function onIndexerModalSaved(msg: string) {
  notice.value = msg
  await load()
}

async function testExisting(id: string) {
  if (busyIndexerId.value) return
  busyIndexerId.value = id
  error.value = null
  notice.value = null
  try {
    const caps = await apiFetch<{ categories: { id: number; name: string }[] }>(
      '/api/v1/indexers/test',
      {
        method: 'POST',
        body: JSON.stringify({ id }),
      },
    )
    notice.value = t('settingsIndexers.testPassed', { count: caps.categories.length })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.testFailed'))
  } finally {
    busyIndexerId.value = null
  }
}

async function toggleIndexerEnabled(idx: IndexerItem) {
  if (busyIndexerId.value) return
  busyIndexerId.value = idx.id
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/${idx.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: idx.name,
        protocol: idx.protocol,
        base_url: idx.base_url,
        categories: idx.categories,
        enabled: !idx.enabled,
        enable_rss: idx.enable_rss ?? true,
        enable_interactive_search: idx.enable_interactive_search ?? true,
        enable_automatic_search: idx.enable_automatic_search ?? true,
        priority: idx.priority,
        rate_limit_per_min: idx.rate_limit_per_min,
        minimum_seeders: idx.minimum_seeders,
        tags: idx.tags ?? [],
        download_client_id: idx.download_client_id ?? null,
        api_path: idx.api_path ?? '/api',
        additional_params: idx.additional_params ?? null,
        retention_days: idx.retention_days ?? null,
        allow_insecure_tls: idx.allow_insecure_tls ?? false,
        seed_ratio_limit: idx.seed_ratio_limit,
        seed_time_limit_mins: idx.seed_time_limit_mins,
        season_pack_seed_time_mins: idx.season_pack_seed_time_mins,
        freeleech_mode: idx.freeleech_mode,
        skip_stalled_strikes: idx.skip_stalled_strikes,
      }),
    })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.updateFailed'))
  } finally {
    busyIndexerId.value = null
  }
}

async function resetHealth(id: string) {
  if (busyIndexerId.value) return
  busyIndexerId.value = id
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/${id}/reset-health`, { method: 'POST' })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.resetHealthFailed'))
  } finally {
    busyIndexerId.value = null
  }
}

function requestDeleteIndexer(idx: IndexerItem) {
  deleteTarget.value = idx
}

async function confirmDeleteIndexer() {
  if (!deleteTarget.value || deletingIndexer.value) return
  deletingIndexer.value = true
  error.value = null
  const target = deleteTarget.value
  try {
    await apiFetch(`/api/v1/indexers/${target.id}`, { method: 'DELETE' })
    deleteTarget.value = null
    notice.value = t('settingsIndexers.deletedNotice', { name: target.name })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.deleteFailed'))
  } finally {
    deletingIndexer.value = false
  }
}

async function runSearch() {
  if (!searchQuery.value.trim()) return
  searching.value = true
  error.value = null
  searchResult.value = null
  try {
    searchResult.value = await apiFetch<SearchResponse>('/api/v1/indexers/search', {
      method: 'POST',
      body: JSON.stringify({
        query: searchQuery.value.trim(),
        search_type: searchType.value,
        quality_profile_id: searchProfileId.value || null,
      }),
    })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.searchFailed'))
  } finally {
    searching.value = false
  }
}

function formatSize(bytes: number | null): string {
  if (!bytes || bytes <= 0) return '—'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  return `${(bytes / (1024 * 1024)).toFixed(0)} MB`
}

async function grabRelease(row: ScoredRelease) {
  if (grabbingToken.value) return
  grabbingToken.value = row.release_token
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ client_name: string; category: string }>('/api/v1/downloads/grab', {
      method: 'POST',
      body: JSON.stringify({
        release_token: row.release_token,
        protocol: row.release.protocol,
        download_url: row.release.download_url,
        title: row.release.title,
        indexer_name: row.release.indexer_name,
        quality: row.evaluation?.quality ?? null,
        custom_format_score: row.evaluation?.custom_format_score ?? null,
        size_bytes: row.release.size_bytes,
        media_type: searchType.value === 'tvsearch' ? 'tv' : 'movies',
      }),
    })
    notice.value = t('settingsIndexers.grabSentNotice', {
      client: res.client_name,
      category: res.category,
    })
  } catch (err) {
    error.value = formatApiError(err, t('settingsIndexers.grabFailed'))
  } finally {
    grabbingToken.value = null
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div class="min-w-0">
        <p class="text-sm text-muted-foreground">
          {{ t('settingsIndexers.headerDesc') }}
        </p>
      </div>
      <Button size="sm" class="h-10 sm:h-8 shrink-0 self-start sm:self-auto" @click="openAddModal">
        <Plus class="mr-1.5 size-4" />
        {{ t('settingsIndexers.addIndexer') }}
      </Button>
    </div>

    <div
      v-if="error"
      role="alert"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive wrap-anywhere"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400 wrap-anywhere"
    >
      {{ notice }}
    </div>

    <!-- Prowlarr Shortcut Banner -->
    <div class="flex flex-col gap-3 rounded-md border bg-muted/20 px-4 py-3 text-sm sm:flex-row sm:items-center sm:justify-between">
      <div class="flex min-w-0 flex-1 items-start gap-2.5 sm:items-center">
        <Plug class="mt-0.5 size-4 shrink-0 text-muted-foreground sm:mt-0" />
        <p v-if="prowlarrCount > 0" class="min-w-0 text-xs text-muted-foreground">
          {{ t('settingsIndexers.prowlarrSyncedCount', { count: prowlarrCount }) }}
          <span class="font-medium text-foreground">Prowlarr</span>
          <template v-if="nativeCount > 0">
            · {{ t('settingsIndexers.nativeToMarquee', { count: nativeCount }) }}
          </template>{{ t('settingsIndexers.prowlarrManageHintPrefix') }}
          <span class="font-medium text-foreground">{{ t('settingsIndexers.integrationsLabel') }}</span>.
        </p>
        <p v-else class="min-w-0 text-xs text-muted-foreground">
          {{ t('settingsIndexers.prowlarrEmptyPrefix') }} <span class="font-medium text-foreground">Prowlarr</span>{{ t('settingsIndexers.prowlarrEmptyMiddle') }}
          <span class="font-medium text-foreground">{{ t('settingsIndexers.integrationsLabel') }}</span>.
        </p>
      </div>
      <Button as-child size="sm" variant="outline" class="h-10 sm:h-8 shrink-0 self-start sm:self-auto">
        <RouterLink to="/settings/integrations">
          {{ prowlarrCount > 0 ? t('settingsIndexers.manageProwlarrSync') : t('settingsIndexers.openProwlarrSync') }}
          <ArrowRight class="size-3.5" />
        </RouterLink>
      </Button>
    </div>

    <!-- Configured Indexers List -->
    <div v-if="indexers.length === 0" class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
      {{ t('settingsIndexers.emptyState') }}
    </div>

    <div v-else class="space-y-3">
      <Card v-for="idx in sortedIndexers" :key="idx.id">
        <CardContent class="flex flex-col gap-3 py-4 lg:flex-row lg:items-center lg:justify-between">
          <div class="min-w-0 flex-1 space-y-1.5">
            <div class="font-medium leading-snug text-foreground wrap-anywhere">
              {{ idx.name }}
            </div>
            <div class="flex flex-wrap items-center gap-1.5">
              <Badge variant="outline" class="uppercase text-[10px]">{{ idx.protocol }}</Badge>
              <Badge
                v-if="isProwlarrSynced(idx)"
                variant="outline"
                class="gap-1 border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-400"
              >
                <Plug class="size-2.5 shrink-0" />
                {{ t('settingsIndexers.prowlarrSyncedBadge') }}
              </Badge>
              <Badge
                v-else
                variant="outline"
                class="border-sky-500/30 bg-sky-500/10 text-[10px] text-sky-700 dark:text-sky-400"
              >
                {{ t('settingsIndexers.nativeBadge') }}
              </Badge>
              <Badge v-if="!idx.enabled" variant="secondary" class="text-[10px]">{{ t('settingsIndexers.disabledBadge') }}</Badge>
              <Badge :variant="idx.healthy ? 'secondary' : 'destructive'" class="text-[10px]">
                {{ idx.healthy ? t('settingsIndexers.healthyBadge') : t('settingsIndexers.backoffBadge') }}
              </Badge>
              <span class="text-xs tabular-nums text-muted-foreground">{{ t('settingsIndexers.priorityLabel', { priority: idx.priority }) }}</span>
            </div>
            <div class="font-mono text-xs text-muted-foreground break-all">{{ idx.base_url }}</div>
            <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs tabular-nums text-muted-foreground">
              <span>{{ t('settingsIndexers.statsLine', { queries: idx.total_queries, failures: idx.total_failures, avg: idx.avg_response_ms }) }}</span>
              <span v-if="idx.enable_rss === false" class="text-amber-700 dark:text-amber-400">{{ t('settingsIndexers.rssOff') }}</span>
              <span v-if="idx.enable_automatic_search === false" class="text-amber-700 dark:text-amber-400">{{ t('settingsIndexers.autoOff') }}</span>
              <span v-if="idx.enable_interactive_search === false" class="text-amber-700 dark:text-amber-400">{{ t('settingsIndexers.interactiveOff') }}</span>
              <span v-if="idx.seed_ratio_limit != null">{{ t('settingsIndexers.ratioStat', { ratio: idx.seed_ratio_limit }) }}</span>
              <span v-if="idx.seed_time_limit_mins != null">{{ t('settingsIndexers.seedStat', { mins: idx.seed_time_limit_mins }) }}</span>
              <span v-if="idx.season_pack_seed_time_mins != null">{{ t('settingsIndexers.packStat', { mins: idx.season_pack_seed_time_mins }) }}</span>
              <span v-if="idx.freeleech_mode && idx.freeleech_mode !== 'none'">{{ t('settingsIndexers.freeleechStat', { mode: idx.freeleech_mode }) }}</span>
              <span v-if="idx.skip_stalled_strikes">{{ t('settingsIndexers.stalledProtected') }}</span>
            </div>
            <div v-if="idx.last_error" class="text-xs wrap-anywhere text-destructive">
              {{ t('settingsIndexers.errorPrefix', { error: idx.last_error }) }}
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2 border-t border-border/60 pt-3 lg:shrink-0 lg:border-t-0 lg:pt-0">
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="busyIndexerId !== null"
              @click="openEditModal(idx)"
            >
              <Pencil class="mr-1 size-3.5" />
              {{ t('common.edit') }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="busyIndexerId !== null"
              @click="toggleIndexerEnabled(idx)"
            >
              {{ idx.enabled ? t('settingsIndexers.disable') : t('settingsIndexers.enable') }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="busyIndexerId !== null"
              @click="testExisting(idx.id)"
            >
              {{ busyIndexerId === idx.id ? t('settingsIndexers.working') : t('settingsIndexers.test') }}
            </Button>
            <Button
              v-if="!idx.healthy"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="busyIndexerId !== null"
              @click="resetHealth(idx.id)"
            >
              <RefreshCw class="mr-1 size-3.5" />
              {{ t('settingsIndexers.reset') }}
            </Button>
            <Button
              size="icon"
              variant="ghost"
              class="size-10 sm:size-8"
              :disabled="busyIndexerId !== null"
              :aria-label="t('settingsIndexers.deleteAria', { name: idx.name })"
              @click="requestDeleteIndexer(idx)"
            >
              <Trash2 class="size-4 text-muted-foreground" />
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- Release Profiles (Must Contain / Must Not Contain) -->
    <Card>
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <SlidersHorizontal class="size-4 shrink-0 text-primary" />
            {{ t('settingsIndexers.rpTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsIndexers.rpDesc') }}
          </CardDescription>
        </div>
        <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0 self-start sm:self-auto" @click="openAddReleaseProfile">
          <Plus class="mr-1.5 size-3.5" />
          {{ t('settingsIndexers.rpAdd') }}
        </Button>
      </CardHeader>
      <CardContent>
        <div
          v-if="releaseProfiles.length === 0"
          class="rounded-md border border-dashed p-5 text-center text-xs text-muted-foreground"
        >
          {{ t('settingsIndexers.rpEmpty') }}
        </div>
        <div v-else class="space-y-2.5">
          <div
            v-for="rp in releaseProfiles"
            :key="rp.id"
            class="flex flex-col gap-3 rounded-lg border p-3.5 lg:flex-row lg:items-center lg:justify-between"
          >
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="font-medium text-sm text-foreground wrap-anywhere">{{ rp.name }}</span>
                <Badge v-if="!rp.enabled" variant="secondary" class="text-[10px]">{{ t('settingsIndexers.disabledBadge') }}</Badge>
                <Badge v-if="rp.indexer_id" variant="outline" class="text-[10px]">
                  {{ t('settingsIndexers.rpIndexerBadge', { name: indexerNameById(rp.indexer_id) }) }}
                </Badge>
                <Badge v-for="tag in rp.tags" :key="tag" variant="outline" class="text-[10px]">
                  #{{ tag }}
                </Badge>
              </div>
              <div class="flex flex-wrap gap-1.5 text-xs">
                <span
                  v-for="term in rp.required"
                  :key="`req-${term}`"
                  class="rounded bg-emerald-500/10 px-1.5 py-0.5 font-mono text-[11px] text-emerald-700 dark:text-emerald-400"
                >
                  + {{ term }}
                </span>
                <span
                  v-for="term in rp.ignored"
                  :key="`ign-${term}`"
                  class="rounded bg-destructive/10 px-1.5 py-0.5 font-mono text-[11px] text-destructive"
                >
                  − {{ term }}
                </span>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-2 border-t border-border/60 pt-2.5 lg:shrink-0 lg:border-t-0 lg:pt-0">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="busyRpId !== null"
                @click="openEditReleaseProfile(rp)"
              >
                <Pencil class="mr-1 size-3.5" />
                {{ t('common.edit') }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="busyRpId !== null"
                @click="toggleReleaseProfile(rp)"
              >
                {{ rp.enabled ? t('settingsIndexers.disable') : t('settingsIndexers.enable') }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8"
                :disabled="busyRpId !== null"
                :aria-label="t('settingsIndexers.rpDeleteAria', { name: rp.name })"
                @click="deleteReleaseProfile(rp)"
              >
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Interactive Search Workbench -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">{{ t('settingsIndexers.interactiveTitle') }}</CardTitle>
        <CardDescription>
          {{ t('settingsIndexers.interactiveDesc') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <Input
            v-model="searchQuery"
            :placeholder="t('settingsIndexers.searchPlaceholder')"
            class="text-base sm:text-sm sm:col-span-2"
            @keyup.enter="runSearch"
          />
          <select
            v-model="searchType"
            :aria-label="t('settingsIndexers.searchTypeAria')"
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-3 text-base sm:text-sm"
          >
            <option value="movie">{{ t('settingsIndexers.searchTypeMovies') }}</option>
            <option value="tvsearch">{{ t('settingsIndexers.searchTypeTv') }}</option>
            <option value="search">{{ t('settingsIndexers.searchTypeGeneral') }}</option>
          </select>
          <select
            v-model="searchProfileId"
            :aria-label="t('settingsIndexers.qualityProfileAria')"
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-3 text-base sm:text-sm"
          >
            <option value="">{{ t('settingsIndexers.noQualityProfile') }}</option>
            <option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option>
          </select>
        </div>

        <Button size="sm" class="min-h-10 sm:min-h-9" :disabled="searching || !searchQuery.trim()" @click="runSearch">
          <Search class="mr-1.5 size-4" />
          {{ searching ? t('settingsIndexers.searching') : t('settingsIndexers.searchAll') }}
        </Button>

        <div v-if="searchResult" class="space-y-3">
          <div class="flex flex-wrap gap-2 text-xs">
            <Badge
              v-for="st in searchResult.indexer_statuses"
              :key="st.indexer_name"
              :variant="st.status === 'ok' ? 'secondary' : 'destructive'"
              class="h-auto max-w-full whitespace-normal py-1 text-left wrap-anywhere tabular-nums"
            >
              {{
                st.status === 'ok'
                  ? t('settingsIndexers.statusOk', { name: st.indexer_name, count: st.results_count, ms: st.elapsed_ms })
                  : st.error
                    ? t('settingsIndexers.statusErrorWithMsg', { name: st.indexer_name, status: st.status, error: st.error })
                    : t('settingsIndexers.statusError', { name: st.indexer_name, status: st.status })
              }}
            </Badge>
          </div>

          <div v-if="searchResult.releases.length === 0" class="text-sm text-muted-foreground">
            {{ t('settingsIndexers.noReleases') }}
          </div>

          <template v-else>
            <!-- Mobile stacked release cards -->
            <div class="space-y-2 md:hidden">
              <div
                v-for="row in searchResult.releases"
                :key="row.release_token"
                class="rounded-md border p-3 space-y-2 text-xs"
              >
                <div class="flex items-start justify-between gap-2">
                  <div class="min-w-0 flex-1 font-mono leading-snug wrap-anywhere text-foreground">
                    {{ row.release.title }}
                  </div>
                  <Badge :variant="row.accepted ? 'default' : 'destructive'" class="shrink-0 gap-1 text-[10px]">
                    <Check v-if="row.accepted" class="size-3" />
                    <X v-else class="size-3" />
                    {{ row.accepted ? t('settingsIndexers.acceptedOk') : t('settingsIndexers.rejected') }}
                  </Badge>
                </div>
                <div v-if="row.rejection_reasons.length" class="text-[11px] wrap-anywhere text-destructive">
                  {{ row.rejection_reasons.join(' · ') }}
                </div>
                <div class="flex flex-wrap items-center gap-1.5 tabular-nums text-muted-foreground">
                  <Badge variant="outline" class="max-w-full truncate">{{ row.evaluation?.quality || '—' }}</Badge>
                  <span class="font-semibold text-foreground">
                    {{ t('settingsIndexers.cfShort') }}
                    {{
                      row.evaluation
                        ? row.evaluation.custom_format_score > 0
                          ? `+${row.evaluation.custom_format_score}`
                          : row.evaluation.custom_format_score
                        : '—'
                    }}
                  </span>
                  <span>· {{ formatSize(row.release.size_bytes) }}</span>
                  <span v-if="row.release.seeders != null">{{ t('settingsIndexers.seedersCount', { count: row.release.seeders }) }}</span>
                  <span class="min-w-0 wrap-anywhere">· {{ row.release.indexer_name }}</span>
                </div>
                <Button
                  size="sm"
                  :variant="row.accepted ? 'outline' : 'secondary'"
                  class="w-full min-h-10"
                  :disabled="grabbingToken !== null || !row.release.download_url"
                  @click="grabRelease(row)"
                >
                  <Download class="mr-1.5 size-3.5" />
                  {{
                    grabbingToken === row.release_token
                      ? t('settingsIndexers.grabbing')
                      : row.accepted
                        ? t('settingsIndexers.grab')
                        : t('settingsIndexers.override')
                  }}
                </Button>
              </div>
            </div>

            <!-- Desktop table -->
            <div class="hidden md:block overflow-x-auto rounded-md border">
              <table class="w-full text-left text-xs">
                <thead class="border-b bg-muted/40 text-muted-foreground">
                  <tr>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colStatus') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colRelease') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colQuality') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colCfScore') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colSize') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colSeeders') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colIndexer') }}</th>
                    <th class="px-3 py-2">{{ t('settingsIndexers.colGrab') }}</th>
                  </tr>
                </thead>
                <tbody class="divide-y">
                  <tr v-for="row in searchResult.releases" :key="row.release_token" class="hover:bg-muted/20">
                    <td class="px-3 py-2 whitespace-nowrap">
                      <Badge :variant="row.accepted ? 'default' : 'destructive'" class="gap-1 text-[10px]">
                        <Check v-if="row.accepted" class="size-3" />
                        <X v-else class="size-3" />
                        {{ row.accepted ? t('settingsIndexers.acceptedOk') : t('settingsIndexers.rejected') }}
                      </Badge>
                    </td>
                    <td class="px-3 py-2 max-w-md">
                      <div class="font-mono truncate" :title="row.release.title">{{ row.release.title }}</div>
                      <div v-if="row.rejection_reasons.length" class="text-[11px] wrap-anywhere text-destructive">
                        {{ row.rejection_reasons.join(' · ') }}
                      </div>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap">
                      <Badge variant="outline">{{ row.evaluation?.quality || '—' }}</Badge>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap font-semibold tabular-nums">
                      {{
                        row.evaluation
                          ? row.evaluation.custom_format_score > 0
                            ? `+${row.evaluation.custom_format_score}`
                            : row.evaluation.custom_format_score
                          : '—'
                      }}
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap tabular-nums">{{ formatSize(row.release.size_bytes) }}</td>
                    <td class="px-3 py-2 whitespace-nowrap tabular-nums">
                      {{ row.release.seeders ?? '—' }}
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap">{{ row.release.indexer_name }}</td>
                    <td class="px-3 py-2 whitespace-nowrap">
                      <Button
                        size="sm"
                        :variant="row.accepted ? 'outline' : 'secondary'"
                        :disabled="grabbingToken !== null || !row.release.download_url"
                        @click="grabRelease(row)"
                      >
                        <Download class="mr-1 size-3" />
                        {{
                          grabbingToken === row.release_token
                            ? t('settingsIndexers.grabbing')
                            : row.accepted
                              ? t('settingsIndexers.grab')
                              : t('settingsIndexers.override')
                        }}
                      </Button>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
          </template>
        </div>
      </CardContent>
    </Card>

    <!-- Add / Edit Indexer Modal (shared with Setup Wizard) -->
    <IndexerFormModal
      :open="modalOpen"
      :indexer="editingIndexer"
      :download-clients="downloadClients"
      @close="closeModal"
      @saved="onIndexerModalSaved"
    />

    <ReleaseProfileModal
      :open="rpModalOpen"
      :profile="editingReleaseProfile"
      :indexers="sortedIndexers"
      @close="closeReleaseProfileModal"
      @saved="onReleaseProfileSaved"
    />

    <!-- Delete Indexer Confirmation Modal -->
    <div
      v-if="deleteTarget"
      role="dialog"
      aria-modal="true"
      :aria-label="t('settingsIndexers.deleteDialogAria')"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden rounded-lg border bg-card p-5 shadow-lg space-y-4">
        <div class="min-w-0 space-y-1">
          <h3 class="text-base font-semibold">{{ t('settingsIndexers.deleteDialogTitle') }}</h3>
          <p class="text-sm text-muted-foreground wrap-anywhere">
            {{ t('settingsIndexers.deleteDialogPrefix') }} <span class="font-medium text-foreground">{{ deleteTarget.name }}</span>{{ t('settingsIndexers.deleteDialogSuffix') }}
          </p>
        </div>
        <div class="flex shrink-0 justify-end gap-2">
          <Button
            size="sm"
            variant="outline"
            class="h-10 sm:h-9"
            :disabled="deletingIndexer"
            @click="deleteTarget = null"
          >
            {{ t('common.cancel') }}
          </Button>
          <Button
            size="sm"
            variant="destructive"
            class="h-10 sm:h-9"
            :disabled="deletingIndexer"
            @click="confirmDeleteIndexer"
          >
            {{ deletingIndexer ? t('settingsIndexers.deleting') : t('settingsIndexers.deleteDialogTitle') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
