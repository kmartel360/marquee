<script setup lang="ts">
import {
  Check,
  Copy,
  Download,
  ExternalLink,
  Key,
  Plus,
  RefreshCw,
  ShieldAlert,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { formatDateTime } from '@/lib/format'
import type { BadGroupsFeed, CatalogProfileEntry, SyncSource, SyncSummary } from '@/lib/quality'
import { useAuthStore } from '@/stores/auth'

const { t, locale } = useI18n()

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
    emit('error', t('qualityCommunity.copyFailed'))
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
    emit('notify', t('qualityCommunity.createdKeyNotice', { name: res.key.name }))
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.createKeyFailed'))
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
      emit('notify', t('qualityCommunity.noProfilesFound'))
    }
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.loadCatalogFailed'))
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
      t('qualityCommunity.importedCatalogNotice', {
        profiles: res.profiles_synced,
        formats: res.formats_synced,
        kind: res.kind,
      }),
    )
    selectedUrls.value = []
    emit('reload')
    await loadCatalog()
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.importCatalogFailed'))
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

// Community Bad Groups Feed
const badGroupsFeed = ref<BadGroupsFeed | null>(null)
const badGroupsSource = ref<'trash' | 'dictionarry' | 'both' | 'custom'>('trash')
const badGroupsCustomUrl = ref('')
const savingBadGroups = ref(false)
const refreshingBadGroups = ref(false)
const showBadGroupsList = ref(false)

async function loadBadGroupsFeed() {
  try {
    const feed = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups')
    badGroupsFeed.value = feed
    badGroupsSource.value =
      feed.source === 'dictionarry' || feed.source === 'both' || feed.source === 'custom'
        ? feed.source
        : 'trash'
    badGroupsCustomUrl.value = feed.custom_url ?? ''
  } catch {
    // Non-fatal
  }
}

async function saveBadGroupsFeed() {
  savingBadGroups.value = true
  try {
    const updated = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups', {
      method: 'PUT',
      body: JSON.stringify({
        source: badGroupsSource.value,
        custom_url: badGroupsSource.value === 'custom' ? badGroupsCustomUrl.value.trim() || null : null,
        refresh: true,
      }),
    })
    badGroupsFeed.value = updated
    emit('notify', t('qualityCommunity.badGroupsSavedNotice', { count: updated.groups.length }))
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.badGroupsSaveFailed'))
  } finally {
    savingBadGroups.value = false
  }
}

async function refreshBadGroupsNow() {
  refreshingBadGroups.value = true
  try {
    const updated = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups/refresh', {
      method: 'POST',
    })
    badGroupsFeed.value = updated
    emit('notify', t('qualityCommunity.badGroupsRefreshedNotice', { count: updated.groups.length }))
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.badGroupsRefreshFailed'))
  } finally {
    refreshingBadGroups.value = false
  }
}

onMounted(() => {
  void loadBadGroupsFeed()
})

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
    emit('notify', t('qualityCommunity.addedSyncSource'))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.addSyncSourceFailed'))
  }
}

async function triggerSync(id: string) {
  syncingId.value = id
  try {
    const res = await apiFetch<SyncSummary>(`/api/v1/quality/sync/sources/${id}/run`, {
      method: 'POST',
    })
    emit(
      'notify',
      t('qualityCommunity.syncedNotice', {
        profiles: res.profiles_synced,
        formats: res.formats_synced,
      }),
    )
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.syncFailed'))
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
    emit(
      'notify',
      enabled ? t('qualityCommunity.autoSyncEnabled') : t('qualityCommunity.autoSyncPaused'),
    )
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.updateSyncSourceFailed'))
  } finally {
    togglingId.value = null
  }
}

async function deleteSyncSource(id: string) {
  try {
    await apiFetch(`/api/v1/quality/sync/sources/${id}`, { method: 'DELETE' })
    emit('notify', t('qualityCommunity.removedSyncSource'))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.removeSyncSourceFailed'))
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
    emit(
      'notify',
      t('qualityCommunity.importedRawNotice', {
        profiles: res.profiles_synced,
        formats: res.formats_synced,
      }),
    )
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityCommunity.importRawFailed'))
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
              {{ t('qualityCommunity.externalTitle') }}
              <Badge class="text-[10px]">{{ t('qualityCommunity.externalBadge') }}</Badge>
            </CardTitle>
            <CardDescription>
              {{ t('qualityCommunity.externalDescPrefix') }}
              <strong>{{ t('qualityCommunity.externalDescSecurity') }}</strong>{{ t('qualityCommunity.externalDescSuffix') }}
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-3 text-xs">
            <RouterLink
              to="/settings/integrations"
              class="inline-flex items-center gap-1 text-muted-foreground hover:text-foreground hover:underline"
            >
              {{ t('qualityCommunity.externalAppsLink') }}
              <ExternalLink class="size-3" />
            </RouterLink>
            <RouterLink
              to="/settings/security?preset=profilarr"
              class="inline-flex items-center gap-1 text-primary hover:underline"
            >
              {{ t('qualityCommunity.manageApiKeysLink') }}
              <ExternalLink class="size-3" />
            </RouterLink>
          </div>
        </div>
      </CardHeader>
      <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
        <div class="grid gap-3 sm:grid-cols-2">
          <div class="min-w-0 space-y-1.5 rounded-lg border border-border bg-muted/20 p-3">
            <div class="flex items-center justify-between gap-2">
              <span class="text-xs font-semibold">{{ t('qualityCommunity.moviesAsRadarr') }}</span>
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
                :title="t('qualityCommunity.copyRadarrUrl')"
                :aria-label="t('qualityCommunity.copyRadarrUrl')"
                @click="copyUrl('radarr', radarrUrl)"
              >
                <Check v-if="copiedKey === 'radarr'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
              </Button>
            </div>
          </div>

          <div class="min-w-0 space-y-1.5 rounded-lg border border-border bg-muted/20 p-3">
            <div class="flex items-center justify-between gap-2">
              <span class="text-xs font-semibold">{{ t('qualityCommunity.tvAsSonarr') }}</span>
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
                :title="t('qualityCommunity.copySonarrUrl')"
                :aria-label="t('qualityCommunity.copySonarrUrl')"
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
                {{ t('qualityCommunity.quickCreateKeyLabel') }}
                <span class="font-normal text-muted-foreground">
                  ({{ t('qualityCommunity.scopesLabel') }} <code class="font-mono">library.view</code>, <code class="font-mono">system.settings</code>)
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
              {{ generatingKey ? t('qualityCommunity.generating') : t('qualityCommunity.generateApiKey') }}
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
                  {{ t('qualityCommunity.keyCreatedTitle', { name: generatedKeyName }) }}
                </p>
                <p class="text-muted-foreground">
                  {{ t('qualityCommunity.keyCreatedHint') }}
                </p>
              </div>
              <Button
                size="icon"
                variant="ghost"
                class="size-8 shrink-0"
                :aria-label="t('qualityCommunity.dismissKeyAria')"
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
                {{ copiedKey === 'api-key' ? t('qualityCommunity.copied') : t('qualityCommunity.copy') }}
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Native Community Catalog (Zero-Container Sync) -->
    <Card>
      <CardHeader class="pb-3">
        <CardTitle class="text-base">{{ t('qualityCommunity.catalogTitle') }}</CardTitle>
        <CardDescription>
          {{ t('qualityCommunity.catalogDescPrefix') }} <strong>Profilarr (Dictionarry)</strong> {{ t('qualityCommunity.catalogDescOr') }} <strong>TRaSH Guides</strong> {{ t('qualityCommunity.catalogDescSuffix') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap gap-2">
          <Button
            size="sm"
            :variant="catalogKind === 'profilarr' ? 'default' : 'outline'"
            @click="selectEcosystem('profilarr')"
          >
            {{ t('qualityCommunity.profilarrYaml') }}
          </Button>
          <Button
            size="sm"
            :variant="catalogKind === 'trash' ? 'default' : 'outline'"
            @click="selectEcosystem('trash')"
          >
            {{ t('qualityCommunity.trashJson') }}
          </Button>
        </div>

        <div class="grid gap-3 sm:grid-cols-12 items-end">
          <div class="sm:col-span-6 space-y-1">
            <Label class="text-xs">{{ t('qualityCommunity.repoUrl') }}</Label>
            <Input v-model="catalogRepoUrl" class="text-base sm:text-xs font-mono" />
          </div>
          <div class="sm:col-span-2 space-y-1">
            <Label class="text-xs">{{ t('qualityCommunity.branch') }}</Label>
            <Input v-model="catalogBranch" class="text-base sm:text-xs font-mono" />
          </div>
          <div class="sm:col-span-2 space-y-1">
            <Label class="text-xs">{{ t('qualityCommunity.mediaType') }}</Label>
            <select
              v-model="catalogMediaType"
              class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="movies">{{ t('common.movies') }}</option>
              <option value="tv">{{ t('common.tvShows') }}</option>
              <option value="anime">{{ t('common.anime') }}</option>
            </select>
          </div>
          <div class="sm:col-span-2">
            <Button size="sm" class="w-full" :disabled="catalogLoading" @click="loadCatalog">
              <RefreshCw class="mr-1.5 h-3.5 w-3.5" :class="{ 'animate-spin': catalogLoading }" />
              {{ t('qualityCommunity.browse') }}
            </Button>
          </div>
        </div>

        <!-- Catalog Results -->
        <div v-if="catalogEntries.length" class="space-y-3 pt-2 border-t border-border">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-xs text-muted-foreground">
              {{ t('qualityCommunity.foundProfilesSummary', { total: catalogEntries.length, selected: selectedUrls.length }) }}
            </span>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="ghost" class="h-7 text-xs" @click="selectAllCatalog">
                {{ t('qualityCommunity.selectAll') }}
              </Button>
              <Button
                size="sm"
                class="h-7 text-xs"
                :disabled="!selectedUrls.length || catalogImporting"
                @click="importSelected"
              >
                <Download class="mr-1.5 h-3.5 w-3.5" />
                {{ t('qualityCommunity.importSelected', { count: selectedUrls.length }) }}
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
                {{ t('qualityCommunity.importedBadge') }}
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
          <CardTitle class="text-sm">{{ t('qualityCommunity.savedReposTitle') }}</CardTitle>
          <CardDescription class="text-xs">
            {{ t('qualityCommunity.savedReposDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <div class="grid gap-2 sm:grid-cols-2">
            <Input v-model="syncName" :placeholder="t('qualityCommunity.sourceNamePlaceholder')" class="h-9 sm:h-8 text-base sm:text-xs" />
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
              :placeholder="t('qualityCommunity.repoUrlPlaceholder')"
              class="h-9 sm:h-8 text-base sm:text-xs font-mono sm:col-span-2"
            />
            <Input
              v-model="syncBranch"
              :placeholder="t('qualityCommunity.branchPlaceholder')"
              class="h-9 sm:h-8 text-base sm:text-xs font-mono"
            />
            <select
              v-model="syncMediaType"
              class="flex h-9 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option value="movies">{{ t('common.movies') }}</option>
              <option value="tv">{{ t('common.tvShows') }}</option>
              <option value="anime">{{ t('common.anime') }}</option>
            </select>
          </div>
          <Button size="sm" variant="outline" @click="addSyncSource">
            <Plus class="mr-1.5 h-3.5 w-3.5" />
            {{ t('qualityCommunity.saveRepository') }}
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
                    {{ t('qualityCommunity.pausedBadge') }}
                  </Badge>
                </div>
                <div class="text-[11px] text-muted-foreground truncate">
                  {{ s.last_status ?? t('qualityCommunity.neverSynced') }}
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
                  {{ s.enabled ? t('qualityCommunity.pause') : t('qualityCommunity.enable') }}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-7 px-2 text-xs"
                  :aria-label="t('qualityCommunity.syncNowAria')"
                  :disabled="syncingId === s.id"
                  @click="triggerSync(s.id)"
                >
                  <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': syncingId === s.id }" />
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-7 px-2 text-destructive"
                  :aria-label="t('qualityCommunity.deleteRepoAria')"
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
          <CardTitle class="text-sm">{{ t('qualityCommunity.directImportTitle') }}</CardTitle>
          <CardDescription class="text-xs">
            {{ t('qualityCommunity.directImportDesc') }}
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
              <option value="movies">{{ t('common.movies') }}</option>
              <option value="tv">{{ t('common.tvShows') }}</option>
              <option value="any">{{ t('qualityCommunity.anyOption') }}</option>
            </select>
          </div>
          <textarea
            v-model="importPayload"
            rows="4"
            :placeholder="t('qualityCommunity.directImportPlaceholder')"
            class="w-full rounded-md border border-input bg-background p-2 text-base sm:text-xs font-mono"
          />
          <Button size="sm" :disabled="importing || !importPayload.trim()" @click="importRaw">
            <Upload class="mr-1.5 h-3.5 w-3.5" />
            {{ t('qualityCommunity.importPayload') }}
          </Button>
        </CardContent>
      </Card>
    </div>

    <!-- Community Bad Release Groups Feed -->
    <Card v-if="badGroupsFeed">
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <ShieldAlert class="size-4 text-muted-foreground" />
            {{ t('qualityCommunity.badGroupsTitle') }}
            <Badge variant="secondary" class="text-[11px] tabular-nums">
              {{ t('qualityCommunity.badGroupsCount', { count: badGroupsFeed.groups.length }) }}
            </Badge>
          </CardTitle>
          <CardDescription>
            {{ t('qualityCommunity.badGroupsDesc') }}
          </CardDescription>
        </div>
        <div class="flex shrink-0 flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            class="h-10 sm:h-8"
            :disabled="refreshingBadGroups || savingBadGroups"
            @click="refreshBadGroupsNow"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingBadGroups }" />
            {{ refreshingBadGroups ? t('qualityCommunity.refreshing') : t('qualityCommunity.refreshFeed') }}
          </Button>
        </div>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="bad-groups-source">{{ t('qualityCommunity.badGroupsSourceLabel') }}</Label>
            <select
              id="bad-groups-source"
              v-model="badGroupsSource"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 text-base sm:text-sm"
            >
              <option value="trash">{{ t('qualityCommunity.badGroupsSourceTrash') }}</option>
              <option value="dictionarry">{{ t('qualityCommunity.badGroupsSourceDictionarry') }}</option>
              <option value="both">{{ t('qualityCommunity.badGroupsSourceBoth') }}</option>
              <option value="custom">{{ t('qualityCommunity.badGroupsSourceCustom') }}</option>
            </select>
          </div>
          <div v-if="badGroupsSource === 'custom'" class="space-y-1.5">
            <Label for="bad-groups-url">{{ t('qualityCommunity.badGroupsCustomUrlLabel') }}</Label>
            <Input
              id="bad-groups-url"
              v-model="badGroupsCustomUrl"
              placeholder="https://raw.githubusercontent.com/..."
              class="h-10 sm:h-9 font-mono text-base sm:text-xs"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
          <span>
            {{
              badGroupsFeed.last_synced_at
                ? t('qualityCommunity.badGroupsLastSynced', { date: formatDateTime(badGroupsFeed.last_synced_at, undefined, locale) })
                : t('qualityCommunity.badGroupsNeverSynced')
            }}
          </span>
          <div class="flex flex-wrap items-center gap-2">
            <Button
              v-if="badGroupsFeed.groups.length > 0"
              size="sm"
              variant="ghost"
              class="h-9 sm:h-7 text-xs"
              @click="showBadGroupsList = !showBadGroupsList"
            >
              {{ showBadGroupsList ? t('qualityCommunity.hideGroups') : t('qualityCommunity.showGroups') }}
            </Button>
            <Button
              size="sm"
              class="h-10 sm:h-8"
              :disabled="savingBadGroups || (badGroupsSource === 'custom' && !badGroupsCustomUrl.trim())"
              @click="saveBadGroupsFeed"
            >
              {{ savingBadGroups ? t('common.saving') : t('qualityCommunity.saveAndSyncFeed') }}
            </Button>
          </div>
        </div>

        <div
          v-if="badGroupsFeed.last_error"
          role="alert"
          class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive break-words"
        >
          {{ badGroupsFeed.last_error }}
        </div>

        <div
          v-if="showBadGroupsList && badGroupsFeed.groups.length > 0"
          class="flex max-h-40 flex-wrap gap-1.5 overflow-y-auto rounded-md border bg-muted/20 p-3"
        >
          <Badge
            v-for="group in badGroupsFeed.groups"
            :key="group"
            variant="outline"
            class="font-mono text-[11px]"
          >
            {{ group }}
          </Badge>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
