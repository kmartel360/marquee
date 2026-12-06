<script setup lang="ts">
import { ArrowRight, Check, Copy, KeyRound, Plug, Radio, RefreshCw, Trash2 } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'

interface ProwlarrConfig {
  base_url: string
  has_api_key: boolean
  sync_indexers: boolean
  sync_download_clients: boolean
  allow_insecure_tls?: boolean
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

interface ProwlarrDeleteResult {
  removed_indexers: number
}

const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Prowlarr Sync
const prowlarrUrl = ref('')
const prowlarrApiKey = ref('')
const prowlarrHasKey = ref(false)
const clearProwlarrApiKey = ref(false)
const prowlarrSyncIndexers = ref(true)
const prowlarrSyncClients = ref(true)
const prowlarrAllowInsecureTls = ref(false)
const prowlarrLastSyncAt = ref<string | null>(null)
const prowlarrLastSummary = ref<string | null>(null)
const prowlarrWarnings = ref<string[]>([])
const testingProwlarr = ref(false)
const savingProwlarr = ref(false)
const syncingProwlarr = ref(false)
const deletingProwlarr = ref(false)
const savedProwlarrConfigured = ref(false)
const confirmDeleteProwlarr = ref(false)

// Copy feedback for Arr v3 URLs
const copiedKey = ref<string | null>(null)

const appOrigin = computed(() => {
  if (typeof window === 'undefined') return ''
  return `${window.location.origin}${getBasePath()}`
})

const arrEndpoints = computed(() => [
  {
    id: 'radarr',
    label: 'Radarr v3 Base URL',
    description: 'For Recyclarr & Profilarr (Movies — Quality Profiles, Custom Formats & Definitions)',
    url: `${appOrigin.value}/radarr`,
  },
  {
    id: 'sonarr',
    label: 'Sonarr v3 Base URL',
    description: 'For Recyclarr & Profilarr (TV & Anime — Quality Profiles, Custom Formats & Definitions)',
    url: `${appOrigin.value}/sonarr`,
  },
])

async function load() {
  error.value = null
  try {
    const pw = await apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr')
    prowlarrUrl.value = pw.base_url
    prowlarrHasKey.value = pw.has_api_key
    clearProwlarrApiKey.value = false
    prowlarrSyncIndexers.value = pw.sync_indexers
    prowlarrSyncClients.value = pw.sync_download_clients
    prowlarrAllowInsecureTls.value = Boolean(pw.allow_insecure_tls)
    prowlarrLastSyncAt.value = pw.last_sync_at
    prowlarrLastSummary.value = pw.last_sync_summary
    savedProwlarrConfigured.value = Boolean(pw.base_url || pw.has_api_key || pw.last_sync_at)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load integration settings'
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
      }),
    })
    prowlarrUrl.value = saved.base_url
    prowlarrHasKey.value = saved.has_api_key
    prowlarrApiKey.value = ''
    clearProwlarrApiKey.value = false
    savedProwlarrConfigured.value = Boolean(saved.base_url || saved.has_api_key || saved.last_sync_at)
    confirmDeleteProwlarr.value = false
    notice.value = saved.has_api_key
      ? 'Prowlarr settings saved (API key encrypted at rest).'
      : 'Prowlarr settings saved.'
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
        allow_insecure_tls: prowlarrAllowInsecureTls.value,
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
        allow_insecure_tls: prowlarrAllowInsecureTls.value,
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
    const res = await apiFetch<ProwlarrDeleteResult>('/api/v1/indexers/prowlarr', {
      method: 'DELETE',
    })
    prowlarrUrl.value = ''
    prowlarrApiKey.value = ''
    prowlarrHasKey.value = false
    clearProwlarrApiKey.value = false
    prowlarrSyncIndexers.value = true
    prowlarrSyncClients.value = true
    prowlarrAllowInsecureTls.value = false
    prowlarrLastSyncAt.value = null
    prowlarrLastSummary.value = null
    prowlarrWarnings.value = []
    savedProwlarrConfigured.value = false
    confirmDeleteProwlarr.value = false
    notice.value =
      res.removed_indexers > 0
        ? `Prowlarr integration deleted and removed ${res.removed_indexers} synced indexer${res.removed_indexers === 1 ? '' : 's'}.`
        : 'Prowlarr integration deleted.'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete Prowlarr integration'
  } finally {
    deletingProwlarr.value = false
  }
}

async function copyUrl(id: string, url: string) {
  try {
    await navigator.clipboard.writeText(url)
    copiedKey.value = id
    setTimeout(() => {
      if (copiedKey.value === id) copiedKey.value = null
    }, 2000)
  } catch {
    error.value = 'Unable to copy to clipboard.'
  }
}

onMounted(load)
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-300"
    >
      {{ notice }}
    </div>

    <!-- Prowlarr Sync Card -->
    <Card>
      <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <Plug class="size-4" />
            Prowlarr Sync
            <Badge v-if="prowlarrHasKey && prowlarrUrl" variant="success">Connected</Badge>
          </CardTitle>
          <CardDescription>
            Pull configured Newznab/Torznab indexers and supported download clients directly from an existing Prowlarr instance.
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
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
            <div class="flex items-center gap-2">
              <Input
                id="prowlarr-api-key"
                v-model="prowlarrApiKey"
                type="password"
                class="text-base sm:text-sm"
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
                v-if="prowlarrHasKey"
                type="button"
                size="sm"
                :variant="clearProwlarrApiKey ? 'destructive' : 'outline'"
                class="shrink-0"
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

        <div class="flex flex-wrap items-center gap-5 text-sm sm:text-xs">
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="prowlarrSyncIndexers" type="checkbox" class="accent-primary" />
            <span>Sync Indexers</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="prowlarrSyncClients" type="checkbox" class="accent-primary" />
            <span>Sync Download Clients (qBittorrent, Transmission, Deluge, rTorrent, Blackhole, SABnzbd, NZBGet)</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="prowlarrAllowInsecureTls" type="checkbox" class="accent-primary" />
            <span>Allow Self-Signed TLS</span>
          </label>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            :disabled="testingProwlarr || !prowlarrUrl.trim()"
            @click="testProwlarr"
          >
            <Radio class="size-3.5" />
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
            :disabled="syncingProwlarr || deletingProwlarr || !prowlarrUrl.trim() || (!prowlarrHasKey && !prowlarrApiKey.trim())"
            @click="syncProwlarrNow"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': syncingProwlarr }" />
            {{ syncingProwlarr ? 'Syncing…' : 'Sync Now' }}
          </Button>
          <Button
            v-if="savedProwlarrConfigured && !confirmDeleteProwlarr"
            size="sm"
            variant="outline"
            class="text-destructive hover:text-destructive"
            :disabled="deletingProwlarr || syncingProwlarr"
            @click="confirmDeleteProwlarr = true"
          >
            <Trash2 class="size-3.5" />
            Delete Integration
          </Button>
        </div>

        <div
          v-if="confirmDeleteProwlarr"
          class="flex flex-col gap-3 rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs sm:flex-row sm:items-center sm:justify-between"
        >
          <p class="text-destructive">
            Delete Prowlarr integration? This will remove the saved Prowlarr URL, API key, and all indexers synced from Prowlarr. Native Marquee indexers and download clients will remain intact.
          </p>
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="ghost"
              :disabled="deletingProwlarr"
              @click="confirmDeleteProwlarr = false"
            >
              Cancel
            </Button>
            <Button
              size="sm"
              variant="destructive"
              :disabled="deletingProwlarr"
              @click="deleteProwlarr"
            >
              <Trash2 class="size-3.5" />
              {{ deletingProwlarr ? 'Deleting…' : 'Confirm Delete' }}
            </Button>
          </div>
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

    <!-- Arr v3 Compatibility Layer -->
    <Card>
      <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <KeyRound class="size-4" />
            Radarr &amp; Sonarr v3 Compatibility API
          </CardTitle>
          <CardDescription>
            Connect external quality sync tools like Recyclarr and Profilarr using Marquee's Radarr/Sonarr v3 compatibility endpoints (system status, custom formats, quality profiles, and quality definitions) with an API key.
          </CardDescription>
        </div>
        <Button as-child size="sm" variant="outline" class="shrink-0">
          <RouterLink to="/settings/security">
            Manage API Keys
            <ArrowRight class="size-3.5" />
          </RouterLink>
        </Button>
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
            class="shrink-0"
            :aria-label="`Copy ${ep.label}`"
            @click="copyUrl(ep.id, ep.url)"
          >
            <Check v-if="copiedKey === ep.id" class="size-3.5 text-emerald-400" />
            <Copy v-else class="size-3.5" />
            {{ copiedKey === ep.id ? 'Copied' : 'Copy' }}
          </Button>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
