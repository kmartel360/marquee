<script setup lang="ts">
import {
  Check,
  Copy,
  Download,
  ExternalLink,
  Key,
  Plus,
  RefreshCw,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import type { CatalogProfileEntry, SyncSource, SyncSummary } from '@/lib/quality'
import { useAuthStore } from '@/stores/auth'

const props = defineProps<{
  syncSources: SyncSource[]
}>()

const emit = defineEmits<{
  reload: []
  notify: [message: string]
  error: [message: string]
}>()

const auth = useAuthStore()

// External Profilarr / Recyclarr URLs & inline scoped API key generator
const origin = computed(() =>
  typeof window !== 'undefined' ? `${window.location.origin}${getBasePath()}` : 'http://marquee:9898',
)
const radarrUrl = computed(() => `${origin.value}/radarr`)
const sonarrUrl = computed(() => `${origin.value}/sonarr`)
const copiedKey = ref<string | null>(null)

const quickKeyName = ref('Profilarr')
const generatingKey = ref(false)
const generatedRawKey = ref<string | null>(null)
const generatedKeyName = ref<string>('')

async function copyUrl(key: string, value: string) {
  const ok = await copyToClipboard(value)
  if (ok) {
    copiedKey.value = key
    setTimeout(() => {
      if (copiedKey.value === key) copiedKey.value = null
    }, 1800)
  } else {
    emit('error', 'Could not copy to clipboard — please select and copy manually.')
  }
}

async function generateScopedApiKey() {
  const name = quickKeyName.value.trim() || 'Profilarr'
  const desiredScopes = ['library.view', 'system.settings']
  const userPerms = auth.user?.permissions ?? []
  const scopes = userPerms.length > 0 ? desiredScopes.filter((p) => userPerms.includes(p)) : desiredScopes

  generatingKey.value = true
  try {
    const res = await apiFetch<{ key: { id: string; name: string }; raw_key: string }>(
      '/api/v1/security/api-keys',
      {
        method: 'POST',
        body: JSON.stringify({ name, scopes: scopes.length > 0 ? scopes : null }),
      },
    )
    generatedRawKey.value = res.raw_key
    generatedKeyName.value = res.key.name
    emit('notify', `Created scoped API key "${res.key.name}" for Profilarr / Recyclarr.`)
  } catch (err) {
    emit('error', err instanceof ApiError ? err.displayMessage() : 'Failed to create API key')
  } finally {
    generatingKey.value = false
  }
}

// Native Community Catalog (TRaSH Guides & Profilarr/Dictionarry)
const catalogKind = ref<'profilarr' | 'trash'>('profilarr')
const catalogRepoUrl = ref('https://github.com/Dictionarry-Hub/database')
const catalogBranch = ref('main')
const catalogMediaType = ref('movies')
const catalogLoading = ref(false)
const catalogImporting = ref(false)
const catalogEntries = ref<CatalogProfileEntry[]>([])
const selectedUrls = ref<string[]>([])

function selectEcosystem(kind: 'profilarr' | 'trash') {
  catalogKind.value = kind
  catalogEntries.value = []
  selectedUrls.value = []
  if (kind === 'profilarr') {
    catalogRepoUrl.value = 'https://github.com/Dictionarry-Hub/database'
    catalogBranch.value = 'main'
  } else {
    catalogRepoUrl.value = 'https://github.com/TRaSH-Guides/Guides'
    catalogBranch.value = 'master'
  }
}

async function loadCatalog() {
  catalogLoading.value = true
  try {
    const entries = await apiFetch<CatalogProfileEntry[]>('/api/v1/quality/catalog', {
      method: 'POST',
      body: JSON.stringify({
        kind: catalogKind.value,
        repo_url: catalogRepoUrl.value.trim(),
        branch: catalogBranch.value.trim() || 'main',
        media_type: catalogMediaType.value,
      }),
    })
    catalogEntries.value = entries
    selectedUrls.value = []
    if (!entries.length) {
      emit('notify', 'No profiles found in that repository path.')
    }
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to load community catalog')
  } finally {
    catalogLoading.value = false
  }
}

function toggleCatalogUrl(url: string) {
  if (selectedUrls.value.includes(url)) {
    selectedUrls.value = selectedUrls.value.filter((u) => u !== url)
  } else {
    selectedUrls.value = [...selectedUrls.value, url]
  }
}

function selectAllCatalog() {
  selectedUrls.value = catalogEntries.value.map((e) => e.download_url)
}

async function importSelected() {
  if (!selectedUrls.value.length) return
  catalogImporting.value = true
  try {
    const res = await apiFetch<SyncSummary>('/api/v1/quality/catalog/import', {
      method: 'POST',
      body: JSON.stringify({
        kind: catalogKind.value,
        repo_url: catalogRepoUrl.value.trim(),
        branch: catalogBranch.value.trim() || 'main',
        media_type: catalogMediaType.value,
        selected_urls: selectedUrls.value,
      }),
    })
    emit(
      'notify',
      `Imported ${res.profiles_synced} profile(s) and ${res.formats_synced} custom format(s) from ${res.kind}.`,
    )
    selectedUrls.value = []
    emit('reload')
    await loadCatalog()
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Catalog import failed')
  } finally {
    catalogImporting.value = false
  }
}

// Saved Sync Sources
const syncName = ref('Dictionarry (Profilarr)')
const syncKind = ref<'profilarr' | 'trash'>('profilarr')
const syncRepoUrl = ref('https://github.com/Dictionarry-Hub/database')
const syncBranch = ref('main')
const syncMediaType = ref('movies')
const syncingId = ref<string | null>(null)

function onSyncKindChange() {
  if (syncKind.value === 'profilarr') {
    if (syncRepoUrl.value === 'https://github.com/TRaSH-Guides/Guides' || !syncRepoUrl.value.trim()) {
      syncRepoUrl.value = 'https://github.com/Dictionarry-Hub/database'
    }
    if (syncName.value === 'TRaSH Guides' || !syncName.value.trim()) {
      syncName.value = 'Dictionarry (Profilarr)'
    }
    if (syncBranch.value === 'master' || !syncBranch.value.trim()) {
      syncBranch.value = 'main'
    }
  } else {
    if (syncRepoUrl.value === 'https://github.com/Dictionarry-Hub/database' || !syncRepoUrl.value.trim()) {
      syncRepoUrl.value = 'https://github.com/TRaSH-Guides/Guides'
    }
    if (syncName.value === 'Dictionarry (Profilarr)' || !syncName.value.trim()) {
      syncName.value = 'TRaSH Guides'
    }
    if (syncBranch.value === 'main' || !syncBranch.value.trim()) {
      syncBranch.value = 'master'
    }
  }
}

async function addSyncSource() {
  try {
    await apiFetch('/api/v1/quality/sync/sources', {
      method: 'POST',
      body: JSON.stringify({
        name: syncName.value.trim(),
        kind: syncKind.value,
        repo_url: syncRepoUrl.value.trim(),
        branch: syncBranch.value.trim() || 'main',
        media_type: syncMediaType.value,
      }),
    })
    emit('notify', 'Added sync source.')
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to add sync source')
  }
}

async function triggerSync(id: string) {
  syncingId.value = id
  try {
    const res = await apiFetch<SyncSummary>(`/api/v1/quality/sync/sources/${id}/run`, {
      method: 'POST',
    })
    emit('notify', `Synced ${res.profiles_synced} profile(s) and ${res.formats_synced} format(s).`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Sync failed')
  } finally {
    syncingId.value = null
  }
}

const togglingId = ref<string | null>(null)

async function toggleSyncSource(id: string, enabled: boolean) {
  togglingId.value = id
  try {
    await apiFetch(`/api/v1/quality/sync/sources/${id}`, {
      method: 'PATCH',
      body: JSON.stringify({ enabled }),
    })
    emit('notify', enabled ? 'Auto-sync enabled for repository.' : 'Auto-sync paused for repository.')
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to update sync source')
  } finally {
    togglingId.value = null
  }
}

async function deleteSyncSource(id: string) {
  try {
    await apiFetch(`/api/v1/quality/sync/sources/${id}`, { method: 'DELETE' })
    emit('notify', 'Removed sync source.')
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to remove sync source')
  }
}

// Direct Paste Import
const importKind = ref<'profilarr' | 'trash'>('profilarr')
const importMediaType = ref('movies')
const importPayload = ref('')
const importing = ref(false)

async function importRaw() {
  if (!importPayload.value.trim()) return
  importing.value = true
  try {
    const res = await apiFetch<SyncSummary>('/api/v1/quality/import', {
      method: 'POST',
      body: JSON.stringify({
        kind: importKind.value,
        media_type: importMediaType.value,
        payload: importPayload.value,
      }),
    })
    importPayload.value = ''
    emit('notify', `Imported ${res.profiles_synced} profile(s) and ${res.formats_synced} format(s).`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Direct import failed')
  } finally {
    importing.value = false
  }
}
</script>

<template>
  <div class="space-y-5">
    <!-- External Profilarr / Recyclarr Connection Card -->
    <Card class="border-primary/30">
      <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              Connect External Profilarr / Recyclarr
              <Badge class="text-[10px]">/api/v3 Ready</Badge>
            </CardTitle>
            <CardDescription>
              Already running a Profilarr or Recyclarr container? Point it at the URLs below and generate a scoped API key right here (or manage existing keys in
              <strong>Settings → Security &amp; Audit</strong>).
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-3 text-xs">
            <RouterLink
              to="/settings/integrations"
              class="inline-flex items-center gap-1 text-muted-foreground hover:text-foreground hover:underline"
            >
              External Apps &amp; YAML
              <ExternalLink class="size-3" />
            </RouterLink>
            <RouterLink
              to="/settings/security?preset=profilarr"
              class="inline-flex items-center gap-1 text-primary hover:underline"
            >
              Manage API Keys
              <ExternalLink class="size-3" />
            </RouterLink>
          </div>
        </div>
      </CardHeader>
      <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
        <div class="grid gap-3 sm:grid-cols-2">
          <div class="min-w-0 space-y-1.5 rounded-lg border border-border bg-muted/20 p-3">
            <div class="flex items-center justify-between gap-2">
              <span class="text-xs font-semibold">Movies (Connect as Radarr)</span>
              <Badge variant="outline" class="shrink-0 text-[10px]">Radarr v3</Badge>
            </div>
            <div class="flex items-center gap-2">
              <code class="min-w-0 flex-1 truncate rounded border border-border bg-background px-2 py-1.5 font-mono text-xs">
                {{ radarrUrl }}
              </code>
              <Button
                size="icon"
                variant="outline"
                class="size-10 sm:size-8 shrink-0"
                title="Copy Radarr v3 URL"
                aria-label="Copy Radarr v3 URL"
                @click="copyUrl('radarr', radarrUrl)"
              >
                <Check v-if="copiedKey === 'radarr'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
              </Button>
            </div>
          </div>

          <div class="min-w-0 space-y-1.5 rounded-lg border border-border bg-muted/20 p-3">
            <div class="flex items-center justify-between gap-2">
              <span class="text-xs font-semibold">TV Shows (Connect as Sonarr)</span>
              <Badge variant="outline" class="shrink-0 text-[10px]">Sonarr v3</Badge>
            </div>
            <div class="flex items-center gap-2">
              <code class="min-w-0 flex-1 truncate rounded border border-border bg-background px-2 py-1.5 font-mono text-xs">
                {{ sonarrUrl }}
              </code>
              <Button
                size="icon"
                variant="outline"
                class="size-10 sm:size-8 shrink-0"
                title="Copy Sonarr v3 URL"
                aria-label="Copy Sonarr v3 URL"
                @click="copyUrl('sonarr', sonarrUrl)"
              >
                <Check v-if="copiedKey === 'sonarr'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
              </Button>
            </div>
          </div>
        </div>

        <!-- Inline Scoped API Key Generator -->
        <div class="space-y-3 rounded-lg border border-border bg-muted/20 p-3">
          <div class="flex flex-col gap-2 sm:flex-row sm:items-end">
            <div class="min-w-0 flex-1 space-y-1">
              <Label for="profilarr-quick-key-name" class="text-xs">
                Quick-Create Scoped API Key
                <span class="font-normal text-muted-foreground">
                  (scopes: <code class="font-mono">library.view</code>, <code class="font-mono">system.settings</code>)
                </span>
              </Label>
              <Input
                id="profilarr-quick-key-name"
                v-model="quickKeyName"
                placeholder="Profilarr"
                class="h-10 sm:h-8 text-base sm:text-sm"
                @keydown.enter.prevent="generateScopedApiKey"
              />
            </div>
            <Button
              type="button"
              size="sm"
              class="h-10 sm:h-8 shrink-0"
              :disabled="generatingKey"
              @click="generateScopedApiKey"
            >
              <Key class="size-3.5" />
              {{ generatingKey ? 'Generating…' : 'Generate API Key' }}
            </Button>
          </div>

          <!-- One-time API key reveal -->
          <div
            v-if="generatedRawKey"
            role="status"
            class="space-y-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-xs"
          >
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0">
                <p class="font-semibold text-emerald-700 dark:text-emerald-300">
                  API key “{{ generatedKeyName }}” created — copy it now
                </p>
                <p class="text-muted-foreground">
                  For security, this key is only shown once. You can revoke it anytime in Settings → Security &amp; Audit.
                </p>
              </div>
              <Button
                size="icon"
                variant="ghost"
                class="size-8 shrink-0"
                aria-label="Dismiss generated API key"
                @click="generatedRawKey = null"
              >
                <X class="size-3.5" />
              </Button>
            </div>
            <div class="flex items-center gap-2">
              <code class="min-w-0 flex-1 break-all rounded border border-border bg-background px-2.5 py-1.5 font-mono text-xs select-all">
                {{ generatedRawKey }}
              </code>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 shrink-0"
                @click="copyUrl('api-key', generatedRawKey)"
              >
                <Check v-if="copiedKey === 'api-key'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
                {{ copiedKey === 'api-key' ? 'Copied' : 'Copy' }}
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Native Community Catalog (Zero-Container Sync) -->
    <Card>
      <CardHeader class="pb-3">
        <CardTitle class="text-base">Community Profile Catalog (Built-In Sync)</CardTitle>
        <CardDescription>
          Pull profiles directly from <strong>Profilarr (Dictionarry)</strong> or <strong>TRaSH Guides</strong> without running any external container. Select as many profiles as you want—Marquee only imports the Custom Formats they need.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap gap-2">
          <Button
            size="sm"
            :variant="catalogKind === 'profilarr' ? 'default' : 'outline'"
            @click="selectEcosystem('profilarr')"
          >
            Profilarr / Dictionarry (YAML)
          </Button>
          <Button
            size="sm"
            :variant="catalogKind === 'trash' ? 'default' : 'outline'"
            @click="selectEcosystem('trash')"
          >
            TRaSH Guides (JSON)
          </Button>
        </div>

        <div class="grid gap-3 sm:grid-cols-12 items-end">
          <div class="sm:col-span-6 space-y-1">
            <Label class="text-xs">Repository URL</Label>
            <Input v-model="catalogRepoUrl" class="text-base sm:text-xs font-mono" />
          </div>
          <div class="sm:col-span-2 space-y-1">
            <Label class="text-xs">Branch</Label>
            <Input v-model="catalogBranch" class="text-base sm:text-xs font-mono" />
          </div>
          <div class="sm:col-span-2 space-y-1">
            <Label class="text-xs">Media Type</Label>
            <select
              v-model="catalogMediaType"
              class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="anime">Anime</option>
            </select>
          </div>
          <div class="sm:col-span-2">
            <Button size="sm" class="w-full" :disabled="catalogLoading" @click="loadCatalog">
              <RefreshCw class="mr-1.5 h-3.5 w-3.5" :class="{ 'animate-spin': catalogLoading }" />
              Browse
            </Button>
          </div>
        </div>

        <!-- Catalog Results -->
        <div v-if="catalogEntries.length" class="space-y-3 pt-2 border-t border-border">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-xs text-muted-foreground">
              Found {{ catalogEntries.length }} profile(s) · {{ selectedUrls.length }} selected
            </span>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="ghost" class="h-7 text-xs" @click="selectAllCatalog">
                Select All
              </Button>
              <Button
                size="sm"
                class="h-7 text-xs"
                :disabled="!selectedUrls.length || catalogImporting"
                @click="importSelected"
              >
                <Download class="mr-1.5 h-3.5 w-3.5" />
                Import Selected ({{ selectedUrls.length }})
              </Button>
            </div>
          </div>

          <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3 max-h-80 overflow-y-auto pr-1">
            <label
              v-for="entry in catalogEntries"
              :key="entry.download_url"
              class="flex items-center justify-between gap-2 rounded-lg border p-2.5 cursor-pointer transition-colors"
              :class="
                selectedUrls.includes(entry.download_url)
                  ? 'border-primary bg-primary/5'
                  : 'border-border hover:border-muted-foreground/50'
              "
            >
              <div class="flex items-center gap-2 min-w-0">
                <input
                  type="checkbox"
                  :checked="selectedUrls.includes(entry.download_url)"
                  class="accent-primary"
                  @change="toggleCatalogUrl(entry.download_url)"
                />
                <span class="text-xs font-medium truncate">{{ entry.name }}</span>
              </div>
              <Badge v-if="entry.already_imported" variant="secondary" class="text-[10px] shrink-0">
                Imported
              </Badge>
            </label>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Saved Auto-Sync Sources & Direct Paste -->
    <div class="grid gap-5 lg:grid-cols-2">
      <Card>
        <CardHeader class="pb-3">
          <CardTitle class="text-sm">Saved Sync Repositories</CardTitle>
          <CardDescription class="text-xs">
            Save a TRaSH or Profilarr Git repo to re-sync all profiles with one click.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <div class="grid gap-2 sm:grid-cols-2">
            <Input v-model="syncName" placeholder="Source name" class="h-9 sm:h-8 text-base sm:text-xs" />
            <select
              v-model="syncKind"
              class="flex h-9 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
              @change="onSyncKindChange"
            >
              <option value="profilarr">Profilarr / Dictionarry</option>
              <option value="trash">TRaSH Guides</option>
            </select>
            <Input
              v-model="syncRepoUrl"
              placeholder="GitHub repo URL"
              class="h-9 sm:h-8 text-base sm:text-xs font-mono sm:col-span-2"
            />
            <Input
              v-model="syncBranch"
              placeholder="Branch (e.g. main or master)"
              class="h-9 sm:h-8 text-base sm:text-xs font-mono"
            />
            <select
              v-model="syncMediaType"
              class="flex h-9 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="anime">Anime</option>
            </select>
          </div>
          <Button size="sm" variant="outline" @click="addSyncSource">
            <Plus class="mr-1.5 h-3.5 w-3.5" />
            Save Repository
          </Button>

          <div v-if="props.syncSources.length" class="space-y-2 pt-2 border-t border-border">
            <div
              v-for="s in props.syncSources"
              :key="s.id"
              class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border p-2.5"
              :class="{ 'opacity-65': !s.enabled }"
            >
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-xs font-medium truncate">{{ s.name }}</span>
                  <Badge variant="outline" class="text-[10px] font-mono">{{ s.branch }}</Badge>
                  <Badge variant="secondary" class="text-[10px] uppercase">{{ s.media_type }}</Badge>
                  <Badge v-if="!s.enabled" variant="outline" class="text-[10px] uppercase text-muted-foreground">
                    Paused
                  </Badge>
                </div>
                <div class="text-[11px] text-muted-foreground truncate">
                  {{ s.last_status ?? 'Never synced' }}
                </div>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <Button
                  size="sm"
                  variant="outline"
                  class="h-7 px-2 text-xs"
                  :disabled="togglingId === s.id"
                  @click="toggleSyncSource(s.id, !s.enabled)"
                >
                  {{ s.enabled ? 'Pause' : 'Enable' }}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-7 px-2 text-xs"
                  aria-label="Sync repository now"
                  :disabled="syncingId === s.id"
                  @click="triggerSync(s.id)"
                >
                  <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': syncingId === s.id }" />
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-7 px-2 text-destructive"
                  aria-label="Delete sync repository"
                  @click="deleteSyncSource(s.id)"
                >
                  <Trash2 class="h-3 w-3" />
                </Button>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader class="pb-3">
          <CardTitle class="text-sm">Direct YAML / JSON Import</CardTitle>
          <CardDescription class="text-xs">
            Paste any single Profilarr YAML or TRaSH JSON profile or custom format.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-2.5">
          <div class="flex gap-2">
            <select
              v-model="importKind"
              class="flex h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="profilarr">Profilarr YAML</option>
              <option value="trash">TRaSH JSON</option>
            </select>
            <select
              v-model="importMediaType"
              class="flex h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="any">Any</option>
            </select>
          </div>
          <textarea
            v-model="importPayload"
            rows="4"
            placeholder="Paste Profilarr YAML or TRaSH JSON here..."
            class="w-full rounded-md border border-input bg-background p-2 text-base sm:text-xs font-mono"
          />
          <Button size="sm" :disabled="importing || !importPayload.trim()" @click="importRaw">
            <Upload class="mr-1.5 h-3.5 w-3.5" />
            Import Payload
          </Button>
        </CardContent>
      </Card>
    </div>
  </div>
</template>
