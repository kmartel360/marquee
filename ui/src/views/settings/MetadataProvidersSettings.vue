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
  Trash2,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface MetadataSettingsView {
  tmdb_configured: boolean
  tmdb_key_source: 'database' | 'env' | null
  tmdb_language: string
  tmdb_region: string
  tmdb_include_adult: boolean
  tmdb_base_url: string
  tvmaze_enabled: boolean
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
  tmdbBaseUrl.value.trim() ? 'Custom API Mirror' : 'Default (api.themoviedb.org)',
)

function applyView(meta: MetadataSettingsView) {
  tmdbConfigured.value = meta.tmdb_configured
  tmdbKeySource.value = meta.tmdb_key_source
  tmdbLanguage.value = meta.tmdb_language || 'en-US'
  tmdbRegion.value = meta.tmdb_region || 'US'
  tmdbIncludeAdult.value = Boolean(meta.tmdb_include_adult)
  tmdbBaseUrl.value = meta.tmdb_base_url || ''
  tvmazeEnabled.value = Boolean(meta.tvmaze_enabled)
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
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to load metadata settings'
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
    const kind = res.token_type === 'v4_bearer' ? 'v4 Bearer token' : 'v3 API key'
    notice.value = `TMDB connection verified (${kind}, ${res.latency_ms}ms).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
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
      ? 'TMDB settings and API key saved (encrypted at rest).'
      : 'TMDB metadata settings saved.'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB settings'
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
        ? 'Database TMDB key cleared. Marquee is now using TMDB_API_KEY from environment.'
        : 'TMDB API key cleared.'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to clear TMDB key'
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
      ? 'TVMaze broadcast airtime enrichment enabled.'
      : 'TVMaze broadcast airtime enrichment disabled.'
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to update TVMaze setting'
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
    notice.value = `TVMaze API is reachable (${res.latency_ms}ms).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TVMaze connectivity test failed'
  } finally {
    testingTvMaze.value = false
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
          The Movie Database (TMDB)
          <Badge v-if="tmdbKeySource === 'database'" variant="success">Configured</Badge>
          <Badge
            v-else-if="tmdbKeySource === 'env'"
            variant="outline"
            class="border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
          >
            Configured via Env
          </Badge>
          <Badge v-else-if="!loading" variant="secondary">Not Configured</Badge>
          <Badge
            v-if="hasUnsavedTmdbChanges"
            variant="outline"
            class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
          >
            Unsaved changes
          </Badge>
        </CardTitle>
        <CardDescription>
          Used to search titles, fetch posters and backdrops, enrich episode metadata, and unify
          multi-version movies and shows across libraries.
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">Loading metadata settings…</p>
        <form v-else class="space-y-4" @submit.prevent="saveTmdbSettings">
          <!-- API Key -->
          <div class="space-y-1.5">
            <Label for="tmdb-api-key" class="flex items-center gap-1.5">
              <KeyRound class="size-3.5 text-muted-foreground" />
              TMDB API Key or Read Access Token
            </Label>
            <div class="flex items-center gap-1.5 sm:max-w-lg">
              <Input
                id="tmdb-api-key"
                v-model="tmdbKey"
                :type="showTmdbKey ? 'text' : 'password'"
                class="min-w-0 flex-1 text-base sm:text-sm"
                :placeholder="
                  tmdbKeySource === 'database'
                    ? 'Saved in database (paste new key to replace)'
                    : tmdbKeySource === 'env'
                      ? 'Using TMDB_API_KEY env var (paste to override)'
                      : 'Paste TMDB v3 API key or v4 Read Access Token'
                "
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                class="size-10 shrink-0 p-0 sm:size-9"
                :aria-label="showTmdbKey ? 'Hide TMDB API key' : 'Show TMDB API key'"
                @click="showTmdbKey = !showTmdbKey"
              >
                <EyeOff v-if="showTmdbKey" class="size-4" />
                <Eye v-else class="size-4" />
              </Button>
            </div>
            <p class="text-xs text-muted-foreground">
              Stored encrypted at rest with ChaCha20-Poly1305 (supports v3 API keys, v4 Bearer
              tokens, or <code class="font-mono">TMDB_API_KEY</code> env var). Need one?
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
              <Label for="tmdb-lang">Metadata Language</Label>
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
              <Label for="tmdb-region">Region (Certifications &amp; Release Dates)</Label>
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
            <span>Include adult titles in TMDB search results</span>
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
                Advanced
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ advancedSummary }}
              </Badge>
            </button>
            <div v-if="showAdvanced" class="space-y-1.5 border-t px-3.5 py-3">
              <Label for="tmdb-base-url">Custom TMDB API Base URL (Optional)</Label>
              <Input
                id="tmdb-base-url"
                v-model="tmdbBaseUrl"
                class="text-base sm:text-sm"
                placeholder="https://api.themoviedb.org/3"
              />
              <p class="text-xs text-muted-foreground">
                Leave blank to use the official TMDB v3 endpoint. Useful if routing through a
                self-hosted reverse proxy or regional mirror.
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
              {{ testingTmdb ? 'Testing…' : 'Test Key' }}
            </Button>
            <Button
              type="submit"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="savingTmdb || !hasUnsavedTmdbChanges"
            >
              {{ savingTmdb ? 'Saving…' : 'Save Settings' }}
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
              Clear Saved Key
            </Button>
          </div>

          <!-- Inline Clear Key Confirmation -->
          <div
            v-if="confirmClearKey"
            class="flex flex-col gap-3 rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs sm:flex-row sm:items-center sm:justify-between"
          >
            <p class="text-destructive">
              Remove the saved TMDB API key from Marquee's database? Discover search and new
              metadata enrichment will stop working until a new key is provided.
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
                Cancel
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
                Confirm Clear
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
            TVMaze (Broadcast Airtimes)
            <Badge v-if="tvmazeEnabled" variant="success">Enabled · No Key Required</Badge>
            <Badge v-else variant="secondary">Disabled</Badge>
          </CardTitle>
          <CardDescription>
            Enriches <strong>TMDB-matched TV shows</strong> via
            <code class="font-mono">api.tvmaze.com</code> with exact broadcast airstamps used by the
            Broadcast Pre-Air Guard in
            <RouterLink
              to="/settings/downloads"
              class="text-primary underline-offset-4 hover:underline"
            >
              Download Clients → Delay Profiles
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
            {{ testingTvMaze ? 'Testing…' : 'Test TVMaze' }}
          </Button>
          <Button
            type="button"
            size="sm"
            :variant="tvmazeEnabled ? 'outline' : 'default'"
            class="h-10 sm:h-8"
            :disabled="savingTvMaze"
            @click="toggleTvMaze(!tvmazeEnabled)"
          >
            {{ savingTvMaze ? 'Saving…' : tvmazeEnabled ? 'Disable' : 'Enable' }}
          </Button>
        </div>
      </CardHeader>
    </Card>
  </div>
</template>
