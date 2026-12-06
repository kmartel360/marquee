<script setup lang="ts">
import {
  ArrowRight,
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  Pencil,
  Plug,
  Plus,
  Radio,
  RefreshCw,
  Search,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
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

interface CapsCategory {
  id: number
  name: string
}

type IndexerProtocol = 'newznab' | 'torznab' | 'torrent_rss'

interface IndexerPreset {
  id: string
  label: string
  protocol: IndexerProtocol
  group: 'usenet' | 'torrent'
  baseUrl: string
  categories: string
}

const INDEXER_PRESETS: IndexerPreset[] = [
  { id: 'newznab', label: 'Newznab (Custom)', protocol: 'newznab', group: 'usenet', baseUrl: '', categories: '2000,5000' },
  { id: 'nzbgeek', label: 'NZBgeek', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.nzbgeek.info', categories: '2000,5000' },
  { id: 'drunkenslug', label: 'DrunkenSlug', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.drunkenslug.com', categories: '2000,5000' },
  { id: 'nzbfinder', label: 'NZBfinder', protocol: 'newznab', group: 'usenet', baseUrl: 'https://nzbfinder.ws', categories: '2000,5000' },
  { id: 'nzbplanet', label: 'NZBPlanet', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.nzbplanet.net', categories: '2000,5000' },
  { id: 'althub', label: 'AltHUB', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.althub.co.za', categories: '2000,5000' },
  { id: 'torznab', label: 'Torznab (Prowlarr / Jackett)', protocol: 'torznab', group: 'torrent', baseUrl: 'http://prowlarr:9696/1/api', categories: '2000,5000' },
  { id: 'torrent_rss', label: 'Torrent RSS Feed', protocol: 'torrent_rss', group: 'torrent', baseUrl: '', categories: '' },
]

const usenetPresets = INDEXER_PRESETS.filter((p) => p.group === 'usenet')
const torrentPresets = INDEXER_PRESETS.filter((p) => p.group === 'torrent')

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

// Add / Edit Indexer Modal State
const modalOpen = ref(false)
const editingId = ref<string | null>(null)
const editingHasApiKey = ref(false)
const editingUseProxy = ref(false)
const selectedPresetId = ref<string>('newznab')
const catsExpanded = ref(false)
const rulesExpanded = ref(false)
const advancedExpanded = ref(false)
const discoveredCategories = ref<CapsCategory[]>([])
const fetchingCaps = ref(false)
const saving = ref(false)
const testing = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)

const name = ref('')
const protocol = ref<IndexerProtocol>('newznab')
const baseUrl = ref('')
const apiKey = ref('')
const clearApiKey = ref(false)
const categoriesText = ref('2000,5000')
const enabled = ref(true)
const enableRss = ref(true)
const enableAutomaticSearch = ref(true)
const enableInteractiveSearch = ref(true)
const priority = ref(25)
const rateLimitPerMin = ref(30)
const tagsText = ref('')
const downloadClientId = ref('')
const apiPath = ref('/api')
const additionalParams = ref('')
const retentionDays = ref('')
const allowInsecureTls = ref(false)
const minSeeders = ref(1)
const seedRatioLimit = ref<string>('')
const seedTimeLimitMins = ref<string>('')
const seasonPackSeedTimeMins = ref<string>('')
const freeleechMode = ref<'none' | 'prefer' | 'only'>('none')
const skipStalledStrikes = ref(false)

const isTorrentProtocol = computed(
  () => protocol.value === 'torznab' || protocol.value === 'torrent_rss',
)
const isRssOnlyProtocol = computed(() => protocol.value === 'torrent_rss')
const compatibleDownloadClients = computed(() => {
  const targetProto = isTorrentProtocol.value ? 'torrent' : 'usenet'
  return downloadClients.value.filter((c) => c.protocol === targetProto)
})
const selectedCategoryIds = computed(() => parseCategories(categoriesText.value))
const modesSummary = computed(() => {
  const parts: string[] = []
  if (enableRss.value) parts.push('RSS')
  if (!isRssOnlyProtocol.value && enableAutomaticSearch.value) parts.push('Auto')
  if (!isRssOnlyProtocol.value && enableInteractiveSearch.value) parts.push('Interactive')
  return parts.length > 0 ? parts.join(' · ') : 'Disabled'
})
const rulesSummary = computed(() => {
  if (!isTorrentProtocol.value) {
    return retentionDays.value.trim()
      ? `Max ${retentionDays.value.trim()} days`
      : 'Unlimited retention'
  }
  const parts = [`Min ${minSeeders.value || 0} seeders`]
  if (freeleechMode.value === 'only') parts.push('Freeleech Only')
  else if (freeleechMode.value === 'prefer') parts.push('Prefer Freeleech')
  if (seedRatioLimit.value.trim()) parts.push(`Ratio ${seedRatioLimit.value.trim()}`)
  return parts.join(' · ')
})
const advancedSummary = computed(() => {
  const parts: string[] = []
  const overrideClient = downloadClients.value.find((c) => c.id === downloadClientId.value)
  parts.push(overrideClient ? overrideClient.name : 'Default client')
  parts.push(`${rateLimitPerMin.value || 30} req/min`)
  const tagCount = tagsText.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean).length
  if (tagCount > 0) parts.push(`${tagCount} ${tagCount === 1 ? 'tag' : 'tags'}`)
  if (allowInsecureTls.value) parts.push('Self-signed TLS')
  return parts.join(' · ')
})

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

function parseCategories(raw: string): number[] {
  return raw
    .split(',')
    .map((s) => Number.parseInt(s.trim(), 10))
    .filter((n) => Number.isFinite(n) && n > 0)
}

function selectPreset(preset: IndexerPreset) {
  if (editingId.value) return
  selectedPresetId.value = preset.id
  protocol.value = preset.protocol
  name.value = preset.id === 'newznab' || preset.id === 'torznab' ? '' : preset.label
  baseUrl.value = preset.baseUrl
  categoriesText.value = preset.categories
  apiPath.value = '/api'
  discoveredCategories.value = []
  if (preset.protocol === 'torrent_rss') {
    enableAutomaticSearch.value = false
    enableInteractiveSearch.value = false
  } else {
    enableAutomaticSearch.value = true
    enableInteractiveSearch.value = true
  }
}

function toggleDiscoveredCategory(id: number) {
  const cur = parseCategories(categoriesText.value)
  const next = cur.includes(id) ? cur.filter((c) => c !== id) : [...cur, id].sort((a, b) => a - b)
  categoriesText.value = next.join(',')
}

async function fetchCategoriesFromIndexer() {
  fetchingCaps.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const caps = await apiFetch<{ categories: CapsCategory[] }>('/api/v1/indexers/test', {
      method: 'POST',
      body: JSON.stringify({
        id: editingId.value || undefined,
        protocol: protocol.value,
        base_url: baseUrl.value.trim(),
        api_path: apiPath.value.trim() || '/api',
        api_key: clearApiKey.value ? '' : apiKey.value.trim() || null,
        allow_insecure_tls: allowInsecureTls.value,
      }),
    })
    discoveredCategories.value = caps.categories ?? []
    if (discoveredCategories.value.length > 0) {
      modalNotice.value = `Fetched ${discoveredCategories.value.length} categories from indexer.`
    } else {
      modalNotice.value = 'Connected, but indexer reported no categories.'
    }
  } catch (err) {
    modalError.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to fetch categories from indexer'
  } finally {
    fetchingCaps.value = false
  }
}

function openAddModal() {
  editingId.value = null
  editingHasApiKey.value = false
  clearApiKey.value = false
  editingUseProxy.value = false
  catsExpanded.value = false
  rulesExpanded.value = false
  advancedExpanded.value = false
  discoveredCategories.value = []
  modalError.value = null
  modalNotice.value = null

  selectPreset(INDEXER_PRESETS[0])
  apiKey.value = ''
  enabled.value = true
  enableRss.value = true
  priority.value = 25
  rateLimitPerMin.value = 30
  tagsText.value = ''
  downloadClientId.value = ''
  additionalParams.value = ''
  retentionDays.value = ''
  allowInsecureTls.value = false
  minSeeders.value = 1
  seedRatioLimit.value = ''
  seedTimeLimitMins.value = ''
  seasonPackSeedTimeMins.value = ''
  freeleechMode.value = 'none'
  skipStalledStrikes.value = false
  modalOpen.value = true
}

function openEditModal(idx: IndexerItem) {
  editingId.value = idx.id
  editingHasApiKey.value = idx.has_api_key
  clearApiKey.value = false
  editingUseProxy.value = Boolean(idx.use_proxy)
  catsExpanded.value = false
  rulesExpanded.value = false
  advancedExpanded.value = false
  discoveredCategories.value = []
  modalError.value = null
  modalNotice.value = null

  name.value = idx.name
  const p = idx.protocol.toLowerCase()
  protocol.value = p === 'torznab' ? 'torznab' : p === 'torrent_rss' ? 'torrent_rss' : 'newznab'
  baseUrl.value = idx.base_url
  apiKey.value = ''
  categoriesText.value = (idx.categories ?? []).join(',')
  enabled.value = idx.enabled
  enableRss.value = idx.enable_rss ?? true
  enableAutomaticSearch.value = idx.enable_automatic_search ?? true
  enableInteractiveSearch.value = idx.enable_interactive_search ?? true
  priority.value = idx.priority
  rateLimitPerMin.value = idx.rate_limit_per_min || 30
  tagsText.value = (idx.tags ?? []).join(', ')
  downloadClientId.value = idx.download_client_id ?? ''
  apiPath.value = idx.api_path || '/api'
  additionalParams.value = idx.additional_params ?? ''
  retentionDays.value = idx.retention_days != null ? String(idx.retention_days) : ''
  allowInsecureTls.value = Boolean(idx.allow_insecure_tls)
  minSeeders.value = idx.minimum_seeders
  seedRatioLimit.value = idx.seed_ratio_limit != null ? String(idx.seed_ratio_limit) : ''
  seedTimeLimitMins.value =
    idx.seed_time_limit_mins != null ? String(idx.seed_time_limit_mins) : ''
  seasonPackSeedTimeMins.value =
    idx.season_pack_seed_time_mins != null ? String(idx.season_pack_seed_time_mins) : ''
  freeleechMode.value =
    idx.freeleech_mode === 'prefer' || idx.freeleech_mode === 'only'
      ? idx.freeleech_mode
      : 'none'
  skipStalledStrikes.value = Boolean(idx.skip_stalled_strikes)
  modalOpen.value = true
}

function closeModal() {
  modalOpen.value = false
  editingId.value = null
}

async function testFormConnection() {
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const caps = await apiFetch<{ server_title?: string | null; categories: CapsCategory[] }>(
      '/api/v1/indexers/test',
      {
        method: 'POST',
        body: JSON.stringify({
          id: editingId.value || undefined,
          protocol: protocol.value,
          base_url: baseUrl.value.trim(),
          api_path: apiPath.value.trim() || '/api',
          api_key: clearApiKey.value ? '' : apiKey.value.trim() || null,
          allow_insecure_tls: allowInsecureTls.value,
        }),
      },
    )
    if (caps.categories?.length) {
      discoveredCategories.value = caps.categories
    }
    modalNotice.value =
      protocol.value === 'torrent_rss'
        ? `Connection OK — ${caps.server_title || 'RSS feed reachable'}.`
        : `Connection OK — discovered ${caps.categories.length} categories.`
  } catch (err) {
    modalError.value =
      err instanceof ApiError ? err.displayMessage() : 'Indexer connection test failed'
  } finally {
    testing.value = false
  }
}

async function saveIndexer() {
  modalError.value = null
  modalNotice.value = null
  error.value = null
  notice.value = null
  saving.value = true
  try {
    const isTorrent = isTorrentProtocol.value
    const parsedTags = tagsText.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    const parsedRetention =
      !isTorrent && retentionDays.value.trim() !== ''
        ? Number.parseInt(retentionDays.value, 10)
        : null
    const payload = {
      name: name.value.trim(),
      protocol: protocol.value,
      base_url: baseUrl.value.trim(),
      api_key: isRssOnlyProtocol.value ? null : clearApiKey.value ? '' : apiKey.value.trim() || null,
      categories: isRssOnlyProtocol.value ? [] : parseCategories(categoriesText.value),
      enabled: enabled.value,
      enable_rss: enableRss.value,
      enable_interactive_search: isRssOnlyProtocol.value ? false : enableInteractiveSearch.value,
      enable_automatic_search: isRssOnlyProtocol.value ? false : enableAutomaticSearch.value,
      priority: Number(priority.value) || 25,
      rate_limit_per_min: Math.max(1, Number(rateLimitPerMin.value) || 30),
      minimum_seeders: isTorrent ? Math.max(0, Number(minSeeders.value) || 0) : 0,
      use_proxy: editingUseProxy.value,
      tags: parsedTags,
      download_client_id: downloadClientId.value.trim() || null,
      api_path: isRssOnlyProtocol.value ? '/api' : apiPath.value.trim() || '/api',
      additional_params: isRssOnlyProtocol.value ? null : additionalParams.value.trim() || null,
      retention_days:
        parsedRetention !== null && Number.isFinite(parsedRetention) && parsedRetention > 0
          ? parsedRetention
          : null,
      allow_insecure_tls: allowInsecureTls.value,
      seed_ratio_limit:
        isTorrent && seedRatioLimit.value.trim() !== '' ? Number(seedRatioLimit.value) : null,
      seed_time_limit_mins:
        isTorrent && seedTimeLimitMins.value.trim() !== ''
          ? Number.parseInt(seedTimeLimitMins.value, 10)
          : null,
      season_pack_seed_time_mins:
        isTorrent && seasonPackSeedTimeMins.value.trim() !== ''
          ? Number.parseInt(seasonPackSeedTimeMins.value, 10)
          : null,
      freeleech_mode: isTorrent ? freeleechMode.value : 'none',
      skip_stalled_strikes: isTorrent ? skipStalledStrikes.value : false,
    }

    if (editingId.value) {
      await apiFetch(`/api/v1/indexers/${editingId.value}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
      notice.value = `Updated indexer "${payload.name}".`
    } else {
      await apiFetch('/api/v1/indexers', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      notice.value = `Added indexer "${payload.name}".`
    }
    closeModal()
    await load()
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save indexer'
  } finally {
    saving.value = false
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
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Indexer test failed'
  }
}

async function toggleIndexerEnabled(idx: IndexerItem) {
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
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-400"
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
                class="gap-1 border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-400"
              >
                <Plug class="size-2.5" />
                Prowlarr Synced
              </Badge>
              <Badge
                v-else
                variant="outline"
                class="border-sky-500/30 bg-sky-500/10 text-[10px] text-sky-400"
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
              <span v-if="idx.enable_rss === false" class="text-amber-400">· RSS Off</span>
              <span v-if="idx.enable_automatic_search === false" class="text-amber-400">· Auto Off</span>
              <span v-if="idx.enable_interactive_search === false" class="text-amber-400">· Interactive Off</span>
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
            <Button size="sm" variant="outline" class="min-h-9 sm:min-h-8" @click="openEditModal(idx)">
              <Pencil class="mr-1 size-3.5" />
              Edit
            </Button>
            <Button size="sm" variant="outline" class="min-h-9 sm:min-h-8" @click="toggleIndexerEnabled(idx)">
              {{ idx.enabled ? 'Disable' : 'Enable' }}
            </Button>
            <Button size="sm" variant="outline" class="min-h-9 sm:min-h-8" @click="testExisting(idx.id)">
              Test
            </Button>
            <Button v-if="!idx.healthy" size="sm" variant="outline" class="min-h-9 sm:min-h-8" @click="resetHealth(idx.id)">
              <RefreshCw class="mr-1 size-3.5" />
              Reset
            </Button>
            <Button
              size="icon"
              variant="ghost"
              class="size-9 sm:size-8"
              :aria-label="`Delete indexer ${idx.name}`"
              @click="removeIndexer(idx.id)"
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
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-3 text-base sm:text-sm"
          >
            <option value="movie">Movies</option>
            <option value="tvsearch">TV Shows</option>
            <option value="search">General</option>
          </select>
          <select
            v-model="searchProfileId"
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

    <!-- Add / Edit Indexer Modal -->
    <div
      v-if="modalOpen"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
      @click.self="closeModal"
    >
      <div class="flex max-h-[90dvh] w-full max-w-2xl flex-col rounded-lg border bg-card shadow-lg">
        <!-- Pinned Header -->
        <div class="flex items-center justify-between gap-2 border-b px-4 py-3 shrink-0">
          <div class="min-w-0">
            <h3 class="font-semibold truncate">
              {{ editingId ? `Edit Indexer — ${name || 'Indexer'}` : 'Add Indexer' }}
            </h3>
            <p class="text-xs text-muted-foreground">
              Configure Newznab or Torznab endpoint credentials, search modes, and tracker seeding rules.
            </p>
          </div>
          <Button size="icon" variant="ghost" aria-label="Close modal" @click="closeModal">
            <X class="size-4" />
          </Button>
        </div>

        <!-- Scrollable Body -->
        <div class="flex-1 min-h-0 overflow-y-auto p-4 space-y-5">
          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {{ modalError }}
          </div>
          <div
            v-if="modalNotice"
            class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-400"
          >
            {{ modalNotice }}
          </div>

          <!-- Grouped Protocol & Preset Picker (Add) / Locked Protocol Badge (Edit) -->
          <div v-if="!editingId" class="space-y-3 rounded-lg border bg-muted/20 p-3">
            <div class="space-y-1.5">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Usenet (Newznab)
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="preset in usenetPresets"
                  :key="preset.id"
                  type="button"
                  size="sm"
                  :variant="selectedPresetId === preset.id ? 'default' : 'outline'"
                  @click="selectPreset(preset)"
                >
                  {{ preset.label }}
                </Button>
              </div>
            </div>
            <div class="space-y-1.5 border-t pt-2.5">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Torrents (Torznab / RSS)
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="preset in torrentPresets"
                  :key="preset.id"
                  type="button"
                  size="sm"
                  :variant="selectedPresetId === preset.id ? 'default' : 'outline'"
                  @click="selectPreset(preset)"
                >
                  {{ preset.label }}
                </Button>
              </div>
            </div>
          </div>
          <div v-else class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span>Protocol:</span>
            <Badge variant="secondary" class="text-xs uppercase">{{ protocol.replace('_', ' ') }}</Badge>
            <span class="text-[11px]">(locked after creation)</span>
          </div>

          <!-- ALWAYS VISIBLE: Core Connection & Priority -->
          <div class="space-y-4">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="idx-name">Name</Label>
                <Input
                  id="idx-name"
                  v-model="name"
                  class="text-base sm:text-sm"
                  placeholder="e.g. NZBgeek or Prowlarr 1337x"
                />
              </div>
              <div class="space-y-1.5">
                <Label for="idx-url">{{ isRssOnlyProtocol ? 'RSS Feed URL' : 'Base URL' }}</Label>
                <Input
                  id="idx-url"
                  v-model="baseUrl"
                  class="font-mono text-base sm:text-sm"
                  :placeholder="isRssOnlyProtocol ? 'https://subsplease.org/rss/?t&r=1080' : 'https://api.nzbgeek.info'"
                />
              </div>
            </div>

            <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
              <Label for="idx-key">API Key</Label>
              <div class="flex items-center gap-2">
                <Input
                  id="idx-key"
                  v-model="apiKey"
                  type="password"
                  class="text-base sm:text-sm"
                  :placeholder="
                    clearApiKey
                      ? 'Will be cleared on save'
                      : editingHasApiKey
                        ? 'Saved (leave blank to keep)'
                        : 'Encrypted at rest'
                  "
                  @input="clearApiKey = false"
                />
                <Button
                  v-if="editingId && editingHasApiKey"
                  type="button"
                  size="sm"
                  :variant="clearApiKey ? 'destructive' : 'outline'"
                  class="shrink-0"
                  @click="
                    clearApiKey = !clearApiKey;
                    if (clearApiKey) apiKey = ''
                  "
                >
                  {{ clearApiKey ? 'Undo Clear' : 'Clear' }}
                </Button>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 items-end">
              <div class="space-y-1.5">
                <Label for="idx-priority">Priority (1–50, lower = preferred)</Label>
                <Input
                  id="idx-priority"
                  v-model.number="priority"
                  type="number"
                  min="1"
                  max="50"
                  class="text-base sm:text-sm"
                />
              </div>
              <label class="flex cursor-pointer items-center justify-between gap-2.5 rounded-md border px-3 py-2 text-sm">
                <span class="text-xs font-medium">Indexer Enabled</span>
                <input v-model="enabled" type="checkbox" class="size-4 accent-primary" />
              </label>
            </div>
          </div>

          <!-- EXPANDABLE BOX 1: Categories & Search Modes -->
          <div class="rounded-lg border bg-muted/15 overflow-hidden">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
              @click="catsExpanded = !catsExpanded"
            >
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-xs font-semibold">Categories &amp; Search Modes</span>
                  <Badge variant="outline" class="font-mono text-[10px] font-normal">
                    {{ isRssOnlyProtocol ? 'Direct RSS' : categoriesText.trim() || 'All categories' }}
                  </Badge>
                  <Badge variant="secondary" class="text-[10px]">
                    {{ modesSummary }}
                  </Badge>
                </div>
                <p class="mt-0.5 text-[11px] text-muted-foreground">
                  Auto-discover categories via ?t=caps and choose RSS / search modes.
                </p>
              </div>
              <ChevronDown v-if="catsExpanded" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="catsExpanded" class="space-y-4 border-t p-3.5">
              <div v-if="!isRssOnlyProtocol" class="space-y-2">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <Label for="idx-cats" class="text-xs">Categories (comma-separated)</Label>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    class="h-7 text-xs"
                    :disabled="fetchingCaps || !baseUrl.trim()"
                    @click="fetchCategoriesFromIndexer"
                  >
                    <RefreshCw class="mr-1.5 size-3" :class="{ 'animate-spin': fetchingCaps }" />
                    {{ fetchingCaps ? 'Fetching…' : 'Fetch Categories (?t=caps)' }}
                  </Button>
                </div>
                <Input
                  id="idx-cats"
                  v-model="categoriesText"
                  class="font-mono text-base sm:text-xs"
                  placeholder="2000,5000"
                />
                <div v-if="discoveredCategories.length > 0" class="flex flex-wrap gap-1.5 pt-1">
                  <button
                    v-for="cat in discoveredCategories"
                    :key="cat.id"
                    type="button"
                    class="rounded-md border px-2 py-1 text-xs transition-colors cursor-pointer"
                    :class="
                      selectedCategoryIds.includes(cat.id)
                        ? 'border-primary bg-primary text-primary-foreground font-medium'
                        : 'border-border bg-background text-muted-foreground hover:text-foreground'
                    "
                    @click="toggleDiscoveredCategory(cat.id)"
                  >
                    {{ cat.id }} · {{ cat.name }}
                  </button>
                </div>
              </div>

              <div class="grid grid-cols-1 gap-2 sm:grid-cols-3 border-t pt-3">
                <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs">
                  <input v-model="enableRss" type="checkbox" class="size-4 accent-primary" />
                  <span>Enable RSS Sync</span>
                </label>
                <label
                  v-if="!isRssOnlyProtocol"
                  class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs"
                >
                  <input v-model="enableAutomaticSearch" type="checkbox" class="size-4 accent-primary" />
                  <span>Enable Automatic Search</span>
                </label>
                <label
                  v-if="!isRssOnlyProtocol"
                  class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs"
                >
                  <input v-model="enableInteractiveSearch" type="checkbox" class="size-4 accent-primary" />
                  <span>Enable Interactive Search</span>
                </label>
              </div>
            </div>
          </div>

          <!-- EXPANDABLE BOX 2: Tracker Rules (Torrent) / Retention (Usenet) -->
          <div class="rounded-lg border bg-muted/15 overflow-hidden">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
              @click="rulesExpanded = !rulesExpanded"
            >
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-xs font-semibold">
                    {{ isTorrentProtocol ? 'Torrent & Private Tracker Rules' : 'Usenet Retention' }}
                  </span>
                  <Badge variant="outline" class="text-[10px] font-normal">
                    {{ rulesSummary }}
                  </Badge>
                </div>
                <p class="mt-0.5 text-[11px] text-muted-foreground">
                  {{
                    isTorrentProtocol
                      ? 'Seeding goals, minimum seeders, freeleech mode, and hit-and-run protection.'
                      : 'Skip old NZB releases beyond your Usenet provider retention.'
                  }}
                </p>
              </div>
              <ChevronDown v-if="rulesExpanded" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="rulesExpanded" class="space-y-4 border-t p-3.5">
              <template v-if="isTorrentProtocol">
                <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                  <div class="space-y-1.5">
                    <Label for="idx-seeders">Min Seeders</Label>
                    <Input
                      id="idx-seeders"
                      v-model.number="minSeeders"
                      type="number"
                      min="0"
                      class="text-base sm:text-sm"
                    />
                  </div>
                  <div class="space-y-1.5">
                    <Label for="idx-fl">Freeleech Mode</Label>
                    <select
                      id="idx-fl"
                      v-model="freeleechMode"
                      class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                    >
                      <option value="none">None (all releases)</option>
                      <option value="prefer">Prefer Freeleech</option>
                      <option value="only">Freeleech Only</option>
                    </select>
                  </div>
                  <div class="space-y-1.5">
                    <Label for="idx-ratio">Seed Ratio Limit (Optional)</Label>
                    <Input
                      id="idx-ratio"
                      v-model="seedRatioLimit"
                      type="number"
                      step="0.1"
                      min="0"
                      class="text-base sm:text-sm"
                      placeholder="e.g. 2.0"
                    />
                  </div>
                  <div class="space-y-1.5">
                    <Label for="idx-seed-time">Seed Time Limit in Minutes (Optional)</Label>
                    <Input
                      id="idx-seed-time"
                      v-model="seedTimeLimitMins"
                      type="number"
                      min="0"
                      class="text-base sm:text-sm"
                      placeholder="e.g. 10080 (7 days)"
                    />
                  </div>
                  <div class="space-y-1.5 sm:col-span-2">
                    <Label for="idx-pack-time">Season Pack Seed Time in Minutes (Optional)</Label>
                    <Input
                      id="idx-pack-time"
                      v-model="seasonPackSeedTimeMins"
                      type="number"
                      min="0"
                      class="text-base sm:text-sm"
                      placeholder="e.g. 20160 (14 days)"
                    />
                  </div>
                </div>
                <label class="flex cursor-pointer items-start gap-2.5 rounded-md border bg-background px-3 py-2.5 text-xs">
                  <input v-model="skipStalledStrikes" type="checkbox" class="mt-0.5 size-4 accent-primary shrink-0" />
                  <span>
                    Protect private tracker from stalled strikes (never auto-kill slow seeders from this indexer)
                  </span>
                </label>
              </template>
              <template v-else>
                <div class="space-y-1.5 sm:max-w-xs">
                  <Label for="idx-retention">Maximum Retention (Days, Optional)</Label>
                  <Input
                    id="idx-retention"
                    v-model="retentionDays"
                    type="number"
                    min="0"
                    class="text-base sm:text-sm"
                    placeholder="e.g. 1500 (blank = unlimited)"
                  />
                </div>
                <p class="text-xs text-muted-foreground">
                  Releases older than this many days are automatically filtered out to avoid dead or DMCA'd NZBs.
                </p>
              </template>
            </div>
          </div>

          <!-- EXPANDABLE BOX 3: Routing & Advanced -->
          <div class="rounded-lg border bg-muted/15 overflow-hidden">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
              @click="advancedExpanded = !advancedExpanded"
            >
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-xs font-semibold">Routing &amp; Advanced</span>
                  <Badge variant="outline" class="text-[10px] font-normal">
                    {{ advancedSummary }}
                  </Badge>
                </div>
                <p class="mt-0.5 text-[11px] text-muted-foreground">
                  Download client override, tags, rate limit, custom API path, extra params, and TLS.
                </p>
              </div>
              <ChevronDown v-if="advancedExpanded" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="advancedExpanded" class="space-y-4 border-t p-3.5">
              <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <div class="space-y-1.5">
                  <Label for="idx-dlclient">Download Client Override</Label>
                  <select
                    id="idx-dlclient"
                    v-model="downloadClientId"
                    class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                  >
                    <option value="">Any enabled client (by priority)</option>
                    <option v-for="c in compatibleDownloadClients" :key="c.id" :value="c.id">
                      {{ c.name }}{{ c.enabled ? '' : ' (Disabled)' }}
                    </option>
                  </select>
                </div>
                <div class="space-y-1.5">
                  <Label for="idx-ratelimit">Rate Limit (queries / min)</Label>
                  <Input
                    id="idx-ratelimit"
                    v-model.number="rateLimitPerMin"
                    type="number"
                    min="1"
                    max="300"
                    class="text-base sm:text-sm"
                  />
                </div>
                <div class="space-y-1.5 sm:col-span-2">
                  <Label for="idx-tags">Tags (Optional, comma-separated)</Label>
                  <Input
                    id="idx-tags"
                    v-model="tagsText"
                    class="text-base sm:text-sm"
                    placeholder="e.g. private, anime, 4k"
                  />
                </div>
                <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
                  <Label for="idx-apipath">API Path</Label>
                  <Input
                    id="idx-apipath"
                    v-model="apiPath"
                    class="font-mono text-base sm:text-sm"
                    placeholder="/api"
                  />
                </div>
                <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
                  <Label for="idx-params">Additional Parameters (Optional)</Label>
                  <Input
                    id="idx-params"
                    v-model="additionalParams"
                    class="font-mono text-base sm:text-sm"
                    placeholder="e.g. extended=1&attrs=imdbid"
                  />
                </div>
              </div>
              <label class="flex cursor-pointer items-center gap-2.5 rounded-md border bg-background px-3 py-2 text-xs">
                <input v-model="allowInsecureTls" type="checkbox" class="size-4 accent-primary" />
                <span>Allow self-signed HTTPS certificate</span>
              </label>
            </div>
          </div>
        </div>

        <!-- Pinned Footer -->
        <div class="flex flex-wrap items-center justify-between gap-2 border-t px-4 py-3 shrink-0">
          <Button
            size="sm"
            variant="outline"
            class="min-h-10 sm:min-h-9"
            :disabled="testing || !baseUrl.trim()"
            @click="testFormConnection"
          >
            <Radio class="mr-1.5 size-3.5" />
            {{ testing ? 'Testing…' : 'Test Connection' }}
          </Button>
          <div class="flex items-center gap-2">
            <Button size="sm" variant="outline" class="min-h-10 sm:min-h-9" @click="closeModal">
              Cancel
            </Button>
            <Button
              size="sm"
              class="min-h-10 sm:min-h-9"
              :disabled="saving || !name.trim() || !baseUrl.trim()"
              @click="saveIndexer"
            >
              {{ saving ? 'Saving…' : editingId ? 'Save Changes' : 'Save Indexer' }}
            </Button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
