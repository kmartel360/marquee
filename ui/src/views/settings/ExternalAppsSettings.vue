<script setup lang="ts">
import {
  ArrowRight,
  BookOpen,
  Check,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  Info,
  KeyRound,
  Link2,
  Plug,
  Radio,
  RefreshCw,
  Trash2,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import PageTabs from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { formatDateTime } from '@/lib/format'

const { t, locale } = useI18n()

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

interface AutomationSettingsSubset {
  cross_seed_webhook_url: string | null
  has_cross_seed_api_key?: boolean
  [key: string]: unknown
}

const activeTab = ref('native-api')
const tabs = computed(() => [
  { id: 'native-api', label: t('settingsExternalApps.tabNativeApi'), icon: BookOpen },
  { id: 'prowlarr', label: t('settingsExternalApps.tabProwlarr'), icon: Plug },
  { id: 'arr-v3', label: t('settingsExternalApps.tabArrV3'), icon: KeyRound },
  { id: 'cross-seed', label: t('settingsExternalApps.tabCrossSeed'), icon: Link2 },
])

const companionApps = computed(() => [
  {
    id: 'recyclarr',
    name: 'Recyclarr & Profilarr',
    role: t('settingsExternalApps.apps.recyclarrRole'),
    scopes: ['library.view', 'system.settings'],
  },
  {
    id: 'seerr',
    name: 'Overseerr / Jellyseerr / Seerr',
    role: t('settingsExternalApps.apps.seerrRole'),
    scopes: ['library.view', 'library.manage', 'queue.manage'],
  },
  {
    id: 'bazarr',
    name: 'Bazarr',
    role: t('settingsExternalApps.apps.bazarrRole'),
    scopes: ['library.view'],
  },
  {
    id: 'homepage',
    name: 'Homepage / Homarr / Organizr',
    role: t('settingsExternalApps.apps.homepageRole'),
    scopes: ['library.view', 'queue.view', 'calendar.view'],
  },
])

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

// Cross-Seed Webhook state (stored in /api/v1/settings/automation)
const automationCfg = ref<AutomationSettingsSubset | null>(null)
const crossSeedWebhookUrl = ref('')
const crossSeedApiKey = ref('')
const hasCrossSeedApiKey = ref(false)
const clearCrossSeedApiKey = ref(false)
const savingCrossSeed = ref(false)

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
  if (!prowlarrUrl.value.trim()) return t('settingsExternalApps.syncDisabledNoUrl')
  if ((!prowlarrHasKey.value || clearProwlarrApiKey.value) && !prowlarrApiKey.value.trim()) {
    return t('settingsExternalApps.syncDisabledNoKey')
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

const nativeEndpoints = computed(() => [
  {
    id: 'native-base',
    label: t('settingsExternalApps.nativeBaseLabel'),
    description: t('settingsExternalApps.nativeBaseDesc'),
    url: `${appOrigin.value}/api/v1`,
  },
  {
    id: 'openapi-spec',
    label: t('settingsExternalApps.openApiLabel'),
    description: t('settingsExternalApps.openApiDesc'),
    url: `${appOrigin.value}/api/v1/openapi.json`,
  },
  {
    id: 'system-summary',
    label: t('settingsExternalApps.systemSummaryLabel'),
    description: t('settingsExternalApps.systemSummaryDesc'),
    url: `${appOrigin.value}/api/v1/system/summary`,
  },
])

const homepageWidgetSnippet = computed(
  () => `- Marquee:
    icon: marquee.png
    href: ${appOrigin.value || 'http://marquee:9898'}
    widget:
      type: customapi
      url: ${appOrigin.value || 'http://marquee:9898'}/api/v1/system/summary
      method: GET
      headers:
        Authorization: Bearer YOUR_MARQUEE_API_KEY
      mappings:
        - field: movies.total
          label: Movies
        - field: series.total
          label: Series
        - field: movies.missing
          label: Missing
        - field: queue.active
          label: Queue`,
)

const curlQuickTestSnippet = computed(
  () => `curl -sS -H "Authorization: Bearer YOUR_MARQUEE_API_KEY" \\
  "${appOrigin.value || 'http://marquee:9898'}/api/v1/system/summary"`,
)

const arrEndpoints = computed(() => [
  {
    id: 'radarr',
    label: t('settingsExternalApps.radarrEndpointLabel'),
    description: t('settingsExternalApps.radarrEndpointDesc'),
    url: `${appOrigin.value}/radarr`,
  },
  {
    id: 'sonarr',
    label: t('settingsExternalApps.sonarrEndpointLabel'),
    description: t('settingsExternalApps.sonarrEndpointDesc'),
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
    const [pw, autoCfg] = await Promise.all([
      apiFetch<ProwlarrConfig>('/api/v1/indexers/prowlarr'),
      apiFetch<AutomationSettingsSubset>('/api/v1/settings/automation').catch(() => null),
    ])
    applyProwlarrConfig(pw)
    if (autoCfg) {
      automationCfg.value = autoCfg
      crossSeedWebhookUrl.value = autoCfg.cross_seed_webhook_url ?? ''
      hasCrossSeedApiKey.value = Boolean(autoCfg.has_cross_seed_api_key)
      clearCrossSeedApiKey.value = false
    }
  } catch (err) {
    error.value = formatApiError(err, 'settingsExternalApps.loadFailed')
  } finally {
    loading.value = false
  }
}

async function saveCrossSeed() {
  if (!automationCfg.value || savingCrossSeed.value) return
  savingCrossSeed.value = true
  error.value = null
  notice.value = null
  try {
    const updated = await apiFetch<AutomationSettingsSubset>('/api/v1/settings/automation', {
      method: 'PUT',
      body: JSON.stringify({
        ...automationCfg.value,
        cross_seed_webhook_url: crossSeedWebhookUrl.value.trim() || null,
        cross_seed_api_key: clearCrossSeedApiKey.value
          ? ''
          : crossSeedApiKey.value.trim()
            ? crossSeedApiKey.value.trim()
            : null,
      }),
    })
    automationCfg.value = updated
    crossSeedWebhookUrl.value = updated.cross_seed_webhook_url ?? ''
    hasCrossSeedApiKey.value = Boolean(updated.has_cross_seed_api_key)
    crossSeedApiKey.value = ''
    clearCrossSeedApiKey.value = false
    notice.value = t('settingsExternalApps.crossSeedSavedNotice')
  } catch (err) {
    error.value = formatApiError(err, 'settingsExternalApps.crossSeedSaveFailed')
  } finally {
    savingCrossSeed.value = false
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
      ? t('settingsExternalApps.prowlarrSavedWithKey')
      : t('settingsExternalApps.prowlarrSaved')
  } catch (err) {
    error.value = formatApiError(err, 'settingsExternalApps.prowlarrSaveFailed')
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
    error.value = formatApiError(err, 'settingsExternalApps.prowlarrTestFailed')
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
    notice.value = t('settingsExternalApps.prowlarrSyncComplete', { summary: res.summary })
    await load()
  } catch (err) {
    error.value = formatApiError(err, 'settingsExternalApps.prowlarrSyncFailed')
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
        ? t(
            'settingsExternalApps.prowlarrDeletedWithIndexers',
            { count: res.removed_indexers },
            res.removed_indexers,
          )
        : t('settingsExternalApps.prowlarrDeleted')
  } catch (err) {
    error.value = formatApiError(err, 'settingsExternalApps.prowlarrDeleteFailed')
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
    copyError.value = t('settingsExternalApps.copyFailed')
  }
}

onMounted(load)
onBeforeUnmount(() => {
  if (copyTimer) clearTimeout(copyTimer)
})
</script>

<template>
  <div class="space-y-6">
    <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsExternalApps.tabsAria')" />

    <!-- Native API Tab (Recommended) -->
    <template v-if="activeTab === 'native-api'">
      <div
        v-if="copyError"
        role="alert"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
      >
        {{ copyError }}
      </div>

      <Card>
        <CardHeader
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
        >
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <BookOpen class="size-4" />
              {{ t('settingsExternalApps.nativeCardTitle') }}
              <Badge
                variant="outline"
                class="border-emerald-500/40 bg-emerald-500/10 text-[11px] text-emerald-700 dark:text-emerald-400"
              >
                OpenAPI 3.1
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsExternalApps.nativeCardDesc') }}
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button as-child size="sm" class="h-10 sm:h-8">
              <a :href="`${appOrigin}/api/docs`" target="_blank" rel="noopener noreferrer">
                {{ t('settingsExternalApps.openApiExplorer') }}
                <ExternalLink class="size-3.5" />
              </a>
            </Button>
            <Button as-child size="sm" variant="outline" class="h-10 sm:h-8">
              <RouterLink to="/settings/security?preset=homepage">
                {{ t('settingsExternalApps.createScopedKey') }}
                <ArrowRight class="size-3.5" />
              </RouterLink>
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-3 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-for="ep in nativeEndpoints"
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
              :aria-label="t('settingsExternalApps.copyAria', { label: ep.label })"
              @click="copyText(ep.id, ep.url)"
            >
              <Check v-if="copiedKey === ep.id" class="size-3.5 text-emerald-700 dark:text-emerald-400" />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === ep.id ? t('settingsExternalApps.copied') : t('settingsExternalApps.copy') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- Homepage Native CustomAPI Widget Snippet -->
      <Card>
        <CardHeader
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
        >
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base">{{ t('settingsExternalApps.homepageWidgetTitle') }}</CardTitle>
            <CardDescription>
              {{ t('settingsExternalApps.homepageWidgetDescPrefix') }}
              <code class="font-mono">gethomepage</code>
              {{ t('settingsExternalApps.homepageWidgetDescMiddle') }}
              <code class="font-mono">library.view</code>
              {{ t('settingsExternalApps.homepageWidgetDescSuffix') }}
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              @click="copyText('homepage-yaml', homepageWidgetSnippet)"
            >
              <Check
                v-if="copiedKey === 'homepage-yaml'"
                class="size-3.5 text-emerald-700 dark:text-emerald-400"
              />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === 'homepage-yaml' ? t('settingsExternalApps.copied') : t('settingsExternalApps.copyYaml') }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <pre
            class="overflow-x-auto rounded-md border bg-muted/30 p-3 font-mono text-xs text-foreground"
          >{{ homepageWidgetSnippet }}</pre>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-2">
              <p class="text-xs font-medium text-muted-foreground">{{ t('settingsExternalApps.quickCurlTitle') }}</p>
              <Button
                size="sm"
                variant="ghost"
                class="h-10 sm:h-7"
                @click="copyText('curl-test', curlQuickTestSnippet)"
              >
                <Check
                  v-if="copiedKey === 'curl-test'"
                  class="size-3.5 text-emerald-700 dark:text-emerald-400"
                />
                <Copy v-else class="size-3.5" />
                {{ copiedKey === 'curl-test' ? t('settingsExternalApps.copied') : t('settingsExternalApps.copy') }}
              </Button>
            </div>
            <pre
              class="overflow-x-auto rounded-md border bg-muted/30 p-3 font-mono text-xs text-foreground"
            >{{ curlQuickTestSnippet }}</pre>
          </div>
        </CardContent>
      </Card>
    </template>

    <!-- Prowlarr Sync Tab -->
    <template v-else-if="activeTab === 'prowlarr'">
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
              {{ t('settingsExternalApps.prowlarrCardTitle') }}
              <Badge v-if="savedProwlarrConfigured && prowlarrHasKey" variant="success">
                {{ t('settingsExternalApps.configuredBadge') }}
              </Badge>
              <Badge
                v-if="hasUnsavedProwlarrChanges"
                variant="outline"
                class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
              >
                {{ t('settingsExternalApps.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsExternalApps.prowlarrCardDesc') }}
            </CardDescription>
          </div>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <p v-if="loading" class="text-sm text-muted-foreground">{{ t('settingsExternalApps.loadingProwlarr') }}</p>
          <template v-else>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="prowlarr-url">{{ t('settingsExternalApps.prowlarrUrlLabel') }}</Label>
                <Input
                  id="prowlarr-url"
                  v-model="prowlarrUrl"
                  class="text-base sm:text-sm"
                  placeholder="http://prowlarr:9696"
                />
              </div>
              <div class="space-y-1.5">
                <Label for="prowlarr-api-key">{{ t('settingsExternalApps.prowlarrKeyLabel') }}</Label>
                <div class="flex items-center gap-1.5">
                  <Input
                    id="prowlarr-api-key"
                    v-model="prowlarrApiKey"
                    :type="showProwlarrKey ? 'text' : 'password'"
                    class="min-w-0 flex-1 text-base sm:text-sm"
                    :placeholder="
                      clearProwlarrApiKey
                        ? t('settingsExternalApps.keyPlaceholderClear')
                        : prowlarrHasKey
                          ? t('settingsExternalApps.keyPlaceholderKeep')
                          : t('settingsExternalApps.keyPlaceholderEncrypted')
                    "
                    @input="clearProwlarrApiKey = false"
                  />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    class="size-10 shrink-0 p-0 sm:size-9"
                    :aria-label="showProwlarrKey ? t('settingsExternalApps.hideKeyAria') : t('settingsExternalApps.showKeyAria')"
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
                    {{ clearProwlarrApiKey ? t('settingsExternalApps.undoClear') : t('settingsExternalApps.clear') }}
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
                <span>{{ t('settingsExternalApps.syncIndexers') }}</span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 sm:min-h-8">
                <input
                  v-model="prowlarrSyncClients"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input accent-primary"
                />
                <span>
                  {{ t('settingsExternalApps.syncDownloadClients') }}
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
                  {{ t('settingsExternalApps.autoSyncDaily') }}
                  <span class="block text-xs text-muted-foreground">
                    {{ t('settingsExternalApps.autoSyncHintPrefix') }} <code class="font-mono">prowlarr_sync</code> {{ t('settingsExternalApps.autoSyncHintSuffix') }}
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
                  {{ t('settingsExternalApps.pruneRemoved') }}
                  <span class="block text-xs text-muted-foreground">
                    {{ t('settingsExternalApps.pruneRemovedHint') }}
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
                  {{ t('settingsExternalApps.allowSelfSignedTls') }}
                  <span class="block text-xs text-muted-foreground">
                    {{ t('settingsExternalApps.allowSelfSignedTlsHint') }}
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
                {{ testingProwlarr ? t('settingsExternalApps.testing') : t('settingsExternalApps.testProwlarr') }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="prowlarrBusy || !prowlarrUrl.trim()"
                @click="saveProwlarr"
              >
                {{ savingProwlarr ? t('common.saving') : t('settingsExternalApps.saveSettings') }}
              </Button>
              <Button
                size="sm"
                class="h-10 sm:h-8"
                :disabled="prowlarrBusy || Boolean(syncDisabledReason)"
                @click="syncProwlarrNow"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': syncingProwlarr }" />
                {{ syncingProwlarr ? t('settingsExternalApps.syncing') : t('settingsExternalApps.syncNow') }}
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
                {{ t('settingsExternalApps.deleteIntegration') }}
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
                {{ t('settingsExternalApps.deleteConfirmText') }}
              </p>
              <label class="flex min-h-9 cursor-pointer items-center gap-2 text-foreground">
                <input
                  v-model="removeSyncedIndexersOnDelete"
                  type="checkbox"
                  class="size-4 rounded border-input accent-destructive"
                />
                <span>{{ t('settingsExternalApps.alsoRemoveSynced') }}</span>
              </label>
              <div class="flex flex-wrap items-center justify-end gap-2">
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-8"
                  :disabled="deletingProwlarr"
                  @click="confirmDeleteProwlarr = false"
                >
                  {{ t('common.cancel') }}
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  class="h-10 sm:h-8"
                  :disabled="deletingProwlarr"
                  @click="deleteProwlarr"
                >
                  <Trash2 class="size-3.5" />
                  {{ deletingProwlarr ? t('settingsExternalApps.deleting') : t('settingsExternalApps.confirmDelete') }}
                </Button>
              </div>
            </div>

            <div v-if="prowlarrLastSummary" class="text-xs text-muted-foreground">
              {{ t('settingsExternalApps.lastSyncLabel') }}
              <span class="font-medium text-foreground">{{ prowlarrLastSummary }}</span>
              <span v-if="prowlarrLastSyncAt">
                ({{ formatDateTime(prowlarrLastSyncAt, undefined, locale) }})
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

      <!-- Legacy Compatibility Bridge Banner -->
      <div
        class="flex items-start gap-3 rounded-md border border-blue-500/30 bg-blue-500/5 p-3.5 text-xs text-muted-foreground"
      >
        <Info class="mt-0.5 size-4 shrink-0 text-blue-600 dark:text-blue-400" />
        <div class="min-w-0 space-y-1">
          <p class="font-medium text-foreground">
            {{ t('settingsExternalApps.legacyBridgeTitle') }}
          </p>
          <p>
            {{ t('settingsExternalApps.legacyBridgeDescPrefix') }}
            <strong>{{ t('settingsExternalApps.tabNativeApi') }}</strong>
            {{ t('settingsExternalApps.legacyBridgeDescMiddle') }}
            <strong>Prowlarr</strong>{{ t('settingsExternalApps.legacyBridgeDescUse') }}
            <strong>{{ t('settingsExternalApps.tabProwlarr') }}</strong>
            {{ t('settingsExternalApps.legacyBridgeDescSuffix') }}
          </p>
        </div>
      </div>

      <!-- Supported Companion Apps & Least-Privilege Scopes -->
      <Card>
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="text-base">{{ t('settingsExternalApps.companionAppsTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsExternalApps.companionAppsDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="divide-y rounded-md border">
            <div
              v-for="app in companionApps"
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
                    {{ t('settingsExternalApps.createScopedKey') }}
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
              {{ t('settingsExternalApps.arrEndpointsTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('settingsExternalApps.arrEndpointsDescPrefix') }}
              <code class="font-mono">X-Api-Key</code>
              {{ t('settingsExternalApps.arrEndpointsDescOr') }}
              <code class="font-mono">?apikey=</code>{{ t('settingsExternalApps.arrEndpointsDescScopes') }}
              <code class="font-mono">library.view</code>
              {{ t('settingsExternalApps.arrEndpointsDescReads') }}
              <code class="font-mono">system.settings</code>
              {{ t('settingsExternalApps.arrEndpointsDescWrites') }}
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button as-child size="sm" variant="outline" class="h-10 sm:h-8">
              <RouterLink to="/settings/security">
                {{ t('settingsExternalApps.manageApiKeys') }}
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
              :aria-label="t('settingsExternalApps.copyAria', { label: ep.label })"
              @click="copyText(ep.id, ep.url)"
            >
              <Check v-if="copiedKey === ep.id" class="size-3.5 text-emerald-700 dark:text-emerald-400" />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === ep.id ? t('settingsExternalApps.copied') : t('settingsExternalApps.copy') }}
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
            <CardTitle class="text-base">{{ t('settingsExternalApps.recyclarrStarterTitle') }}</CardTitle>
            <CardDescription>
              {{ t('settingsExternalApps.recyclarrStarterDescPrefix') }}
              <code class="font-mono">recyclarr.yml</code>
              {{ t('settingsExternalApps.recyclarrStarterDescMiddle') }}
              <code class="font-mono">secrets.yml</code>{{ t('settingsExternalApps.recyclarrStarterDescSuffix') }}
            </CardDescription>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              @click="copyText('recyclarr-yml', recyclarrSnippet)"
            >
              <Check v-if="copiedKey === 'recyclarr-yml'" class="size-3.5 text-emerald-700 dark:text-emerald-400" />
              <Copy v-else class="size-3.5" />
              {{ copiedKey === 'recyclarr-yml' ? t('settingsExternalApps.copied') : t('settingsExternalApps.copyYaml') }}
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

    <!-- Cross-Seed Webhook Tab -->
    <template v-else-if="activeTab === 'cross-seed'">
      <div
        v-if="error"
        role="alert"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive break-words"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        role="status"
        class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-700 dark:text-emerald-300 break-words"
      >
        {{ notice }}
      </div>

      <Card>
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <Link2 class="size-4" />
            {{ t('settingsDownloads.crossSeedTitle') }}
            <Badge v-if="crossSeedWebhookUrl.trim()" variant="success">
              {{ t('settingsExternalApps.configuredBadge') }}
            </Badge>
          </CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.crossSeedDescPrefix') }} <code class="font-mono">infoHash</code> {{ t('settingsDownloads.crossSeedDescAnd') }} <code class="font-mono">path</code> {{ t('settingsDownloads.crossSeedDescSuffix') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="cross-seed-url">{{ t('settingsDownloads.webhookUrlLabel') }}</Label>
              <Input
                id="cross-seed-url"
                v-model="crossSeedWebhookUrl"
                class="text-base sm:text-sm"
                placeholder="http://cross-seed:2468/api/webhook"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="cross-seed-key">{{ t('settingsDownloads.apiKeyOptionalLabel') }}</Label>
              <div class="flex items-center gap-2">
                <Input
                  id="cross-seed-key"
                  v-model="crossSeedApiKey"
                  type="password"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    clearCrossSeedApiKey
                      ? t('settingsDownloads.crossSeedKeyPlaceholderClear')
                      : hasCrossSeedApiKey
                        ? t('settingsDownloads.crossSeedKeyPlaceholderSaved')
                        : t('settingsDownloads.crossSeedKeyPlaceholderNew')
                  "
                  @input="clearCrossSeedApiKey = false"
                />
                <Button
                  v-if="hasCrossSeedApiKey && !clearCrossSeedApiKey"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 shrink-0 sm:h-9"
                  @click="clearCrossSeedApiKey = true; crossSeedApiKey = ''"
                >
                  {{ t('settingsDownloads.clear') }}
                </Button>
              </div>
            </div>
          </div>
          <div class="flex justify-end">
            <Button
              size="sm"
              class="h-10 sm:h-8"
              :disabled="savingCrossSeed || !automationCfg"
              @click="saveCrossSeed"
            >
              {{ savingCrossSeed ? t('common.saving') : t('settingsDownloads.saveCrossSeed') }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </template>
  </div>
</template>
