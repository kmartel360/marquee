<script setup lang="ts">
import { Check, Download, Plus, Radio, RefreshCw, Search, Trash2, X } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface IndexerItem {
  id: string
  name: string
  protocol: string
  base_url: string
  has_api_key: boolean
  categories: number[]
  enabled: boolean
  priority: number
  rate_limit_per_min: number
  minimum_seeders: number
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

interface ProwlarrConfig {
  base_url: string
  has_api_key: boolean
  sync_indexers: boolean
  sync_download_clients: boolean
  last_sync_at: string | null
  last_sync_summary: string | null
}

interface ProwlarrSyncResult {
  indexers_created: number
  indexers_updated: number
  indexers_skipped: number
  clients_created: number
  clients_updated: number
  clients_skipped: number
  warnings: string[]
  summary: string
  synced_at: string
}

const indexers = ref<IndexerItem[]>([])
const profiles = ref<QualityProfileLite[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Prowlarr Sync
const prowlarrUrl = ref('')
const prowlarrApiKey = ref('')
const prowlarrHasKey = ref(false)
const prowlarrSyncIndexers = ref(true)
const prowlarrSyncClients = ref(true)
const prowlarrLastSyncAt = ref<string | null>(null)
const prowlarrLastSummary = ref<string | null>(null)
const prowlarrWarnings = ref<string[]>([])
const testingProwlarr = ref(false)
const savingProwlarr = ref(false)
const syncingProwlarr = ref(false)

// Add Indexer Form
const showAdd = ref(false)
const name = ref('')
const protocol = ref<'newznab' | 'torznab'>('newznab')
const baseUrl = ref('')
const apiKey = ref('')
const categoriesText = ref('2000,5000')
const priority = ref(25)
const minSeeders = ref(1)
const seedRatioLimit = ref<string>('')
const seedTimeLimitMins = ref<string>('')
const seasonPackSeedTimeMins = ref<string>('')
const freeleechMode = ref<'none' | 'prefer' | 'only'>('none')
const skipStalledStrikes = ref(false)
const testing = ref(false)

// Interactive Search
const searchQuery = ref('')
const searchType = ref<'search' | 'movie' | 'tvsearch'>('movie')
const searchProfileId = ref('')
const searching = ref(false)
const grabbingGuid = ref<string | null>(null)
const searchResult = ref<SearchResponse | null>(null)

async function load() {
  error.value = null
  try {
    const [idx, prof, pw] = await Promise.all([
      apiFetch<IndexerItem[]>('/api/v1/indexers'),
      apiFetch<QualityProfileLite[]>('/api/v1/quality/profiles'),
      apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr').catch(() => null),
    ])
    indexers.value = idx
    profiles.value = prof
    if (!searchProfileId.value && prof.length > 0) {
      searchProfileId.value = prof[0].id
    }
    if (pw) {
      prowlarrUrl.value = pw.base_url
      prowlarrHasKey.value = pw.has_api_key
      prowlarrSyncIndexers.value = pw.sync_indexers
      prowlarrSyncClients.value = pw.sync_download_clients
      prowlarrLastSyncAt.value = pw.last_sync_at
      prowlarrLastSummary.value = pw.last_sync_summary
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load indexers'
  }
}

async function saveProwlarr() {
  savingProwlarr.value = true
  error.value = null
  notice.value = null
  try {
    const saved = await apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr', {
      method: 'PUT',
      body: JSON.stringify({
        base_url: prowlarrUrl.value.trim(),
        api_key: prowlarrApiKey.value.trim() || null,
        sync_indexers: prowlarrSyncIndexers.value,
        sync_download_clients: prowlarrSyncClients.value,
      }),
    })
    prowlarrUrl.value = saved.base_url
    prowlarrHasKey.value = saved.has_api_key
    prowlarrApiKey.value = ''
    notice.value = 'Prowlarr settings saved (API key encrypted at rest).'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save Prowlarr settings'
  } finally {
    savingProwlarr.value = false
  }
}

async function testProwlarr() {
  testingProwlarr.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ message: string }>('/api/v1/indexers/prowlarr/test', {
      method: 'POST',
      body: JSON.stringify({
        base_url: prowlarrUrl.value.trim() || null,
        api_key: prowlarrApiKey.value.trim() || null,
      }),
    })
    notice.value = res.message
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Prowlarr connection test failed'
  } finally {
    testingProwlarr.value = false
  }
}

async function syncProwlarrNow() {
  syncingProwlarr.value = true
  error.value = null
  notice.value = null
  prowlarrWarnings.value = []
  try {
    // Save any pending form edits before syncing
    if (prowlarrUrl.value.trim()) {
      await apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr', {
        method: 'PUT',
        body: JSON.stringify({
          base_url: prowlarrUrl.value.trim(),
          api_key: prowlarrApiKey.value.trim() || null,
          sync_indexers: prowlarrSyncIndexers.value,
          sync_download_clients: prowlarrSyncClients.value,
        }),
      })
      prowlarrApiKey.value = ''
    }
    const res = await apiFetch<ProwlarrSyncResult>('/api/v1/indexers/prowlarr/sync', {
      method: 'POST',
      body: JSON.stringify({
        sync_indexers: prowlarrSyncIndexers.value,
        sync_download_clients: prowlarrSyncClients.value,
      }),
    })
    prowlarrWarnings.value = res.warnings
    notice.value = `Prowlarr sync complete — ${res.summary}`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Prowlarr sync failed'
  } finally {
    syncingProwlarr.value = false
  }
}

onMounted(load)

function parseCategories(raw: string): number[] {
  return raw
    .split(',')
    .map((s) => Number.parseInt(s.trim(), 10))
    .filter((n) => Number.isFinite(n) && n > 0)
}

async function testFormConnection() {
  testing.value = true
  error.value = null
  notice.value = null
  try {
    const caps = await apiFetch<{ categories: { id: number; name: string }[] }>(
      '/api/v1/indexers/test',
      {
        method: 'POST',
        body: JSON.stringify({
          base_url: baseUrl.value.trim(),
          api_key: apiKey.value.trim() || null,
        }),
      },
    )
    notice.value = `Connection OK — discovered ${caps.categories.length} categories.`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Indexer connection test failed'
  } finally {
    testing.value = false
  }
}

async function createIndexer() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/indexers', {
      method: 'POST',
      body: JSON.stringify({
        name: name.value,
        protocol: protocol.value,
        base_url: baseUrl.value,
        api_key: apiKey.value.trim() || null,
        categories: parseCategories(categoriesText.value),
        priority: Number(priority.value) || 25,
        minimum_seeders: Number(minSeeders.value) || 0,
        seed_ratio_limit:
          protocol.value === 'torznab' && seedRatioLimit.value.trim() !== ''
            ? Number(seedRatioLimit.value)
            : null,
        seed_time_limit_mins:
          protocol.value === 'torznab' && seedTimeLimitMins.value.trim() !== ''
            ? Number.parseInt(seedTimeLimitMins.value, 10)
            : null,
        season_pack_seed_time_mins:
          protocol.value === 'torznab' && seasonPackSeedTimeMins.value.trim() !== ''
            ? Number.parseInt(seasonPackSeedTimeMins.value, 10)
            : null,
        freeleech_mode: protocol.value === 'torznab' ? freeleechMode.value : 'none',
        skip_stalled_strikes: protocol.value === 'torznab' ? skipStalledStrikes.value : false,
      }),
    })
    name.value = ''
    baseUrl.value = ''
    apiKey.value = ''
    seedRatioLimit.value = ''
    seedTimeLimitMins.value = ''
    seasonPackSeedTimeMins.value = ''
    freeleechMode.value = 'none'
    skipStalledStrikes.value = false
    showAdd.value = false
    notice.value = 'Indexer saved (API key encrypted at rest).'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add indexer'
  }
}

async function testExisting(id: string) {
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
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Indexer test failed'
  }
}

async function resetHealth(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/${id}/reset-health`, { method: 'POST' })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to reset health'
  }
}

async function removeIndexer(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/indexers/${id}`, { method: 'DELETE' })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete indexer'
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
  grabbingGuid.value = row.release.guid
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
        media_type: searchType.value === 'tvsearch' ? 'tv' : 'movies',
      }),
    })
    notice.value = `Sent to ${res.client_name} (category: ${res.category}).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to grab release'
  } finally {
    grabbingGuid.value = null
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-semibold">Indexers (Newznab & Torznab)</h2>
        <p class="text-sm text-muted-foreground">
          Connect Usenet (Newznab) and Torrent / Prowlarr / Jackett (Torznab) indexers directly with encrypted API keys and automatic health backoff.
        </p>
      </div>
      <Button size="sm" @click="showAdd = !showAdd">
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
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Prowlarr Sync Card -->
    <Card>
      <CardHeader class="pb-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <CardTitle class="text-base">Prowlarr Sync (Indexers &amp; Download Clients)</CardTitle>
            <CardDescription>
              Pull all configured Newznab/Torznab indexers and supported download clients directly from an existing Prowlarr instance.
            </CardDescription>
          </div>
          <Badge v-if="prowlarrHasKey && prowlarrUrl" variant="secondary" class="text-[10px]">
            Connected
          </Badge>
        </div>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Prowlarr URL</Label>
            <Input v-model="prowlarrUrl" placeholder="http://prowlarr:9696" />
          </div>
          <div class="space-y-1.5">
            <Label>Prowlarr API Key</Label>
            <Input
              v-model="prowlarrApiKey"
              type="password"
              :placeholder="prowlarrHasKey ? 'Saved (leave blank to keep)' : 'Encrypted at rest'"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-5 text-xs">
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="prowlarrSyncIndexers" type="checkbox" class="accent-primary" />
            Sync Indexers
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="prowlarrSyncClients" type="checkbox" class="accent-primary" />
            Sync Download Clients (qBittorrent, Transmission, Deluge, SABnzbd, NZBGet)
          </label>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            :disabled="testingProwlarr || !prowlarrUrl.trim()"
            @click="testProwlarr"
          >
            <Radio class="mr-1.5 size-3.5" />
            {{ testingProwlarr ? 'Testing…' : 'Test Prowlarr' }}
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="savingProwlarr || !prowlarrUrl.trim()"
            @click="saveProwlarr"
          >
            {{ savingProwlarr ? 'Saving…' : 'Save Settings' }}
          </Button>
          <Button
            size="sm"
            :disabled="syncingProwlarr || !prowlarrUrl.trim() || (!prowlarrHasKey && !prowlarrApiKey.trim())"
            @click="syncProwlarrNow"
          >
            <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': syncingProwlarr }" />
            {{ syncingProwlarr ? 'Syncing…' : 'Sync Now' }}
          </Button>
        </div>

        <div v-if="prowlarrLastSummary" class="text-xs text-muted-foreground">
          Last sync: <span class="font-medium text-foreground">{{ prowlarrLastSummary }}</span>
          <span v-if="prowlarrLastSyncAt"> ({{ new Date(prowlarrLastSyncAt).toLocaleString() }})</span>
        </div>

        <div
          v-if="prowlarrWarnings.length > 0"
          class="space-y-1 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-300"
        >
          <p v-for="(w, idx) in prowlarrWarnings" :key="idx">• {{ w }}</p>
        </div>
      </CardContent>
    </Card>

    <!-- Add Indexer Form -->
    <Card v-if="showAdd">
      <CardHeader>
        <CardTitle class="text-base">Add Native Indexer</CardTitle>
        <CardDescription>Supports any Newznab or Torznab compatible endpoint (including Prowlarr/Jackett).</CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Name</Label>
            <Input v-model="name" placeholder="e.g. NZBgeek or Prowlarr 1337x" />
          </div>
          <div class="space-y-1.5">
            <Label>Protocol</Label>
            <select
              v-model="protocol"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
            >
              <option value="newznab">Newznab (Usenet)</option>
              <option value="torznab">Torznab (Torrent / Prowlarr / Jackett)</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label>Base URL</Label>
            <Input v-model="baseUrl" placeholder="https://api.nzbgeek.info" />
          </div>
          <div class="space-y-1.5">
            <Label>API Key</Label>
            <Input v-model="apiKey" type="password" placeholder="Encrypted at rest" />
          </div>
          <div class="space-y-1.5">
            <Label>Categories (comma-separated)</Label>
            <Input v-model="categoriesText" placeholder="2000,5000" />
          </div>
          <div class="grid grid-cols-2 gap-3">
            <div class="space-y-1.5">
              <Label>Priority (1–50)</Label>
              <Input v-model.number="priority" type="number" min="1" max="50" />
            </div>
            <div class="space-y-1.5">
              <Label>Min Seeders</Label>
              <Input v-model.number="minSeeders" type="number" min="0" />
            </div>
          </div>
          <div v-if="protocol === 'torznab'" class="space-y-1.5">
            <Label>Seed Ratio Limit (Optional)</Label>
            <Input v-model="seedRatioLimit" type="number" step="0.1" min="0" placeholder="e.g. 2.0" />
          </div>
          <div v-if="protocol === 'torznab'" class="space-y-1.5">
            <Label>Seed Time Limit in Minutes (Optional)</Label>
            <Input v-model="seedTimeLimitMins" type="number" min="0" placeholder="e.g. 10080 (7 days)" />
          </div>
          <div v-if="protocol === 'torznab'" class="space-y-1.5">
            <Label>Season Pack Seed Time in Minutes (Optional)</Label>
            <Input v-model="seasonPackSeedTimeMins" type="number" min="0" placeholder="e.g. 20160 (14 days)" />
          </div>
          <div v-if="protocol === 'torznab'" class="space-y-1.5">
            <Label>Freeleech Mode</Label>
            <select
              v-model="freeleechMode"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
            >
              <option value="none">None (all releases)</option>
              <option value="prefer">Prefer Freeleech</option>
              <option value="only">Freeleech Only</option>
            </select>
          </div>
          <div v-if="protocol === 'torznab'" class="sm:col-span-2">
            <label class="flex cursor-pointer items-center gap-2 text-xs">
              <input v-model="skipStalledStrikes" type="checkbox" class="accent-primary" />
              Protect private tracker from stalled strikes (never auto-kill slow seeders from this indexer)
            </label>
          </div>
        </div>
        <div class="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" :disabled="testing || !baseUrl" @click="testFormConnection">
            <Radio class="mr-1.5 size-3.5" />
            {{ testing ? 'Testing…' : 'Test Connection' }}
          </Button>
          <Button size="sm" @click="createIndexer">Save Indexer</Button>
          <Button size="sm" variant="ghost" @click="showAdd = false">Cancel</Button>
        </div>
      </CardContent>
    </Card>

    <!-- Configured Indexers List -->
    <div v-if="indexers.length === 0" class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
      No indexers configured yet. Add a Newznab or Torznab indexer to start searching releases.
    </div>

    <div v-else class="space-y-3">
      <Card v-for="idx in indexers" :key="idx.id">
        <CardContent class="flex flex-wrap items-center justify-between gap-3 py-4">
          <div class="space-y-1">
            <div class="flex flex-wrap items-center gap-2 font-medium">
              {{ idx.name }}
              <Badge variant="outline" class="uppercase text-[10px]">{{ idx.protocol }}</Badge>
              <Badge :variant="idx.healthy ? 'secondary' : 'destructive'" class="text-[10px]">
                {{ idx.healthy ? 'Healthy' : 'Backoff' }}
              </Badge>
              <span class="text-xs text-muted-foreground">Priority {{ idx.priority }}</span>
            </div>
            <div class="font-mono text-xs text-muted-foreground">{{ idx.base_url }}</div>
            <div class="text-xs text-muted-foreground">
              Queries: {{ idx.total_queries }} · Failures: {{ idx.total_failures }} · Avg:
              {{ idx.avg_response_ms }}ms
              <span v-if="idx.seed_ratio_limit != null"> · Ratio {{ idx.seed_ratio_limit }}</span>
              <span v-if="idx.seed_time_limit_mins != null"> · Seed {{ idx.seed_time_limit_mins }}m</span>
              <span v-if="idx.season_pack_seed_time_mins != null"> · Pack {{ idx.season_pack_seed_time_mins }}m</span>
              <span v-if="idx.freeleech_mode && idx.freeleech_mode !== 'none'"> · FL: {{ idx.freeleech_mode }}</span>
              <span v-if="idx.skip_stalled_strikes"> · Stalled-Protected</span>
              <span v-if="idx.last_error" class="text-destructive"> — {{ idx.last_error }}</span>
            </div>
          </div>
          <div class="flex items-center gap-2">
            <Button size="sm" variant="outline" @click="testExisting(idx.id)">Test</Button>
            <Button v-if="!idx.healthy" size="sm" variant="outline" @click="resetHealth(idx.id)">
              <RefreshCw class="mr-1 size-3.5" />
              Reset
            </Button>
            <Button size="icon" variant="ghost" @click="removeIndexer(idx.id)">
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
        <div class="grid gap-3 sm:grid-cols-4">
          <Input
            v-model="searchQuery"
            placeholder="e.g. Dune Part Two 2024"
            class="sm:col-span-2"
            @keyup.enter="runSearch"
          />
          <select
            v-model="searchType"
            class="h-9 rounded-md border border-input bg-background px-3 text-sm"
          >
            <option value="movie">Movies</option>
            <option value="tvsearch">TV Shows</option>
            <option value="search">General</option>
          </select>
          <select
            v-model="searchProfileId"
            class="h-9 rounded-md border border-input bg-background px-3 text-sm"
          >
            <option value="">No Quality Profile</option>
            <option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option>
          </select>
        </div>

        <Button size="sm" :disabled="searching || !searchQuery.trim()" @click="runSearch">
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
              {{ st.indexer_name }}: {{ st.status === 'ok' ? `${st.results_count} results (${st.elapsed_ms}ms)` : st.status }}
            </Badge>
          </div>

          <div v-if="searchResult.releases.length === 0" class="text-sm text-muted-foreground">
            No releases returned.
          </div>

          <div v-else class="overflow-x-auto rounded-md border">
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
                <tr v-for="(row, i) in searchResult.releases" :key="i" class="hover:bg-muted/20">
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
                      variant="outline"
                      :disabled="grabbingGuid === row.release.guid || !row.release.download_url"
                      @click="grabRelease(row)"
                    >
                      <Download class="mr-1 size-3" />
                      Grab
                    </Button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
