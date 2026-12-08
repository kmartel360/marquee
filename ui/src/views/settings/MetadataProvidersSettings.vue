<script setup lang="ts">
import {
  ChevronDown,
  ChevronRight,
  CircleCheck,
  Database,
  ExternalLink,
  Eye,
  EyeOff,
  KeyRound,
  Radio,
  RefreshCw,
  Sparkles,
  Trash2,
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
import { apiFetch } from '@/lib/api'
import { formatNumber } from '@/lib/format'

const { t, locale } = useI18n()

interface MetadataSettingsView {
  tmdb_configured: boolean
  tmdb_key_source: 'database' | 'env' | null
  tmdb_language: string
  tmdb_region: string
  tmdb_include_adult: boolean
  tmdb_base_url: string
  tvmaze_enabled: boolean
  tvdb_configured: boolean
  tvdb_pin_configured: boolean
  tvdb_base_url: string
}

interface TvdbTestOutcome {
  ok: boolean
  mode: 'user_pin' | 'project_key'
  latency_ms: number
}

interface AnimeMappingSyncSummary {
  source: string
  skipped_not_modified: boolean
  total_parsed: number
  upserted: number
}

interface TmdbTestOutcome {
  ok: boolean
  token_type: 'v3_api_key' | 'v4_bearer'
  latency_ms: number
}

const LANGUAGE_OPTIONS = [
  { value: 'en-US', label: 'English (US)' },
  { value: 'en-GB', label: 'English (UK)' },
  { value: 'de-DE', label: 'German (de-DE)' },
  { value: 'fr-FR', label: 'French (fr-FR)' },
  { value: 'es-ES', label: 'Spanish (es-ES)' },
  { value: 'es-MX', label: 'Spanish (es-MX)' },
  { value: 'it-IT', label: 'Italian (it-IT)' },
  { value: 'pt-BR', label: 'Portuguese (pt-BR)' },
  { value: 'nl-NL', label: 'Dutch (nl-NL)' },
  { value: 'ja-JP', label: 'Japanese (ja-JP)' },
  { value: 'ko-KR', label: 'Korean (ko-KR)' },
  { value: 'zh-CN', label: 'Chinese (zh-CN)' },
]

const REGION_OPTIONS = [
  { value: 'US', label: 'United States (US)' },
  { value: 'GB', label: 'United Kingdom (GB)' },
  { value: 'CA', label: 'Canada (CA)' },
  { value: 'AU', label: 'Australia (AU)' },
  { value: 'DE', label: 'Germany (DE)' },
  { value: 'FR', label: 'France (FR)' },
  { value: 'ES', label: 'Spain (ES)' },
  { value: 'IT', label: 'Italy (IT)' },
  { value: 'NL', label: 'Netherlands (NL)' },
  { value: 'JP', label: 'Japan (JP)' },
  { value: 'KR', label: 'South Korea (KR)' },
  { value: 'BR', label: 'Brazil (BR)' },
]

const loading = ref(true)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

// TMDB state
const tmdbConfigured = ref(false)
const tmdbKeySource = ref<'database' | 'env' | null>(null)
const tmdbKey = ref('')
const showTmdbKey = ref(false)
const tmdbLanguage = ref('en-US')
const tmdbRegion = ref('US')
const tmdbIncludeAdult = ref(false)
const tmdbBaseUrl = ref('')
const showAdvanced = ref(false)
const confirmClearKey = ref(false)

const testingTmdb = ref(false)
const savingTmdb = ref(false)

// TVMaze state
const tvmazeEnabled = ref(true)
const savingTvMaze = ref(false)
const testingTvMaze = ref(false)

// Anime mappings sync state
const syncingAnimeMappings = ref(false)

// TVDB v4 (Optional User-Supported PIN) state
const tvdbConfigured = ref(false)
const tvdbPinConfigured = ref(false)
const tvdbApiKey = ref('')
const tvdbPin = ref('')
const tvdbBaseUrl = ref('')
const showTvdbSecrets = ref(false)
const savingTvdb = ref(false)
const testingTvdb = ref(false)

const savedSnapshot = ref({
  tmdb_language: 'en-US',
  tmdb_region: 'US',
  tmdb_include_adult: false,
  tmdb_base_url: '',
})

const hasUnsavedTmdbChanges = computed(() => {
  if (loading.value) return false
  return (
    tmdbKey.value.trim() !== '' ||
    tmdbLanguage.value !== savedSnapshot.value.tmdb_language ||
    tmdbRegion.value !== savedSnapshot.value.tmdb_region ||
    tmdbIncludeAdult.value !== savedSnapshot.value.tmdb_include_adult ||
    tmdbBaseUrl.value.trim() !== savedSnapshot.value.tmdb_base_url
  )
})

const advancedSummary = computed(() =>
  tmdbBaseUrl.value.trim()
    ? t('settingsMetadata.customApiMirror')
    : t('settingsMetadata.defaultApiMirror'),
)

function applyView(meta: MetadataSettingsView) {
  tmdbConfigured.value = meta.tmdb_configured
  tmdbKeySource.value = meta.tmdb_key_source
  tmdbLanguage.value = meta.tmdb_language || 'en-US'
  tmdbRegion.value = meta.tmdb_region || 'US'
  tmdbIncludeAdult.value = Boolean(meta.tmdb_include_adult)
  tmdbBaseUrl.value = meta.tmdb_base_url || ''
  tvmazeEnabled.value = Boolean(meta.tvmaze_enabled)
  tvdbConfigured.value = Boolean(meta.tvdb_configured)
  tvdbPinConfigured.value = Boolean(meta.tvdb_pin_configured)
  tvdbBaseUrl.value = meta.tvdb_base_url || ''
  if (tmdbBaseUrl.value) {
    showAdvanced.value = true
  }
  savedSnapshot.value = {
    tmdb_language: tmdbLanguage.value,
    tmdb_region: tmdbRegion.value,
    tmdb_include_adult: tmdbIncludeAdult.value,
    tmdb_base_url: tmdbBaseUrl.value,
  }
}

async function load() {
  loading.value = true
  error.value = null
  try {
    const meta = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata')
    applyView(meta)
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.loadFailed')
  } finally {
    loading.value = false
  }
}

async function testTmdb() {
  testingTmdb.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<TmdbTestOutcome>('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({
        api_key: tmdbKey.value.trim(),
        base_url: tmdbBaseUrl.value.trim() || null,
      }),
    })
    const kind =
      res.token_type === 'v4_bearer'
        ? t('settingsMetadata.tmdbTokenV4')
        : t('settingsMetadata.tmdbTokenV3')
    notice.value = t('settingsMetadata.tmdbVerified', { kind, latency: res.latency_ms })
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.tmdbTestFailed')
  } finally {
    testingTmdb.value = false
  }
}

async function saveTmdbSettings() {
  savingTmdb.value = true
  error.value = null
  notice.value = null
  try {
    const payload: Record<string, unknown> = {
      tmdb_language: tmdbLanguage.value,
      tmdb_region: tmdbRegion.value,
      tmdb_include_adult: tmdbIncludeAdult.value,
      tmdb_base_url: tmdbBaseUrl.value.trim(),
    }
    if (tmdbKey.value.trim()) {
      payload.tmdb_api_key = tmdbKey.value.trim()
    }
    const updated = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify(payload),
    })
    const savedNewKey = Boolean(tmdbKey.value.trim())
    tmdbKey.value = ''
    confirmClearKey.value = false
    applyView(updated)
    notice.value = savedNewKey
      ? t('settingsMetadata.tmdbSavedWithKey')
      : t('settingsMetadata.tmdbSaved')
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.tmdbSaveFailed')
  } finally {
    savingTmdb.value = false
  }
}

async function clearTmdbKey() {
  savingTmdb.value = true
  error.value = null
  notice.value = null
  try {
    const updated = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdb_api_key: '' }),
    })
    tmdbKey.value = ''
    confirmClearKey.value = false
    applyView(updated)
    notice.value =
      updated.tmdb_key_source === 'env'
        ? t('settingsMetadata.tmdbClearedEnvFallback')
        : t('settingsMetadata.tmdbCleared')
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.tmdbClearFailed')
  } finally {
    savingTmdb.value = false
  }
}

async function toggleTvMaze(nextVal: boolean) {
  savingTvMaze.value = true
  error.value = null
  notice.value = null
  try {
    const updated = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tvmaze_enabled: nextVal }),
    })
    applyView(updated)
    notice.value = nextVal
      ? t('settingsMetadata.tvmazeEnabledNotice')
      : t('settingsMetadata.tvmazeDisabledNotice')
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.tvmazeUpdateFailed')
  } finally {
    savingTvMaze.value = false
  }
}

async function testTvMaze() {
  testingTvMaze.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ ok: boolean; latency_ms: number }>(
      '/api/v1/settings/metadata/tvmaze/test',
      { method: 'POST' },
    )
    notice.value = t('settingsMetadata.tvmazeReachable', { latency: res.latency_ms })
  } catch (err) {
    error.value = formatApiError(err, 'settingsMetadata.tvmazeTestFailed')
  } finally {
    testingTvMaze.value = false
  }
}

async function syncAnimeMappings() {
  syncingAnimeMappings.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<AnimeMappingSyncSummary>(
      '/api/v1/settings/metadata/anime/sync-mappings',
      {
        method: 'POST',
        body: JSON.stringify({ force: false }),
      },
    )
    if (res.skipped_not_modified) {
      notice.value = t('settingsMetadata.animeUpToDate')
    } else {
      notice.value = t('settingsMetadata.animeSyncedNotice', {
        upserted: formatNumber(res.upserted, undefined, locale.value),
        parsed: formatNumber(res.total_parsed, undefined, locale.value),
      })
    }
  } catch (err) {
    error.value = formatApiError(err, t('settingsMetadata.animeSyncFailed'))
  } finally {
    syncingAnimeMappings.value = false
  }
}

async function testTvdb() {
  testingTvdb.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<TvdbTestOutcome>('/api/v1/settings/metadata/tvdb/test', {
      method: 'POST',
      body: JSON.stringify({
        api_key: tvdbApiKey.value.trim(),
        pin: tvdbPin.value.trim() || null,
        base_url: tvdbBaseUrl.value.trim() || null,
      }),
    })
    const modeLabel =
      res.mode === 'user_pin'
        ? t('settingsMetadata.tvdbModeUserPin')
        : t('settingsMetadata.tvdbModeProjectKey')
    notice.value = t('settingsMetadata.tvdbVerified', { mode: modeLabel, latency: res.latency_ms })
  } catch (err) {
    error.value = formatApiError(err, t('settingsMetadata.tvdbTestFailed'))
  } finally {
    testingTvdb.value = false
  }
}

async function saveTvdbSettings() {
  savingTvdb.value = true
  error.value = null
  notice.value = null
  try {
    const payload: Record<string, unknown> = {
      tvdb_base_url: tvdbBaseUrl.value.trim(),
    }
    if (tvdbApiKey.value.trim()) {
      payload.tvdb_api_key = tvdbApiKey.value.trim()
    }
    if (tvdbPin.value.trim()) {
      payload.tvdb_pin = tvdbPin.value.trim()
    }
    const updated = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify(payload),
    })
    applyView(updated)
    tvdbApiKey.value = ''
    tvdbPin.value = ''
    notice.value = t('settingsMetadata.tvdbSaved')
  } catch (err) {
    error.value = formatApiError(err, t('settingsMetadata.tvdbSaveFailed'))
  } finally {
    savingTvdb.value = false
  }
}

async function clearTvdbSettings() {
  savingTvdb.value = true
  error.value = null
  notice.value = null
  try {
    const updated = await apiFetch<MetadataSettingsView>('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tvdb_api_key: '', tvdb_pin: '' }),
    })
    applyView(updated)
    tvdbApiKey.value = ''
    tvdbPin.value = ''
    notice.value = t('settingsMetadata.tvdbCleared')
  } catch (err) {
    error.value = formatApiError(err, t('settingsMetadata.tvdbClearFailed'))
  } finally {
    savingTvdb.value = false
  }
}

onMounted(load)
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-700 dark:text-emerald-300 break-words"
    >
      <CircleCheck class="size-4 shrink-0" />
      <span>{{ notice }}</span>
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive break-words"
    >
      {{ error }}
    </div>

    <!-- TMDB Provider -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="flex flex-wrap items-center gap-2 text-base">
          <Database class="size-4" />
          {{ t('settingsMetadata.tmdbTitle') }}
          <Badge v-if="tmdbKeySource === 'database'" variant="success">{{ t('settingsMetadata.configuredBadge') }}</Badge>
          <Badge
            v-else-if="tmdbKeySource === 'env'"
            variant="outline"
            class="border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
          >
            {{ t('settingsMetadata.configuredViaEnvBadge') }}
          </Badge>
          <Badge v-else-if="!loading" variant="secondary">{{ t('settingsMetadata.notConfiguredBadge') }}</Badge>
          <Badge
            v-if="hasUnsavedTmdbChanges"
            variant="outline"
            class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
          >
            {{ t('settingsMetadata.unsavedChanges') }}
          </Badge>
        </CardTitle>
        <CardDescription>
          {{ t('settingsMetadata.tmdbDesc') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">{{ t('settingsMetadata.loading') }}</p>
        <form v-else class="space-y-4" @submit.prevent="saveTmdbSettings">
          <!-- API Key -->
          <div class="space-y-1.5">
            <Label for="tmdb-api-key" class="flex items-center gap-1.5">
              <KeyRound class="size-3.5 text-muted-foreground" />
              {{ t('settingsMetadata.tmdbKeyLabel') }}
            </Label>
            <div class="flex items-center gap-1.5 sm:max-w-lg">
              <Input
                id="tmdb-api-key"
                v-model="tmdbKey"
                :type="showTmdbKey ? 'text' : 'password'"
                class="min-w-0 flex-1 text-base sm:text-sm"
                :placeholder="
                  tmdbKeySource === 'database'
                    ? t('settingsMetadata.tmdbPlaceholderDb')
                    : tmdbKeySource === 'env'
                      ? t('settingsMetadata.tmdbPlaceholderEnv')
                      : t('settingsMetadata.tmdbPlaceholderNew')
                "
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                class="size-10 shrink-0 p-0 sm:size-9"
                :aria-label="showTmdbKey ? t('settingsMetadata.hideTmdbKeyAria') : t('settingsMetadata.showTmdbKeyAria')"
                @click="showTmdbKey = !showTmdbKey"
              >
                <EyeOff v-if="showTmdbKey" class="size-4" />
                <Eye v-else class="size-4" />
              </Button>
            </div>
            <p class="text-xs text-muted-foreground">
              {{ t('settingsMetadata.tmdbKeyHintPrefix') }}
              <code class="font-mono">TMDB_API_KEY</code> {{ t('settingsMetadata.tmdbKeyHintSuffix') }}
              <a
                href="https://www.themoviedb.org/settings/api"
                target="_blank"
                rel="noopener noreferrer"
                class="inline-flex items-center gap-0.5 text-primary underline-offset-4 hover:underline"
              >
                themoviedb.org/settings/api
                <ExternalLink class="size-3" />
              </a>
            </p>
          </div>

          <!-- Language, Region & Adult Filter -->
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="tmdb-lang">{{ t('settingsMetadata.metadataLanguage') }}</Label>
              <select
                id="tmdb-lang"
                v-model="tmdbLanguage"
                class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring sm:h-9 sm:text-sm"
              >
                <option v-for="opt in LANGUAGE_OPTIONS" :key="opt.value" :value="opt.value">
                  {{ opt.label }}
                </option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label for="tmdb-region">{{ t('settingsMetadata.regionLabel') }}</Label>
              <select
                id="tmdb-region"
                v-model="tmdbRegion"
                class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring sm:h-9 sm:text-sm"
              >
                <option v-for="opt in REGION_OPTIONS" :key="opt.value" :value="opt.value">
                  {{ opt.label }}
                </option>
              </select>
            </div>
          </div>

          <label class="flex min-h-10 cursor-pointer items-center gap-2.5 text-sm sm:min-h-8">
            <input
              v-model="tmdbIncludeAdult"
              type="checkbox"
              class="size-4 rounded border-input accent-primary"
            />
            <span>{{ t('settingsMetadata.includeAdult') }}</span>
          </label>

          <!-- Collapsible Advanced Section -->
          <div class="rounded-md border">
            <button
              type="button"
              class="flex min-h-11 w-full items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium hover:bg-muted/40"
              @click="showAdvanced = !showAdvanced"
            >
              <span class="flex items-center gap-2">
                <ChevronDown v-if="showAdvanced" class="size-4 text-muted-foreground" />
                <ChevronRight v-else class="size-4 text-muted-foreground" />
                {{ t('settingsMetadata.advanced') }}
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ advancedSummary }}
              </Badge>
            </button>
            <div v-if="showAdvanced" class="space-y-1.5 border-t px-3.5 py-3">
              <Label for="tmdb-base-url">{{ t('settingsMetadata.customBaseUrlLabel') }}</Label>
              <Input
                id="tmdb-base-url"
                v-model="tmdbBaseUrl"
                class="text-base sm:text-sm"
                placeholder="https://api.themoviedb.org/3"
              />
              <p class="text-xs text-muted-foreground">
                {{ t('settingsMetadata.customBaseUrlHint') }}
              </p>
            </div>
          </div>

          <!-- Action Buttons -->
          <div class="flex flex-wrap items-center gap-2 pt-1">
            <Button
              type="button"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingTmdb || (!tmdbConfigured && !tmdbKey.trim())"
              @click="testTmdb"
            >
              <Radio class="size-3.5" />
              {{ testingTmdb ? t('settingsMetadata.testing') : t('settingsMetadata.testKey') }}
            </Button>
            <Button
              type="submit"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="savingTmdb || !hasUnsavedTmdbChanges"
            >
              {{ savingTmdb ? t('common.saving') : t('settingsMetadata.saveSettings') }}
            </Button>
            <Button
              v-if="tmdbKeySource === 'database' && !confirmClearKey"
              type="button"
              size="sm"
              variant="outline"
              class="h-10 text-destructive hover:text-destructive sm:h-8"
              :disabled="savingTmdb || testingTmdb"
              @click="confirmClearKey = true"
            >
              <Trash2 class="size-3.5" />
              {{ t('settingsMetadata.clearSavedKey') }}
            </Button>
          </div>

          <!-- Inline Clear Key Confirmation -->
          <div
            v-if="confirmClearKey"
            class="flex flex-col gap-3 rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs sm:flex-row sm:items-center sm:justify-between"
          >
            <p class="text-destructive">
              {{ t('settingsMetadata.clearKeyConfirmText') }}
            </p>
            <div class="flex shrink-0 flex-wrap items-center gap-2">
              <Button
                type="button"
                size="sm"
                variant="ghost"
                class="h-10 sm:h-8"
                :disabled="savingTmdb"
                @click="confirmClearKey = false"
              >
                {{ t('common.cancel') }}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="destructive"
                class="h-10 sm:h-8"
                :disabled="savingTmdb"
                @click="clearTmdbKey"
              >
                <Trash2 class="size-3.5" />
                {{ t('settingsMetadata.confirmClear') }}
              </Button>
            </div>
          </div>
        </form>
      </CardContent>
    </Card>

    <!-- TVMaze Provider -->
    <Card>
      <CardHeader
        class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
      >
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <Database class="size-4" />
            {{ t('settingsMetadata.tvmazeTitle') }}
            <Badge v-if="tvmazeEnabled" variant="success">{{ t('settingsMetadata.tvmazeEnabledBadge') }}</Badge>
            <Badge v-else variant="secondary">{{ t('settingsMetadata.tvmazeDisabledBadge') }}</Badge>
          </CardTitle>
          <CardDescription>
            {{ t('settingsMetadata.tvmazeDescPrefix') }} <strong>{{ t('settingsMetadata.tvmazeDescStrong') }}</strong> {{ t('settingsMetadata.tvmazeDescVia') }}
            <code class="font-mono">api.tvmaze.com</code> {{ t('settingsMetadata.tvmazeDescMiddle') }}
            <RouterLink
              to="/settings/downloads"
              class="text-primary underline-offset-4 hover:underline"
            >
              {{ t('settingsMetadata.tvmazeDescLink') }}
            </RouterLink>
            .
          </CardDescription>
        </div>
        <div class="flex flex-wrap items-center gap-2 shrink-0">
          <Button
            type="button"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8"
            :disabled="testingTvMaze"
            @click="testTvMaze"
          >
            <Radio class="size-3.5" />
            {{ testingTvMaze ? t('settingsMetadata.testing') : t('settingsMetadata.testTvmaze') }}
          </Button>
          <Button
            type="button"
            size="sm"
            :variant="tvmazeEnabled ? 'outline' : 'default'"
            class="h-10 sm:h-8"
            :disabled="savingTvMaze"
            @click="toggleTvMaze(!tvmazeEnabled)"
          >
            {{ savingTvMaze ? t('common.saving') : tvmazeEnabled ? t('settingsMetadata.disable') : t('settingsMetadata.enable') }}
          </Button>
        </div>
      </CardHeader>
    </Card>

    <!-- Anime Metadata & Mappings (AniList + Fribb + TheXEM + SeaDex) -->
    <Card>
      <CardHeader
        class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
      >
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <Sparkles class="size-4" />
            {{ t('settingsMetadata.animeCardTitle') }}
            <Badge variant="success">{{ t('settingsMetadata.tvmazeEnabledBadge') }}</Badge>
          </CardTitle>
          <CardDescription>
            {{ t('settingsMetadata.animeCardDescPrefix') }}
            <strong>AniList GraphQL</strong> {{ t('settingsMetadata.animeCardDescAnilist') }}
            <strong>Fribb anime-lists</strong> {{ t('settingsMetadata.animeCardDescAnd') }}
            <strong>TheXEM</strong> {{ t('settingsMetadata.animeCardDescXem') }}
            <strong>SeaDex</strong> {{ t('settingsMetadata.animeCardDescSeadex') }}
          </CardDescription>
        </div>
        <div class="flex flex-wrap items-center gap-2 shrink-0">
          <Button
            type="button"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8"
            :disabled="syncingAnimeMappings"
            @click="syncAnimeMappings"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': syncingAnimeMappings }" />
            {{ syncingAnimeMappings ? t('settingsMetadata.syncing') : t('settingsMetadata.syncMappings') }}
          </Button>
        </div>
      </CardHeader>
    </Card>

    <!-- Optional TheTVDB v4 (User-Supported PIN) -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <KeyRound class="size-4" />
            {{ t('settingsMetadata.tvdbCardTitle') }}
            <Badge v-if="tvdbConfigured && tvdbPinConfigured" variant="success">
              {{ t('settingsMetadata.tvdbBadgeUserPin') }}
            </Badge>
            <Badge v-else-if="tvdbConfigured" variant="success">{{ t('settingsMetadata.tvdbBadgeProjectKey') }}</Badge>
            <Badge v-else variant="secondary">{{ t('settingsMetadata.tvdbBadgeOptional') }}</Badge>
          </CardTitle>
          <CardDescription>
            {{ t('settingsMetadata.tvdbCardDescPrefix') }}
            <strong>{{ t('settingsMetadata.tvdbCardDescStrong') }}</strong>{{ t('settingsMetadata.tvdbCardDescSuffix') }}
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <form class="space-y-4" @submit.prevent="saveTvdbSettings">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="tvdb-api-key">{{ t('settingsMetadata.tvdbKeyLabel') }}</Label>
              <div class="flex items-center gap-2">
                <Input
                  id="tvdb-api-key"
                  v-model="tvdbApiKey"
                  :type="showTvdbSecrets ? 'text' : 'password'"
                  class="text-base sm:text-sm"
                  autocomplete="off"
                  :placeholder="
                    tvdbConfigured
                      ? t('settingsMetadata.tvdbKeyPlaceholderKeep')
                      : t('settingsMetadata.tvdbKeyPlaceholderNew')
                  "
                />
                <Button
                  type="button"
                  size="icon"
                  variant="outline"
                  class="h-10 w-10 shrink-0 sm:h-9 sm:w-9"
                  :aria-label="showTvdbSecrets ? t('settingsMetadata.hideTvdbAria') : t('settingsMetadata.showTvdbAria')"
                  @click="showTvdbSecrets = !showTvdbSecrets"
                >
                  <EyeOff v-if="showTvdbSecrets" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
            <div class="space-y-1.5">
              <Label for="tvdb-pin">{{ t('settingsMetadata.tvdbPinLabel') }}</Label>
              <Input
                id="tvdb-pin"
                v-model="tvdbPin"
                :type="showTvdbSecrets ? 'text' : 'password'"
                class="text-base sm:text-sm"
                autocomplete="off"
                :placeholder="
                  tvdbPinConfigured
                    ? t('settingsMetadata.tvdbKeyPlaceholderKeep')
                    : t('settingsMetadata.tvdbPinPlaceholderNew')
                "
              />
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingTvdb || (!tvdbConfigured && !tvdbApiKey.trim())"
              @click="testTvdb"
            >
              <Radio class="size-3.5" />
              {{ testingTvdb ? t('settingsMetadata.testing') : t('settingsMetadata.testTvdb') }}
            </Button>
            <Button
              type="submit"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="savingTvdb || (!tvdbApiKey.trim() && !tvdbPin.trim())"
            >
              {{ savingTvdb ? t('common.saving') : t('settingsMetadata.saveTvdb') }}
            </Button>
            <Button
              v-if="tvdbConfigured || tvdbPinConfigured"
              type="button"
              size="sm"
              variant="outline"
              class="h-10 text-destructive hover:text-destructive sm:h-8"
              :disabled="savingTvdb || testingTvdb"
              @click="clearTvdbSettings"
            >
              <Trash2 class="size-3.5" />
              {{ t('settingsMetadata.clearSavedTvdb') }}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  </div>
</template>
