<script setup lang="ts">
import {
  ArrowRight,
  Check,
  Copy,
  Eye,
  EyeOff,
  Info,
  KeyRound,
  Plug,
  Radio,
  RefreshCw,
  Trash2,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import PageTabs from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'

interface ProwlarrConfig {
  base_url: string
  has_api_key: boolean
  sync_indexers: boolean
  sync_download_clients: boolean
  allow_insecure_tls?: boolean
  auto_sync?: boolean
  prune_removed_indexers?: boolean
  last_sync_at: string | null
  last_sync_summary: string | null
}

interface ProwlarrSyncResult {
  indexers_created: number
  indexers_updated: number
  indexers_removed?: number
  indexers_skipped: number
  clients_created: number
  clients_updated: number
  clients_skipped: number
  warnings: string[]
  summary: string
  synced_at: string
}

interface ProwlarrDeleteResult {
  removed_indexers: number
}

const activeTab = ref('prowlarr')
const tabs = [
  { id: 'prowlarr', label: 'Prowlarr Sync', icon: Plug },
  { id: 'arr-v3', label: 'Arr v3 API (External Apps)', icon: KeyRound },
]

const COMPANION_APPS = [
  {
    id: 'recyclarr',
    name: 'Recyclarr & Profilarr',
    role: 'Quality Profiles, Custom Formats, Size Definitions & Naming Config',
    scopes: ['library.view', 'system.settings'],
  },
  {
    id: 'seerr',
    name: 'Overseerr / Jellyseerr / Seerr',
    role: 'User Requests, Media Lookup, Auto-Add & Search Triggers',
    scopes: ['library.view', 'library.manage', 'queue.manage'],
  },
  {
    id: 'bazarr',
    name: 'Bazarr',
    role: 'Automated Subtitles (Movies, Series, Episodes, Files & Tags)',
    scopes: ['library.view'],
  },
  {
    id: 'homepage',
    name: 'Homepage / Homarr / Organizr',
    role: 'Dashboard Widgets (Counts, Queue, Calendar & Health)',
    scopes: ['library.view', 'queue.view', 'calendar.view'],
  },
] as const

const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Prowlarr Sync state
const prowlarrUrl = ref('')
const prowlarrApiKey = ref('')
const prowlarrHasKey = ref(false)
const clearProwlarrApiKey = ref(false)
const showProwlarrKey = ref(false)
const prowlarrSyncIndexers = ref(true)
const prowlarrSyncClients = ref(true)
const prowlarrAllowInsecureTls = ref(false)
const prowlarrAutoSync = ref(false)
const prowlarrPruneRemoved = ref(false)
const prowlarrLastSyncAt = ref<string | null>(null)
const prowlarrLastSummary = ref<string | null>(null)
const prowlarrWarnings = ref<string[]>([])

const testingProwlarr = ref(false)
const savingProwlarr = ref(false)
const syncingProwlarr = ref(false)
const deletingProwlarr = ref(false)
const savedProwlarrConfigured = ref(false)
const confirmDeleteProwlarr = ref(false)
const removeSyncedIndexersOnDelete = ref(true)

// Snapshot of last saved config for dirty tracking
const savedSnapshot = ref({
  base_url: '',
  sync_indexers: true,
  sync_download_clients: true,
  allow_insecure_tls: false,
  auto_sync: false,
  prune_removed_indexers: false,
})

const hasUnsavedProwlarrChanges = computed(() => {
  if (loading.value) return false
  return (
    prowlarrUrl.value.trim() !== savedSnapshot.value.base_url ||
    prowlarrApiKey.value.trim() !== '' ||
    clearProwlarrApiKey.value ||
    prowlarrSyncIndexers.value !== savedSnapshot.value.sync_indexers ||
    prowlarrSyncClients.value !== savedSnapshot.value.sync_download_clients ||
    prowlarrAllowInsecureTls.value !== savedSnapshot.value.allow_insecure_tls ||
    prowlarrAutoSync.value !== savedSnapshot.value.auto_sync ||
    prowlarrPruneRemoved.value !== savedSnapshot.value.prune_removed_indexers
  )
})

const prowlarrBusy = computed(
  () =>
    testingProwlarr.value ||
    savingProwlarr.value ||
    syncingProwlarr.value ||
    deletingProwlarr.value,
)

const syncDisabledReason = computed(() => {
  if (!prowlarrUrl.value.trim()) return 'Enter your Prowlarr URL to enable syncing.'
  if ((!prowlarrHasKey.value || clearProwlarrApiKey.value) && !prowlarrApiKey.value.trim()) {
    return 'Enter your Prowlarr API key to enable syncing.'
  }
  return null
})

// Copy feedback for Arr v3 URLs & YAML snippet
const copiedKey = ref<string | null>(null)
const copyError = ref<string | null>(null)
let copyTimer: ReturnType<typeof setTimeout> | null = null

const appOrigin = computed(() => {
  if (typeof window === 'undefined') return ''
  return `${window.location.origin}${getBasePath()}`
})

const arrEndpoints = computed(() => [
  {
    id: 'radarr',
    label: 'Radarr v3 Base URL',
    description:
      'For Recyclarr & Profilarr (Movies — Quality Profiles, Custom Formats & Definitions)',
    url: `${appOrigin.value}/radarr`,
  },
  {
    id: 'sonarr',
    label: 'Sonarr v3 Base URL',
    description:
      'For Recyclarr & Profilarr (TV & Anime — Quality Profiles, Custom Formats & Definitions)',
    url: `${appOrigin.value}/sonarr`,
  },
])

const recyclarrSnippet = computed(
  () => `radarr:
  marquee-movies:
    base_url: ${appOrigin.value || 'http://marquee:9898'}/radarr
    api_key: !secret marquee_api_key

sonarr:
  marquee-tv:
    base_url: ${appOrigin.value || 'http://marquee:9898'}/sonarr
    api_key: !secret marquee_api_key`,
)

function applyProwlarrConfig(pw: ProwlarrConfig) {
  prowlarrUrl.value = pw.base_url
  prowlarrHasKey.value = pw.has_api_key
  clearProwlarrApiKey.value = false
  prowlarrSyncIndexers.value = pw.sync_indexers
  prowlarrSyncClients.value = pw.sync_download_clients
  prowlarrAllowInsecureTls.value = Boolean(pw.allow_insecure_tls)
  prowlarrAutoSync.value = Boolean(pw.auto_sync)
  prowlarrPruneRemoved.value = Boolean(pw.prune_removed_indexers)
  prowlarrLastSyncAt.value = pw.last_sync_at
  prowlarrLastSummary.value = pw.last_sync_summary
  savedProwlarrConfigured.value = Boolean(pw.base_url || pw.has_api_key || pw.last_sync_at)
  savedSnapshot.value = {
    base_url: pw.base_url,
    sync_indexers: pw.sync_indexers,
    sync_download_clients: pw.sync_download_clients,
    allow_insecure_tls: Boolean(pw.allow_insecure_tls),
    auto_sync: Boolean(pw.auto_sync),
    prune_removed_indexers: Boolean(pw.prune_removed_indexers),
  }
}

async function load() {
  loading.value = true
  error.value = null
  try {
    const pw = await apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr')
    applyProwlarrConfig(pw)
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to load integration settings'
  } finally {
    loading.value = false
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
        api_key: clearProwlarrApiKey.value ? '' : prowlarrApiKey.value.trim() || null,
        sync_indexers: prowlarrSyncIndexers.value,
        sync_download_clients: prowlarrSyncClients.value,
        allow_insecure_tls: prowlarrAllowInsecureTls.value,
        auto_sync: prowlarrAutoSync.value,
        prune_removed_indexers: prowlarrPruneRemoved.value,
      }),
    })
    prowlarrApiKey.value = ''
    applyProwlarrConfig(saved)
    confirmDeleteProwlarr.value = false
    notice.value = saved.has_api_key
      ? 'Prowlarr settings saved (API key encrypted at rest).'
      : 'Prowlarr settings saved.'
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to save Prowlarr settings'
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
        allow_insecure_tls: prowlarrAllowInsecureTls.value,
      }),
    })
    notice.value = res.message
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Prowlarr connection test failed'
  } finally {
    testingProwlarr.value = false
  }
}

async function syncProwlarrNow() {
  if (prowlarrBusy.value) return
  syncingProwlarr.value = true
  error.value = null
  notice.value = null
  prowlarrWarnings.value = []
  try {
    if (prowlarrUrl.value.trim()) {
      const saved = await apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr', {
        method: 'PUT',
        body: JSON.stringify({
          base_url: prowlarrUrl.value.trim(),
          api_key: clearProwlarrApiKey.value ? '' : prowlarrApiKey.value.trim() || null,
          sync_indexers: prowlarrSyncIndexers.value,
          sync_download_clients: prowlarrSyncClients.value,
          allow_insecure_tls: prowlarrAllowInsecureTls.value,
          auto_sync: prowlarrAutoSync.value,
          prune_removed_indexers: prowlarrPruneRemoved.value,
        }),
      })
      prowlarrApiKey.value = ''
      applyProwlarrConfig(saved)
    }
    const res = await apiFetch<ProwlarrSyncResult>('/api/v1/indexers/prowlarr/sync', {
      method: 'POST',
      body: JSON.stringify({
        sync_indexers: prowlarrSyncIndexers.value,
        sync_download_clients: prowlarrSyncClients.value,
        allow_insecure_tls: prowlarrAllowInsecureTls.value,
        prune_removed_indexers: prowlarrPruneRemoved.value,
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

async function deleteProwlarr() {
  deletingProwlarr.value = true
  error.value = null
  notice.value = null
  try {
    const endpoint = removeSyncedIndexersOnDelete.value
      ? '/api/v1/indexers/prowlarr'
      : '/api/v1/indexers/prowlarr?remove_synced_indexers=false'
    const res = await apiFetch<ProwlarrDeleteResult>(endpoint, {
      method: 'DELETE',
    })
    prowlarrApiKey.value = ''
    prowlarrWarnings.value = []
    confirmDeleteProwlarr.value = false
    removeSyncedIndexersOnDelete.value = true
    applyProwlarrConfig({
      base_url: '',
      has_api_key: false,
      sync_indexers: true,
      sync_download_clients: true,
      allow_insecure_tls: false,
      auto_sync: false,
      prune_removed_indexers: false,
      last_sync_at: null,
      last_sync_summary: null,
    })
    notice.value =
      res.removed_indexers > 0
        ? `Prowlarr integration deleted and removed ${res.removed_indexers} synced indexer${res.removed_indexers === 1 ? '' : 's'}.`
        : 'Prowlarr integration deleted.'
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to delete Prowlarr integration'
  } finally {
    deletingProwlarr.value = false
  }
}

async function copyText(id: string, value: string) {
  copyError.value = null
  const ok = await copyToClipboard(value)
  if (ok) {
    copiedKey.value = id
    if (copyTimer) clearTimeout(copyTimer)
    copyTimer = setTimeout(() => {
      if (copiedKey.value === id) copiedKey.value = null
      copyTimer = null
    }, 2000)
  } else {
    copyError.value = 'Could not copy to clipboard — please select and copy manually.'
  }
}

onMounted(load)
onBeforeUnmount(() => {
  if (copyTimer) clearTimeout(copyTimer)
})
</script>

<template>
  <div class="space-y-6">
    <PageTabs v-model="activeTab" :tabs="tabs" aria-label="External integrations sections" />

    <!-- Prowlarr Sync Tab -->
    <template v-if="activeTab === 'prowlarr'">
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive break-words"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-700 dark:text-emerald-300 break-words"
      >
        {{ notice }}
      </div>

      <Card>
        <CardHeader
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
        >
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Plug class="size-4" />
              Prowlarr Pull Sync
              <Badge v-if="savedProwlarrConfigured && prowlarrHasKey" variant="success">
                Configured
              </Badge>
              <Badge
                v-if="hasUnsavedProwlarrChanges"
                variant="outline"
                class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
              >
                Unsaved changes
              </Badge>
            </CardTitle>
            <CardDescription>
              Pull configured Newznab/Torznab indexers and supported download clients directly from
              your Prowlarr instance into Marquee.
            </CardDescription>
          </div>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <p v-if="loading" class="text-sm text-muted-foreground">Loading Prowlarr settings…</p>
          <template v-else>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="prowlarr-url">Prowlarr URL</Label>
                <Input
                  id="prowlarr-url"
                  v-model="prowlarrUrl"
                  class="text-base sm:text-sm"
                  placeholder="http://prowlarr:9696"
                />
              </div>
              <div class="space-y-1.5">
                <Label for="prowlarr-api-key">Prowlarr API Key</Label>
                <div class="flex items-center gap-1.5">
                  <Input
                    id="prowlarr-api-key"
                    v-model="prowlarrApiKey"
                    :type="showProwlarrKey ? 'text' : 'password'"
                    class="min-w-0 flex-1 text-base sm:text-sm"
                    :placeholder="
                      clearProwlarrApiKey
                        ? 'Will be cleared on save'
                        : prowlarrHasKey
                          ? 'Saved (leave blank to keep)'
                          : 'Encrypted at rest'
                    "
                    @input="clearProwlarrApiKey = false"
                  />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    class="size-10 shrink-0 p-0 sm:size-9"
                    :aria-label="showProwlarrKey ? 'Hide API key' : 'Show API key'"
                    @click="showProwlarrKey = !showProwlarrKey"
                  >
                    <EyeOff v-if="showProwlarrKey" class="size-4" />
                    <Eye v-else class="size-4" />
                  </Button>
                  <Button
                    v-if="prowlarrHasKey"
                    type="button"
                    size="sm"
                    :variant="clearProwlarrApiKey ? 'destructive' : 'outline'"
                    class="h-10 shrink-0 sm:h-9"
                    @click="
                      clearProwlarrApiKey = !clearProwlarrApiKey;
                      if (clearProwlarrApiKey) prowlarrApiKey = ''
                    "
                  >
                    {{ clearProwlarrApiKey ? 'Undo Clear' : 'Clear' }}
                  </Button>
                </div>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-1.5 text-sm sm:grid-cols-2">
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:min-h-8">
                <input
                  v-model="prowlarrSyncIndexers"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>Sync Indexers</span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:min-h-8">
                <input
                  v-model="prowlarrSyncClients"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>
                  Sync Download Clients
                  <span class="block text-xs text-muted-foreground">
                    qBittorrent, Transmission, Deluge, rTorrent, Blackhole, SABnzbd, NZBGet
                  </span>
                </span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:min-h-8">
                <input
                  v-model="prowlarrAutoSync"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>
                  Auto-sync daily
                  <span class="block text-xs text-muted-foreground">
                    Runs via the scheduled <code class="font-mono">prowlarr_sync</code> task.
                  </span>
                </span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:min-h-8">
                <input
                  v-model="prowlarrPruneRemoved"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>
                  Prune removed indexers
                  <span class="block text-xs text-muted-foreground">
                    Delete Prowlarr-synced indexers that no longer exist in Prowlarr.
                  </span>
                </span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:col-span-2 sm:min-h-8">
                <input
                  v-model="prowlarrAllowInsecureTls"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>
                  Allow Self-Signed TLS
                  <span class="block text-xs text-muted-foreground">
                    Applies to Prowlarr API requests as well as synced indexers and download clients.
                  </span>
                </span>
              </label>
            </div>

            <div class="flex flex-wrap items-center gap-2 pt-1">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="prowlarrBusy || !prowlarrUrl.trim()"
                @click="testProwlarr"
              >
                <Radio class="size-3.5" />
                {{ testingProwlarr ? 'Testing…' : 'Test Prowlarr' }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="prowlarrBusy || !prowlarrUrl.trim()"
                @click="saveProwlarr"
              >
                {{ savingProwlarr ? 'Saving…' : 'Save Settings' }}
              </Button>
              <Button
                size="sm"
                class="h-10 sm:h-8"
                :disabled="prowlarrBusy || Boolean(syncDisabledReason)"
                @click="syncProwlarrNow"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': syncingProwlarr }" />
                {{ syncingProwlarr ? 'Syncing…' : 'Sync Now' }}
              </Button>
              <Button
                v-if="savedProwlarrConfigured && !confirmDeleteProwlarr"
                size="sm"
                variant="outline"
                class="h-10 text-destructive hover:text-destructive sm:h-8"
                :disabled="prowlarrBusy"
                @click="confirmDeleteProwlarr = true"
              >
                <Trash2 class="size-3.5" />
                Delete Integration
              </Button>
            </div>

            <p v-if="syncDisabledReason" class="text-xs text-muted-foreground">
              {{ syncDisabledReason }}
            </p>

            <div
              v-if="confirmDeleteProwlarr"
              class="space-y-3 rounded-md border border-destructive/40 bg-destructive/10 p-3.5 text-xs"
            >
              <p class="text-destructive">
                Delete Prowlarr integration? This will remove the saved Prowlarr URL and API key.
                Native Marquee indexers and download clients always remain intact.
              </p>
              <label class="flex min-h-9 cursor-pointer items-center gap-2 text-foreground">
                <input
                  v-model="removeSyncedIndexersOnDelete"
                  type="checkbox"
                  class="size-4 rounded border-input accent-destructive"
                />
                <span>Also remove indexers synced from Prowlarr</span>
              </label>
              <div class="flex flex-wrap items-center justify-end gap-2">
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-8"
                  :disabled="deletingProwlarr"
                  @click="confirmDeleteProwlarr = false"
                >
                  Cancel
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  class="h-10 sm:h-8"
                  :disabled="deletingProwlarr"
                  @click="deleteProwlarr"
                >
                  <Trash2 class="size-3.5" />
                  {{ deletingProwlarr ? 'Deleting…' : 'Confirm Delete' }}
                </Button>
              </div>
            </div>

            <div v-if="prowlarrLastSummary" class="text-xs text-muted-foreground">
              Last sync:
              <span class="font-medium text-foreground">{{ prowlarrLastSummary }}</span>
              <span v-if="prowlarrLastSyncAt">
                ({{ new Date(prowlarrLastSyncAt).toLocaleString() }})
              </span>
            </div>

            <div
              v-if="prowlarrWarnings.length > 0"
              class="space-y-1 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-700 dark:text-amber-300"
            >
              <p v-for="(w, idx) in prowlarrWarnings" :key="idx" class="break-words">• {{ w }}</p>
            </div>
          </template>
        </CardContent>
      </Card>
    </template>

    <!-- Arr v3 Compatibility API Tab -->
    <template v-else-if="activeTab === 'arr-v3'">
      <div
        v-if="copyError"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
      >
        {{ copyError }}
      </div>

      <!-- Pull-Only Prowlarr Clarification Banner -->
      <div
        class="flex items-start gap-3 rounded-md border border-blue-500/30 bg-blue-500/5 p-3.5 text-xs text-muted-foreground"
      >
        <Info class="mt-0.5 size-4 shrink-0 text-blue-500" />
        <div class="min-w-0 space-y-1">
          <p class="font-medium text-foreground">
            Compatible with Recyclarr, Profilarr, Seerr, Bazarr &amp; Dashboard Widgets
          </p>
          <p>
            Marquee exposes Radarr &amp; Sonarr v3 endpoints for quality &amp; naming sync
            (Recyclarr / Profilarr), media requests (Overseerr / Jellyseerr / Seerr), subtitles
            (Bazarr), and dashboard widgets (Homepage / Homarr). To connect
            <strong>Prowlarr</strong>, use the <strong>Prowlarr Sync</strong> tab instead of adding
            Marquee as an app inside Prowlarr.
          </p>
        </div>
      </div>

      <!-- Supported Companion Apps & Least-Privilege Scopes -->
      <Card>
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="text-base">Supported Companion Apps &amp; Scopes</CardTitle>
          <CardDescription>
            Create a least-privilege scoped API key for each app using its preset below.
          </CardDescription>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="divide-y rounded-md border">
            <div
              v-for="app in COMPANION_APPS"
              :key="app.id"
              class="flex flex-col gap-3 p-3.5 sm:flex-row sm:items-center sm:justify-between"
            >
              <div class="min-w-0 flex-1 space-y-1">
                <p class="text-sm font-medium">{{ app.name }}</p>
                <p class="text-xs text-muted-foreground">{{ app.role }}</p>
                <div class="flex flex-wrap gap-1 pt-0.5">
                  <Badge
                    v-for="scope in app.scopes"
                    :key="scope"
                    variant="outline"
                    class="font-mono text-[11px]"
                  >
                    {{ scope }}
                  </Badge>
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-2">
                <Button as-child size="sm" variant="outline" class="h-10 sm:h-8">
                  <RouterLink :to="`/settings/security?preset=${app.id}`">
                    Create Scoped Key
                    <ArrowRight class="size-3.5" />
                  </RouterLink>
                </Button>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
        >
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <KeyRound class="size-4" />
              Radarr &amp; Sonarr v3 Endpoints
            </CardTitle>
            <CardDescription>
              Authenticate with an API key via <code class="font-mono">X-Api-Key</code> or
              <code class="font-mono">?apikey=</code>. Required scopes:
              <code class="font-mono">library.view</code> (reads) and
              <code class="font-mono">system.settings</code> (sync writes).
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button as-child size="sm" variant="outline" class="h-10 sm:h-8">
              <RouterLink to="/settings/security">
                Manage API Keys
                <ArrowRight class="size-3.5" />
              </RouterLink>
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-3 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-for="ep in arrEndpoints"
            :key="ep.id"
            class="flex items-start justify-between gap-3 rounded-md border bg-muted/20 p-3"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <p class="text-sm font-medium">{{ ep.label }}</p>
              <p class="text-xs text-muted-foreground">{{ ep.description }}</p>
              <code class="block break-all font-mono text-xs text-foreground">{{ ep.url }}</code>
            </div>
            <Button
              size="sm"
              variant="outline"
              class="h-10 shrink-0 sm:h-8"
              :aria-label="`Copy ${ep.label}`"
              @click="copyText(ep.id, ep.url)"
            >
              <Check v-if="copiedKey === ep.id" class="size-3.5 text-emerald-500" />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === ep.id ? 'Copied' : 'Copy' }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- Recyclarr Starter Snippet -->
      <Card>
        <CardHeader
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
        >
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base">Recyclarr Starter Config</CardTitle>
            <CardDescription>
              Paste into your <code class="font-mono">recyclarr.yml</code> and add a Marquee API key
              to <code class="font-mono">secrets.yml</code>.
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              @click="copyText('recyclarr-yml', recyclarrSnippet)"
            >
              <Check v-if="copiedKey === 'recyclarr-yml'" class="size-3.5 text-emerald-500" />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === 'recyclarr-yml' ? 'Copied' : 'Copy YAML' }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <pre
            class="overflow-x-auto rounded-md border bg-muted/30 p-3 font-mono text-xs text-foreground"
          >{{ recyclarrSnippet }}</pre>
        </CardContent>
      </Card>
    </template>
  </div>
</template>
