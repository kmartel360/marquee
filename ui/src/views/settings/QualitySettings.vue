<script setup lang="ts">
import {
  Check,
  FlaskConical,
  Plus,
  RefreshCw,
  SlidersHorizontal,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface QualityTierConfig {
  name: string
  allowed: boolean
  min_mb_per_min: number | null
  max_mb_per_min: number | null
}

interface QualityProfile {
  id: string
  name: string
  media_type: string
  upgrade_allowed: boolean
  cutoff_quality: string
  min_format_score: number
  cutoff_format_score: number
  min_upgrade_increment: number
  qualities: QualityTierConfig[]
  format_scores: Record<string, number>
  source: string
  external_id: string | null
}

interface FormatCondition {
  name: string
  condition_type: string
  pattern: string
  negate: boolean
  required: boolean
}

interface CustomFormat {
  id: string
  name: string
  description: string | null
  include_when_renaming: boolean
  conditions: FormatCondition[]
  source: string
  external_id: string | null
}

interface SyncSource {
  id: string
  name: string
  kind: string
  repo_url: string
  branch: string
  media_type: string
  enabled: boolean
  last_synced_at: string | null
  last_status: string | null
  last_error: string | null
}

interface EvaluationResult {
  evaluation: {
    raw_title: string
    quality: string
    quality_allowed: boolean
    matched_formats: { id: string; name: string; score: number }[]
    custom_format_score: number
    accepted: boolean
    rejection_reasons: string[]
  }
  upgrade_decision: {
    should_upgrade: boolean
    reason: string
  } | null
}

const activeTab = ref<'profiles' | 'formats' | 'sync' | 'tester'>('profiles')
const profiles = ref<QualityProfile[]>([])
const formats = ref<CustomFormat[]>([])
const syncSources = ref<SyncSource[]>([])
const canonicalTiers = ref<string[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)
const loading = ref(false)

// New Profile form
const showNewProfile = ref(false)
const newProfileName = ref('')
const newProfileMediaType = ref('any')
const newProfileCutoff = ref('Bluray-1080p')
const newProfileMinScore = ref(0)
const newProfileAllowed = ref<string[]>(['Bluray-1080p', 'WEBDL-1080p', 'WEBRip-1080p'])

// New Custom Format form
const showNewFormat = ref(false)
const newFormatName = ref('')
const newFormatDesc = ref('')
const newFormatType = ref('release_title')
const newFormatPattern = ref('')
const newFormatNegate = ref(false)

// Sync Source form
const syncName = ref('Dictionarry (Profilarr)')
const syncKind = ref<'profilarr' | 'trash'>('profilarr')
const syncRepoUrl = ref('https://github.com/Dictionarry-Hub/database')
const syncBranch = ref('main')
const syncMediaType = ref('movies')
const syncingId = ref<string | null>(null)

// Direct Paste Import
const importKind = ref<'profilarr' | 'trash'>('profilarr')
const importMediaType = ref('movies')
const importPayload = ref('')
const importing = ref(false)

// Release Score Tester
const testProfileId = ref('')
const testReleaseTitle = ref(
  'Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.mkv',
)
const testCurrentTitle = ref('')
const testRuntimeMins = ref<string>('166')
const testSizeGb = ref<string>('68')
const testResult = ref<EvaluationResult | null>(null)

const formatNameById = computed(() => {
  const map: Record<string, string> = {}
  for (const f of formats.value) {
    map[f.id] = f.name
  }
  return map
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const [p, f, s, t] = await Promise.all([
      apiFetch<QualityProfile[]>('/api/v1/quality/profiles'),
      apiFetch<CustomFormat[]>('/api/v1/quality/formats'),
      apiFetch<SyncSource[]>('/api/v1/quality/sync/sources'),
      apiFetch<string[]>('/api/v1/quality/tiers'),
    ])
    profiles.value = p
    formats.value = f
    syncSources.value = s
    canonicalTiers.value = t
    if (!testProfileId.value && p.length > 0) {
      testProfileId.value = p[0].id
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load quality settings'
  } finally {
    loading.value = false
  }
}

onMounted(loadAll)

function toggleAllowedTier(tier: string) {
  if (newProfileAllowed.value.includes(tier)) {
    newProfileAllowed.value = newProfileAllowed.value.filter((t) => t !== tier)
  } else {
    newProfileAllowed.value = [...newProfileAllowed.value, tier]
  }
}

async function createProfile() {
  error.value = null
  notice.value = null
  try {
    const qualities: QualityTierConfig[] = canonicalTiers.value.map((name) => ({
      name,
      allowed: newProfileAllowed.value.includes(name),
      min_mb_per_min: null,
      max_mb_per_min: null,
    }))
    await apiFetch('/api/v1/quality/profiles', {
      method: 'POST',
      body: JSON.stringify({
        name: newProfileName.value,
        media_type: newProfileMediaType.value,
        upgrade_allowed: true,
        cutoff_quality: newProfileCutoff.value,
        min_format_score: Number(newProfileMinScore.value) || 0,
        cutoff_format_score: 10000,
        min_upgrade_increment: 1,
        qualities,
        format_scores: {},
      }),
    })
    newProfileName.value = ''
    showNewProfile.value = false
    notice.value = 'Quality profile created.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create profile'
  }
}

async function deleteProfile(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/quality/profiles/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete profile'
  }
}

async function createFormat() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/quality/formats', {
      method: 'POST',
      body: JSON.stringify({
        name: newFormatName.value,
        description: newFormatDesc.value || null,
        include_when_renaming: false,
        conditions: [
          {
            name: newFormatName.value,
            condition_type: newFormatType.value,
            pattern: newFormatPattern.value,
            negate: newFormatNegate.value,
            required: true,
          },
        ],
      }),
    })
    newFormatName.value = ''
    newFormatDesc.value = ''
    newFormatPattern.value = ''
    newFormatNegate.value = false
    showNewFormat.value = false
    notice.value = 'Custom format created.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create custom format'
  }
}

async function deleteFormat(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/quality/formats/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete format'
  }
}

function applySyncPreset(kind: 'profilarr' | 'trash') {
  syncKind.value = kind
  if (kind === 'profilarr') {
    syncName.value = 'Dictionarry (Profilarr)'
    syncRepoUrl.value = 'https://github.com/Dictionarry-Hub/database'
    syncBranch.value = 'main'
  } else {
    syncName.value = 'TRaSH Guides (Radarr)'
    syncRepoUrl.value = 'https://github.com/TRaSH-Guides/Guides'
    syncBranch.value = 'master'
  }
}

async function addSyncSource() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/quality/sync/sources', {
      method: 'POST',
      body: JSON.stringify({
        name: syncName.value,
        kind: syncKind.value,
        repo_url: syncRepoUrl.value,
        branch: syncBranch.value,
        media_type: syncMediaType.value,
      }),
    })
    notice.value = 'Sync source added.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add sync source'
  }
}

async function runSync(id: string) {
  syncingId.value = id
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ formats_synced: number; profiles_synced: number }>(
      `/api/v1/quality/sync/sources/${id}/run`,
      { method: 'POST' },
    )
    notice.value = `Synced ${res.formats_synced} custom formats and ${res.profiles_synced} profiles.`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Sync failed'
    await loadAll()
  } finally {
    syncingId.value = null
  }
}

async function removeSyncSource(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/quality/sync/sources/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete sync source'
  }
}

async function runDirectImport() {
  importing.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ formats_synced: number; profiles_synced: number }>(
      '/api/v1/quality/import',
      {
        method: 'POST',
        body: JSON.stringify({
          kind: importKind.value,
          media_type: importMediaType.value,
          payload: importPayload.value,
        }),
      },
    )
    notice.value = `Imported ${res.formats_synced} format(s) and ${res.profiles_synced} profile(s).`
    importPayload.value = ''
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Import failed'
  } finally {
    importing.value = false
  }
}

async function evaluateRelease() {
  error.value = null
  testResult.value = null
  if (!testProfileId.value || !testReleaseTitle.value.trim()) return
  try {
    const sizeGbNum = Number.parseFloat(testSizeGb.value)
    const runtimeNum = Number.parseInt(testRuntimeMins.value, 10)
    testResult.value = await apiFetch<EvaluationResult>('/api/v1/quality/evaluate', {
      method: 'POST',
      body: JSON.stringify({
        profile_id: testProfileId.value,
        release_title: testReleaseTitle.value.trim(),
        size_bytes:
          Number.isFinite(sizeGbNum) && sizeGbNum > 0
            ? Math.round(sizeGbNum * 1024 * 1024 * 1024)
            : null,
        runtime_mins: Number.isFinite(runtimeNum) && runtimeNum > 0 ? runtimeNum : null,
        current_release_title: testCurrentTitle.value.trim() || null,
      }),
    })
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Evaluation failed'
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-semibold">Quality Profiles & Custom Formats</h2>
        <p class="text-sm text-muted-foreground">
          Define upgrade rules, regex/condition scoring, and sync Profilarr or TRaSH Guides natively.
        </p>
      </div>
      <div class="flex flex-wrap gap-1.5">
        <Button
          size="sm"
          :variant="activeTab === 'profiles' ? 'default' : 'outline'"
          @click="activeTab = 'profiles'"
        >
          <SlidersHorizontal class="mr-1.5 size-3.5" />
          Profiles ({{ profiles.length }})
        </Button>
        <Button
          size="sm"
          :variant="activeTab === 'formats' ? 'default' : 'outline'"
          @click="activeTab = 'formats'"
        >
          Custom Formats ({{ formats.length }})
        </Button>
        <Button
          size="sm"
          :variant="activeTab === 'sync' ? 'default' : 'outline'"
          @click="activeTab = 'sync'"
        >
          <RefreshCw class="mr-1.5 size-3.5" />
          Profilarr & TRaSH Sync
        </Button>
        <Button
          size="sm"
          :variant="activeTab === 'tester' ? 'default' : 'outline'"
          @click="activeTab = 'tester'"
        >
          <FlaskConical class="mr-1.5 size-3.5" />
          Score Tester
        </Button>
      </div>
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

    <!-- TAB 1: QUALITY PROFILES -->
    <div v-if="activeTab === 'profiles'" class="space-y-4">
      <div class="flex justify-end">
        <Button size="sm" @click="showNewProfile = !showNewProfile">
          <Plus class="mr-1.5 size-4" />
          New Quality Profile
        </Button>
      </div>

      <Card v-if="showNewProfile">
        <CardHeader>
          <CardTitle class="text-base">Create Quality Profile</CardTitle>
          <CardDescription>Choose allowed qualities and upgrade cutoff.</CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-3">
            <div class="space-y-1.5">
              <Label>Profile Name</Label>
              <Input v-model="newProfileName" placeholder="e.g. 4K Family Friendly" />
            </div>
            <div class="space-y-1.5">
              <Label>Media Type</Label>
              <select
                v-model="newProfileMediaType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
              >
                <option value="any">Any</option>
                <option value="movies">Movies</option>
                <option value="tv">TV Shows</option>
                <option value="anime">Anime</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label>Upgrade Cutoff</Label>
              <select
                v-model="newProfileCutoff"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
              >
                <option v-for="t in canonicalTiers" :key="t" :value="t">{{ t }}</option>
              </select>
            </div>
          </div>

          <div class="space-y-2">
            <Label>Allowed Quality Tiers</Label>
            <div class="flex flex-wrap gap-1.5">
              <button
                v-for="tier in canonicalTiers"
                :key="tier"
                type="button"
                class="rounded-md border px-2.5 py-1 text-xs font-medium transition-colors"
                :class="
                  newProfileAllowed.includes(tier)
                    ? 'border-primary bg-primary text-primary-foreground'
                    : 'border-border bg-muted/40 text-muted-foreground hover:text-foreground'
                "
                @click="toggleAllowedTier(tier)"
              >
                {{ tier }}
              </button>
            </div>
          </div>

          <div class="flex gap-2">
            <Button size="sm" @click="createProfile">Save Profile</Button>
            <Button size="sm" variant="ghost" @click="showNewProfile = false">Cancel</Button>
          </div>
        </CardContent>
      </Card>

      <div class="grid gap-4 md:grid-cols-2">
        <Card v-for="p in profiles" :key="p.id">
          <CardHeader class="pb-3">
            <div class="flex items-start justify-between gap-2">
              <div>
                <CardTitle class="text-base flex items-center gap-2">
                  {{ p.name }}
                  <Badge variant="outline" class="text-[11px] uppercase">{{ p.source }}</Badge>
                </CardTitle>
                <CardDescription>
                  Cutoff: <span class="text-foreground font-medium">{{ p.cutoff_quality }}</span> ·
                  Min CF Score: {{ p.min_format_score }} ·
                  Upgrades: {{ p.upgrade_allowed ? 'On' : 'Off' }}
                </CardDescription>
              </div>
              <Button size="icon" variant="ghost" @click="deleteProfile(p.id)">
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </CardHeader>
          <CardContent class="space-y-3">
            <div class="flex flex-wrap gap-1">
              <Badge
                v-for="q in p.qualities.filter((x) => x.allowed)"
                :key="q.name"
                variant="secondary"
                class="text-xs"
              >
                {{ q.name }}
              </Badge>
            </div>
            <div v-if="Object.keys(p.format_scores).length > 0" class="space-y-1 border-t pt-2">
              <div class="text-xs font-medium text-muted-foreground">Custom Format Scores</div>
              <div class="flex flex-wrap gap-1.5">
                <span
                  v-for="(score, cfId) in p.format_scores"
                  :key="cfId"
                  class="inline-flex items-center gap-1 rounded border px-2 py-0.5 text-xs"
                  :class="
                    score >= 0
                      ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300'
                      : 'border-destructive/30 bg-destructive/10 text-destructive'
                  "
                >
                  {{ formatNameById[cfId] || cfId.slice(0, 8) }}:
                  <strong>{{ score > 0 ? `+${score}` : score }}</strong>
                </span>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- TAB 2: CUSTOM FORMATS -->
    <div v-if="activeTab === 'formats'" class="space-y-4">
      <div class="flex justify-end">
        <Button size="sm" @click="showNewFormat = !showNewFormat">
          <Plus class="mr-1.5 size-4" />
          New Custom Format
        </Button>
      </div>

      <Card v-if="showNewFormat">
        <CardHeader>
          <CardTitle class="text-base">Create Custom Format</CardTitle>
          <CardDescription>Match releases by regex, release group, HDR, audio, or edition.</CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Name</Label>
              <Input v-model="newFormatName" placeholder="e.g. IMAX Enhanced" />
            </div>
            <div class="space-y-1.5">
              <Label>Description</Label>
              <Input v-model="newFormatDesc" placeholder="Optional description" />
            </div>
            <div class="space-y-1.5">
              <Label>Condition Type</Label>
              <select
                v-model="newFormatType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
              >
                <option value="release_title">Release Title (Regex)</option>
                <option value="release_group">Release Group (Regex)</option>
                <option value="hdr">HDR Format</option>
                <option value="audio_codec">Audio Codec</option>
                <option value="video_codec">Video Codec</option>
                <option value="edition">Edition</option>
                <option value="resolution">Resolution</option>
                <option value="source">Source</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label>Pattern / Regex</Label>
              <Input v-model="newFormatPattern" placeholder="e.g. \bIMAX\b" />
            </div>
          </div>
          <label class="flex items-center gap-2 text-sm">
            <input v-model="newFormatNegate" type="checkbox" class="rounded" />
            Negate condition (match when pattern does NOT appear)
          </label>
          <div class="flex gap-2">
            <Button size="sm" @click="createFormat">Save Format</Button>
            <Button size="sm" variant="ghost" @click="showNewFormat = false">Cancel</Button>
          </div>
        </CardContent>
      </Card>

      <div class="grid gap-3 md:grid-cols-2">
        <Card v-for="cf in formats" :key="cf.id">
          <CardHeader class="pb-2">
            <div class="flex items-start justify-between gap-2">
              <div>
                <CardTitle class="text-sm font-semibold flex items-center gap-2">
                  {{ cf.name }}
                  <Badge variant="outline" class="text-[10px] uppercase">{{ cf.source }}</Badge>
                </CardTitle>
                <CardDescription v-if="cf.description" class="text-xs">
                  {{ cf.description }}
                </CardDescription>
              </div>
              <Button size="icon" variant="ghost" @click="deleteFormat(cf.id)">
                <Trash2 class="size-3.5 text-muted-foreground" />
              </Button>
            </div>
          </CardHeader>
          <CardContent>
            <div class="space-y-1">
              <div
                v-for="(c, i) in cf.conditions"
                :key="i"
                class="flex flex-wrap items-center gap-1.5 rounded bg-muted/40 px-2 py-1 text-xs font-mono"
              >
                <Badge variant="secondary" class="text-[10px]">{{ c.condition_type }}</Badge>
                <span v-if="c.negate" class="text-destructive font-semibold">NOT</span>
                <span class="truncate">{{ c.pattern }}</span>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- TAB 3: PROFILARR & TRASH SYNC -->
    <div v-if="activeTab === 'sync'" class="space-y-6">
      <Card>
        <CardHeader>
          <CardTitle class="text-base">Add Community Sync Source</CardTitle>
          <CardDescription>
            Sync Quality Profiles and Custom Formats natively from Profilarr (YAML) or TRaSH Guides (JSON) without external containers.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="flex gap-2">
            <Button
              size="sm"
              :variant="syncKind === 'profilarr' ? 'default' : 'outline'"
              @click="applySyncPreset('profilarr')"
            >
              Profilarr / Dictionarry Preset
            </Button>
            <Button
              size="sm"
              :variant="syncKind === 'trash' ? 'default' : 'outline'"
              @click="applySyncPreset('trash')"
            >
              TRaSH Guides Preset
            </Button>
          </div>
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Source Name</Label>
              <Input v-model="syncName" />
            </div>
            <div class="space-y-1.5">
              <Label>Repository / Mirror URL</Label>
              <Input v-model="syncRepoUrl" />
            </div>
            <div class="space-y-1.5">
              <Label>Branch</Label>
              <Input v-model="syncBranch" />
            </div>
            <div class="space-y-1.5">
              <Label>Target Media Type</Label>
              <select
                v-model="syncMediaType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
              >
                <option value="movies">Movies (Radarr)</option>
                <option value="tv">TV Shows (Sonarr)</option>
                <option value="anime">Anime</option>
              </select>
            </div>
          </div>
          <Button size="sm" @click="addSyncSource">
            <Plus class="mr-1.5 size-4" />
            Add Sync Source
          </Button>
        </CardContent>
      </Card>

      <div v-if="syncSources.length > 0" class="space-y-3">
        <Card v-for="s in syncSources" :key="s.id">
          <CardContent class="flex flex-wrap items-center justify-between gap-3 py-4">
            <div class="space-y-1">
              <div class="flex items-center gap-2 font-medium">
                {{ s.name }}
                <Badge variant="outline" class="uppercase text-[10px]">{{ s.kind }}</Badge>
                <Badge variant="secondary" class="text-[10px]">{{ s.media_type }}</Badge>
              </div>
              <div class="text-xs text-muted-foreground font-mono">{{ s.repo_url }} ({{ s.branch }})</div>
              <div v-if="s.last_status" class="text-xs text-muted-foreground">
                Last sync: {{ s.last_status }}
                <span v-if="s.last_error" class="text-destructive"> — {{ s.last_error }}</span>
              </div>
            </div>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="outline" :disabled="syncingId === s.id" @click="runSync(s.id)">
                <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': syncingId === s.id }" />
                {{ syncingId === s.id ? 'Syncing…' : 'Sync Now' }}
              </Button>
              <Button size="icon" variant="ghost" @click="removeSyncSource(s.id)">
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">Direct Paste / Import</CardTitle>
          <CardDescription>
            Paste a single Profilarr YAML or TRaSH Guides JSON Custom Format / Quality Profile to import immediately.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <div class="flex gap-3">
            <select
              v-model="importKind"
              class="h-9 rounded-md border border-input bg-background px-3 text-sm"
            >
              <option value="profilarr">Profilarr YAML</option>
              <option value="trash">TRaSH Guides JSON</option>
            </select>
            <select
              v-model="importMediaType"
              class="h-9 rounded-md border border-input bg-background px-3 text-sm"
            >
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="any">Any</option>
            </select>
          </div>
          <textarea
            v-model="importPayload"
            rows="6"
            placeholder="Paste Profilarr YAML or TRaSH JSON here..."
            class="w-full rounded-md border border-input bg-background p-3 font-mono text-xs"
          />
          <Button size="sm" :disabled="importing || !importPayload.trim()" @click="runDirectImport">
            <Upload class="mr-1.5 size-3.5" />
            {{ importing ? 'Importing…' : 'Import Payload' }}
          </Button>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 4: INTERACTIVE RELEASE SCORE TESTER -->
    <div v-if="activeTab === 'tester'" class="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle class="text-base">Interactive Release Score Tester</CardTitle>
          <CardDescription>
            Test how Marquee parses, scores, accepts/rejects, and upgrades any release filename against your Quality Profiles.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-3">
            <div class="space-y-1.5">
              <Label>Quality Profile</Label>
              <select
                v-model="testProfileId"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
              >
                <option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label>File Size (GB, optional)</Label>
              <Input v-model="testSizeGb" type="number" step="0.5" placeholder="e.g. 68" />
            </div>
            <div class="space-y-1.5">
              <Label>Runtime (mins, optional)</Label>
              <Input v-model="testRuntimeMins" type="number" placeholder="e.g. 166" />
            </div>
          </div>

          <div class="space-y-1.5">
            <Label>Candidate Release Filename</Label>
            <Input v-model="testReleaseTitle" class="font-mono text-xs" />
          </div>

          <div class="space-y-1.5">
            <Label>Current On-Disk Release (optional — tests Upgrade Decision)</Label>
            <Input
              v-model="testCurrentTitle"
              placeholder="e.g. Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.H.265-NTb.mkv"
              class="font-mono text-xs"
            />
          </div>

          <Button size="sm" @click="evaluateRelease">
            <FlaskConical class="mr-1.5 size-4" />
            Evaluate Release
          </Button>

          <div v-if="testResult" class="space-y-3 rounded-lg border bg-muted/20 p-4">
            <div class="flex flex-wrap items-center gap-2">
              <Badge
                :variant="testResult.evaluation.accepted ? 'default' : 'destructive'"
                class="gap-1"
              >
                <Check v-if="testResult.evaluation.accepted" class="size-3" />
                <X v-else class="size-3" />
                {{ testResult.evaluation.accepted ? 'ACCEPTED' : 'REJECTED' }}
              </Badge>
              <Badge variant="outline">Quality: {{ testResult.evaluation.quality }}</Badge>
              <Badge variant="secondary">
                Total CF Score:
                {{
                  testResult.evaluation.custom_format_score > 0
                    ? `+${testResult.evaluation.custom_format_score}`
                    : testResult.evaluation.custom_format_score
                }}
              </Badge>
            </div>

            <div
              v-if="testResult.evaluation.matched_formats.length > 0"
              class="flex flex-wrap gap-1.5"
            >
              <Badge
                v-for="mf in testResult.evaluation.matched_formats"
                :key="mf.id"
                variant="outline"
                class="text-xs"
              >
                {{ mf.name }} ({{ mf.score > 0 ? `+${mf.score}` : mf.score }})
              </Badge>
            </div>

            <ul
              v-if="testResult.evaluation.rejection_reasons.length > 0"
              class="list-disc pl-5 text-xs text-destructive space-y-1"
            >
              <li v-for="(r, idx) in testResult.evaluation.rejection_reasons" :key="idx">
                {{ r }}
              </li>
            </ul>

            <div
              v-if="testResult.upgrade_decision"
              class="rounded border px-3 py-2 text-xs"
              :class="
                testResult.upgrade_decision.should_upgrade
                  ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                  : 'border-border bg-muted/40 text-muted-foreground'
              "
            >
              <strong>Upgrade Decision:</strong>
              {{ testResult.upgrade_decision.should_upgrade ? 'UPGRADE' : 'KEEP CURRENT' }} —
              {{ testResult.upgrade_decision.reason }}
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>
