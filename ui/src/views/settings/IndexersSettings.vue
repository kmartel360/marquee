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
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import IndexerFormModal from '@/components/IndexerFormModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'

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
  use_proxy?: boolean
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
const profiles = ref<QualityProfileLite[]>([])
const downloadClients = ref<DownloadClientLite[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

function isProwlarrSynced(idx: IndexerItem): boolean {
  return Boolean(
    idx.prowlarr_synced || (idx.tags ?? []).some((t) => t.toLowerCase() === 'prowlarr'),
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
    const [idx, prof, clients] = await Promise.all([
      apiFetch<IndexerItem[]>('/api/v1/indexers'),
      apiFetch<QualityProfileLite[]>('/api/v1/quality/profiles'),
      apiFetch<DownloadClientLite[]>('/api/v1/downloads/clients').catch(() => []),
    ])
    indexers.value = idx
    profiles.value = prof
    downloadClients.value = Array.isArray(clients) ? clients : []
    if (!searchProfileId.value && prof.length > 0) {
      searchProfileId.value = prof[0].id
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load indexers'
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
    notice.value = `Test passed (${caps.categories.length} categories reported).`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Indexer test failed'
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
        use_proxy: idx.use_proxy ?? false,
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update indexer'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to reset health'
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
    notice.value = `Deleted indexer "${target.name}".`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete indexer'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Search failed'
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
    notice.value = `Sent to ${res.client_name} (category: ${res.category}).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to grab release'
  } finally {
    grabbingToken.value = null
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <p class="text-sm text-muted-foreground">
          Connect Usenet (Newznab) and Torrent / Prowlarr / Jackett (Torznab) indexers directly with encrypted API keys, per-tracker seeding rules, and automatic health backoff.
        </p>
      </div>
      <Button size="sm" class="min-h-10 sm:min-h-9 shrink-0" @click="openAddModal">
        <Plus class="mr-1.5 size-4" />
        Add Indexer
      </Button>
    </div>

    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Prowlarr Shortcut Banner -->
    <div class="flex flex-wrap items-center justify-between gap-3 rounded-md border bg-muted/20 px-4 py-3 text-sm">
      <div class="flex min-w-0 items-center gap-2.5">
        <Plug class="size-4 shrink-0 text-muted-foreground" />
        <p v-if="prowlarrCount > 0" class="text-xs text-muted-foreground">
          <span class="font-medium text-foreground">{{ prowlarrCount }}</span>
          {{ prowlarrCount === 1 ? 'indexer' : 'indexers' }} synced via
          <span class="font-medium text-foreground">Prowlarr</span>
          <template v-if="nativeCount > 0">
            · <span class="font-medium text-foreground">{{ nativeCount }}</span> native to Marquee
          </template>
          . Manage or remove the Prowlarr integration under
          <span class="font-medium text-foreground">Integrations</span>.
        </p>
        <p v-else class="text-xs text-muted-foreground">
          Using <span class="font-medium text-foreground">Prowlarr</span>? Sync your indexers and download clients automatically under
          <span class="font-medium text-foreground">Integrations</span>.
        </p>
      </div>
      <Button as-child size="sm" variant="outline" class="shrink-0">
        <RouterLink to="/settings/integrations">
          {{ prowlarrCount > 0 ? 'Manage Prowlarr Sync' : 'Open Prowlarr Sync' }}
          <ArrowRight class="size-3.5" />
        </RouterLink>
      </Button>
    </div>

    <!-- Configured Indexers List -->
    <div v-if="indexers.length === 0" class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
      No indexers configured yet. Add a Newznab or Torznab indexer to start searching releases.
    </div>

    <div v-else class="space-y-3">
      <Card v-for="idx in indexers" :key="idx.id">
        <CardContent class="flex flex-wrap items-center justify-between gap-3 py-4">
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex flex-wrap items-center gap-2 font-medium">
              <span class="truncate">{{ idx.name }}</span>
              <Badge variant="outline" class="uppercase text-[10px]">{{ idx.protocol }}</Badge>
              <Badge
                v-if="isProwlarrSynced(idx)"
                variant="outline"
                class="gap-1 border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-400"
              >
                <Plug class="size-2.5" />
                Prowlarr Synced
              </Badge>
              <Badge
                v-else
                variant="outline"
                class="border-sky-500/30 bg-sky-500/10 text-[10px] text-sky-700 dark:text-sky-400"
              >
                Native
              </Badge>
              <Badge v-if="!idx.enabled" variant="secondary" class="text-[10px]">Disabled</Badge>
              <Badge :variant="idx.healthy ? 'secondary' : 'destructive'" class="text-[10px]">
                {{ idx.healthy ? 'Healthy' : 'Backoff' }}
              </Badge>
              <span class="text-xs text-muted-foreground">Priority {{ idx.priority }}</span>
            </div>
            <div class="font-mono text-xs text-muted-foreground break-all">{{ idx.base_url }}</div>
            <div class="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
              <span>Queries: {{ idx.total_queries }} · Failures: {{ idx.total_failures }} · Avg: {{ idx.avg_response_ms }}ms</span>
              <span v-if="idx.enable_rss === false" class="text-amber-700 dark:text-amber-400">· RSS Off</span>
              <span v-if="idx.enable_automatic_search === false" class="text-amber-700 dark:text-amber-400">· Auto Off</span>
              <span v-if="idx.enable_interactive_search === false" class="text-amber-700 dark:text-amber-400">· Interactive Off</span>
              <span v-if="idx.seed_ratio_limit != null">· Ratio {{ idx.seed_ratio_limit }}</span>
              <span v-if="idx.seed_time_limit_mins != null">· Seed {{ idx.seed_time_limit_mins }}m</span>
              <span v-if="idx.season_pack_seed_time_mins != null">· Pack {{ idx.season_pack_seed_time_mins }}m</span>
              <span v-if="idx.freeleech_mode && idx.freeleech_mode !== 'none'">· FL: {{ idx.freeleech_mode }}</span>
              <span v-if="idx.skip_stalled_strikes">· Stalled-Protected</span>
            </div>
            <div v-if="idx.last_error" class="text-xs break-all text-destructive">
              Error: {{ idx.last_error }}
            </div>
          </div>
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="outline"
              class="min-h-9 sm:min-h-8"
              :disabled="busyIndexerId !== null"
              @click="openEditModal(idx)"
            >
              <Pencil class="mr-1 size-3.5" />
              Edit
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="min-h-9 sm:min-h-8"
              :disabled="busyIndexerId !== null"
              @click="toggleIndexerEnabled(idx)"
            >
              {{ idx.enabled ? 'Disable' : 'Enable' }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="min-h-9 sm:min-h-8"
              :disabled="busyIndexerId !== null"
              @click="testExisting(idx.id)"
            >
              {{ busyIndexerId === idx.id ? 'Working…' : 'Test' }}
            </Button>
            <Button
              v-if="!idx.healthy"
              size="sm"
              variant="outline"
              class="min-h-9 sm:min-h-8"
              :disabled="busyIndexerId !== null"
              @click="resetHealth(idx.id)"
            >
              <RefreshCw class="mr-1 size-3.5" />
              Reset
            </Button>
            <Button
              size="icon"
              variant="ghost"
              class="size-9 sm:size-8"
              :disabled="busyIndexerId !== null"
              :aria-label="`Delete indexer ${idx.name}`"
              @click="requestDeleteIndexer(idx)"
            >
              <Trash2 class="size-4 text-muted-foreground" />
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- Interactive Search Workbench -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Interactive Search</CardTitle>
        <CardDescription>
          Query all enabled indexers concurrently and inspect Quality Profile + Custom Format scoring and rejection reasons.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <Input
            v-model="searchQuery"
            placeholder="e.g. Dune Part Two 2024"
            class="text-base sm:text-sm sm:col-span-2"
            @keyup.enter="runSearch"
          />
          <select
            v-model="searchType"
            aria-label="Search type"
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-3 text-base sm:text-sm"
          >
            <option value="movie">Movies</option>
            <option value="tvsearch">TV Shows</option>
            <option value="search">General</option>
          </select>
          <select
            v-model="searchProfileId"
            aria-label="Quality profile"
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-3 text-base sm:text-sm"
          >
            <option value="">No Quality Profile</option>
            <option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option>
          </select>
        </div>

        <Button size="sm" class="min-h-10 sm:min-h-9" :disabled="searching || !searchQuery.trim()" @click="runSearch">
          <Search class="mr-1.5 size-4" />
          {{ searching ? 'Searching Indexers…' : 'Search All Indexers' }}
        </Button>

        <div v-if="searchResult" class="space-y-3">
          <div class="flex flex-wrap gap-2 text-xs">
            <Badge
              v-for="st in searchResult.indexer_statuses"
              :key="st.indexer_name"
              :variant="st.status === 'ok' ? 'secondary' : 'destructive'"
            >
              {{
                st.status === 'ok'
                  ? `${st.indexer_name}: ${st.results_count} results (${st.elapsed_ms}ms)`
                  : `${st.indexer_name}: ${st.error ? `${st.status} — ${st.error}` : st.status}`
              }}
            </Badge>
          </div>

          <div v-if="searchResult.releases.length === 0" class="text-sm text-muted-foreground">
            No releases returned.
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
                  <div class="min-w-0 flex-1 font-mono break-all text-foreground">
                    {{ row.release.title }}
                  </div>
                  <Badge :variant="row.accepted ? 'default' : 'destructive'" class="shrink-0 gap-1 text-[10px]">
                    <Check v-if="row.accepted" class="size-3" />
                    <X v-else class="size-3" />
                    {{ row.accepted ? 'OK' : 'Rejected' }}
                  </Badge>
                </div>
                <div v-if="row.rejection_reasons.length" class="text-[11px] text-destructive">
                  {{ row.rejection_reasons.join(' · ') }}
                </div>
                <div class="flex flex-wrap items-center gap-1.5 text-muted-foreground">
                  <Badge variant="outline">{{ row.evaluation?.quality || '—' }}</Badge>
                  <span class="font-semibold text-foreground">
                    CF
                    {{
                      row.evaluation
                        ? row.evaluation.custom_format_score > 0
                          ? `+${row.evaluation.custom_format_score}`
                          : row.evaluation.custom_format_score
                        : '—'
                    }}
                  </span>
                  <span>· {{ formatSize(row.release.size_bytes) }}</span>
                  <span v-if="row.release.seeders != null">· {{ row.release.seeders }} seeders</span>
                  <span>· {{ row.release.indexer_name }}</span>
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
                      ? 'Grabbing…'
                      : row.accepted
                        ? 'Grab'
                        : 'Override'
                  }}
                </Button>
              </div>
            </div>

            <!-- Desktop table -->
            <div class="hidden md:block overflow-x-auto rounded-md border">
              <table class="w-full text-left text-xs">
                <thead class="border-b bg-muted/40 text-muted-foreground">
                  <tr>
                    <th class="px-3 py-2">Status</th>
                    <th class="px-3 py-2">Release</th>
                    <th class="px-3 py-2">Quality</th>
                    <th class="px-3 py-2">CF Score</th>
                    <th class="px-3 py-2">Size</th>
                    <th class="px-3 py-2">Seeders</th>
                    <th class="px-3 py-2">Indexer</th>
                    <th class="px-3 py-2">Grab</th>
                  </tr>
                </thead>
                <tbody class="divide-y">
                  <tr v-for="row in searchResult.releases" :key="row.release_token" class="hover:bg-muted/20">
                    <td class="px-3 py-2 whitespace-nowrap">
                      <Badge :variant="row.accepted ? 'default' : 'destructive'" class="gap-1 text-[10px]">
                        <Check v-if="row.accepted" class="size-3" />
                        <X v-else class="size-3" />
                        {{ row.accepted ? 'OK' : 'Rejected' }}
                      </Badge>
                    </td>
                    <td class="px-3 py-2 max-w-md">
                      <div class="font-mono truncate" :title="row.release.title">{{ row.release.title }}</div>
                      <div v-if="row.rejection_reasons.length" class="text-[11px] text-destructive">
                        {{ row.rejection_reasons.join(' · ') }}
                      </div>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap">
                      <Badge variant="outline">{{ row.evaluation?.quality || '—' }}</Badge>
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap font-semibold">
                      {{
                        row.evaluation
                          ? row.evaluation.custom_format_score > 0
                            ? `+${row.evaluation.custom_format_score}`
                            : row.evaluation.custom_format_score
                          : '—'
                      }}
                    </td>
                    <td class="px-3 py-2 whitespace-nowrap">{{ formatSize(row.release.size_bytes) }}</td>
                    <td class="px-3 py-2 whitespace-nowrap">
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
                            ? 'Grabbing…'
                            : row.accepted
                              ? 'Grab'
                              : 'Override'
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

    <!-- Delete Indexer Confirmation Modal -->
    <div
      v-if="deleteTarget"
      role="dialog"
      aria-modal="true"
      aria-label="Delete indexer confirmation"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div class="w-full max-w-md rounded-lg border bg-card p-5 shadow-lg space-y-4">
        <div class="space-y-1">
          <h3 class="text-base font-semibold">Delete Indexer</h3>
          <p class="text-sm text-muted-foreground">
            Remove <span class="font-medium text-foreground">{{ deleteTarget.name }}</span>? Scheduled RSS and release searches will no longer query this indexer.
          </p>
        </div>
        <div class="flex justify-end gap-2">
          <Button
            size="sm"
            variant="outline"
            :disabled="deletingIndexer"
            @click="deleteTarget = null"
          >
            Cancel
          </Button>
          <Button
            size="sm"
            variant="destructive"
            :disabled="deletingIndexer"
            @click="confirmDeleteIndexer"
          >
            {{ deletingIndexer ? 'Deleting…' : 'Delete Indexer' }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
