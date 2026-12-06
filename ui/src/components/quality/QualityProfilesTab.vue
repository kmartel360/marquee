<script setup lang="ts">
import {
  Check,
  FlaskConical,
  Plus,
  Save,
  Search,
  Sparkles,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { apiFetch } from '@/lib/api'
import {
  CATEGORY_LABELS,
  CATEGORY_ORDER,
  type CustomFormat,
  type GlobalSizeLimits,
  type QualityProfile,
  STANCES,
  type SimulationResponse,
  formatSizeFromMbMin,
  qualityDisplayLabel,
  scoreToStance,
} from '@/lib/quality'

const props = defineProps<{
  profiles: QualityProfile[]
  formats: CustomFormat[]
  sizeLimits: GlobalSizeLimits
}>()

const emit = defineEmits<{
  reload: []
  openCatalog: []
  notify: [message: string]
  error: [message: string]
}>()

const selectedId = ref<string>('')
const draft = ref<QualityProfile | null>(null)
const dirty = ref(false)
const saving = ref(false)
const showRawScores = ref(false)
const profileSearch = ref('')

// Live Simulator state
const simulation = ref<SimulationResponse | null>(null)
const simulating = ref(false)
const customReleaseTitle = ref('')
const customSizeGb = ref('14')
const simRuntimeMins = ref(120)

// New Profile modal/card
const showNewProfile = ref(false)
const newProfileName = ref('')
const newProfileMediaType = ref('any')
const newProfileCutoff = ref('Bluray-1080p')

// New Custom Format (Advanced)
const showNewFormat = ref(false)
const newFormatName = ref('')
const newFormatDesc = ref('')
const newFormatType = ref('release_title')
const newFormatPattern = ref('')
const newFormatNegate = ref(false)
const newFormatIncludeWhenRenaming = ref(false)
const togglingFormatId = ref<string | null>(null)
const editingLimitsTier = ref<string | null>(null)

const filteredProfiles = computed(() => {
  const q = profileSearch.value.trim().toLowerCase()
  if (!q) return props.profiles
  return props.profiles.filter(
    (p) => p.name.toLowerCase().includes(q) || p.source.toLowerCase().includes(q),
  )
})

function cloneProfile(p: QualityProfile): QualityProfile {
  return JSON.parse(JSON.stringify(p)) as QualityProfile
}

watch(
  () => props.profiles,
  (list) => {
    if (!list.length) {
      selectedId.value = ''
      draft.value = null
      return
    }
    const existing = list.find((p) => p.id === selectedId.value)
    const target = existing ?? list[0]
    selectedId.value = target.id
    if (!dirty.value) {
      draft.value = cloneProfile(target)
      void runSimulation()
    }
  },
  { immediate: true, deep: true },
)

function selectProfile(p: QualityProfile) {
  selectedId.value = p.id
  draft.value = cloneProfile(p)
  dirty.value = false
  void runSimulation()
}

let simTimer: ReturnType<typeof setTimeout> | null = null
function scheduleSimulation() {
  if (simTimer) clearTimeout(simTimer)
  simTimer = setTimeout(() => {
    void runSimulation()
  }, 180)
}

async function runSimulation() {
  if (!draft.value) return
  simulating.value = true
  try {
    const parsedGb = Number(customSizeGb.value)
    simulation.value = await apiFetch<SimulationResponse>('/api/v1/quality/simulate', {
      method: 'POST',
      body: JSON.stringify({
        draft_profile: draft.value,
        custom_release_title: customReleaseTitle.value.trim() || null,
        custom_size_gb: Number.isFinite(parsedGb) && parsedGb > 0 ? parsedGb : null,
        runtime_mins: simRuntimeMins.value,
      }),
    })
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Simulation failed')
  } finally {
    simulating.value = false
  }
}

function toggleTierAllowed(idx: number) {
  if (!draft.value) return
  const tier = draft.value.qualities[idx]
  if (tier.allowed) {
    const otherAllowed = draft.value.qualities.filter((q, i) => i !== idx && q.allowed)
    if (otherAllowed.length === 0) {
      emit('error', 'At least one quality tier must remain allowed.')
      return
    }
    tier.allowed = false
    if (draft.value.cutoff_quality === tier.name) {
      draft.value.cutoff_quality = otherAllowed[0].name
    }
  } else {
    tier.allowed = true
  }
  dirty.value = true
  scheduleSimulation()
}

function setCutoff(name: string) {
  if (!draft.value) return
  const tier = draft.value.qualities.find((q) => q.name === name)
  if (tier && !tier.allowed) {
    tier.allowed = true
  }
  draft.value.cutoff_quality = name
  dirty.value = true
  scheduleSimulation()
}

function setFormatScore(cfId: string, score: number) {
  if (!draft.value) return
  if (score === 0) {
    delete draft.value.format_scores[cfId]
  } else {
    draft.value.format_scores[cfId] = score
  }
  dirty.value = true
  scheduleSimulation()
}

function getFormatScore(cfId: string): number {
  return draft.value?.format_scores[cfId] ?? 0
}

function tierSizeHint(tier: QualityProfile['qualities'][number]): {
  label: string
  isOverride: boolean
} {
  const globalLim = props.sizeLimits.tiers.find((t) => t.name === tier.name)
  const hasOverride = tier.min_mb_per_min !== null || tier.max_mb_per_min !== null
  const effMin = tier.min_mb_per_min ?? globalLim?.min_mb_per_min ?? 0
  const effMax = tier.max_mb_per_min !== null ? tier.max_mb_per_min : (globalLim?.max_mb_per_min ?? null)
  if (!hasOverride && !globalLim) {
    return { label: '', isOverride: false }
  }
  return {
    label: `${formatSizeFromMbMin(effMin, 120)} – ${formatSizeFromMbMin(effMax, 120)}`,
    isOverride: hasOverride,
  }
}

function updateTierLimit(idx: number, field: 'min_mb_per_min' | 'max_mb_per_min', raw: string) {
  if (!draft.value) return
  const trimmed = raw.trim()
  if (trimmed === '') {
    draft.value.qualities[idx][field] = null
  } else {
    const parsed = Number(trimmed)
    if (Number.isFinite(parsed) && parsed >= 0) {
      draft.value.qualities[idx][field] = parsed
    }
  }
  dirty.value = true
  scheduleSimulation()
}

function resetTierLimits(idx: number) {
  if (!draft.value) return
  draft.value.qualities[idx].min_mb_per_min = null
  draft.value.qualities[idx].max_mb_per_min = null
  dirty.value = true
  scheduleSimulation()
}

const groupedFormats = computed(() => {
  const groups: { key: string; label: string; items: CustomFormat[] }[] = []
  for (const cat of CATEGORY_ORDER) {
    const items = props.formats.filter((f) => (f.category || 'other') === cat)
    if (items.length > 0) {
      groups.push({ key: cat, label: CATEGORY_LABELS[cat] ?? cat, items })
    }
  }
  return groups
})

async function saveProfile() {
  if (!draft.value) return
  saving.value = true
  try {
    await apiFetch(`/api/v1/quality/profiles/${draft.value.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: draft.value.name,
        media_type: draft.value.media_type,
        upgrade_allowed: draft.value.upgrade_allowed,
        cutoff_quality: draft.value.cutoff_quality,
        min_format_score: draft.value.min_format_score,
        cutoff_format_score: draft.value.cutoff_format_score,
        min_upgrade_increment: draft.value.min_upgrade_increment,
        qualities: draft.value.qualities,
        format_scores: draft.value.format_scores,
      }),
    })
    dirty.value = false
    emit('notify', `Saved changes to '${draft.value.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to save profile')
  } finally {
    saving.value = false
  }
}

async function createNewProfile() {
  if (!newProfileName.value.trim()) return
  saving.value = true
  try {
    const created = await apiFetch<QualityProfile>('/api/v1/quality/profiles', {
      method: 'POST',
      body: JSON.stringify({
        name: newProfileName.value.trim(),
        media_type: newProfileMediaType.value,
        upgrade_allowed: true,
        cutoff_quality: newProfileCutoff.value,
        min_format_score: 0,
        cutoff_format_score: 10000,
        min_upgrade_increment: 1,
        qualities: [],
        format_scores: {},
      }),
    })
    showNewProfile.value = false
    newProfileName.value = ''
    selectedId.value = created.id
    draft.value = created
    dirty.value = false
    emit('notify', `Created profile '${created.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to create profile')
  } finally {
    saving.value = false
  }
}

async function deleteActiveProfile() {
  if (!draft.value) return
  const target = draft.value
  saving.value = true
  try {
    await apiFetch(`/api/v1/quality/profiles/${target.id}`, { method: 'DELETE' })
    dirty.value = false
    selectedId.value = ''
    emit('notify', `Deleted profile '${target.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to delete profile')
  } finally {
    saving.value = false
  }
}

async function createCustomFormat() {
  if (!newFormatName.value.trim() || !newFormatPattern.value.trim()) return
  saving.value = true
  try {
    await apiFetch('/api/v1/quality/formats', {
      method: 'POST',
      body: JSON.stringify({
        name: newFormatName.value.trim(),
        description: newFormatDesc.value.trim() || null,
        include_when_renaming: newFormatIncludeWhenRenaming.value,
        conditions: [
          {
            name: newFormatName.value.trim(),
            condition_type: newFormatType.value,
            pattern: newFormatPattern.value.trim(),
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
    newFormatIncludeWhenRenaming.value = false
    showNewFormat.value = false
    emit('notify', 'Created custom format.')
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to create custom format')
  } finally {
    saving.value = false
  }
}

async function toggleFormatIncludeWhenRenaming(cf: CustomFormat) {
  togglingFormatId.value = cf.id
  try {
    const next = !cf.include_when_renaming
    await apiFetch(`/api/v1/quality/formats/${cf.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: cf.name,
        description: cf.description,
        include_when_renaming: next,
        conditions: cf.conditions,
      }),
    })
    emit('notify', `${next ? 'Enabled' : 'Disabled'} renaming tag for '${cf.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to update custom format')
  } finally {
    togglingFormatId.value = null
  }
}

function sourceBadgeLabel(src: string): string {
  if (src === 'trash') return 'TRaSH'
  if (src === 'profilarr') return 'Profilarr'
  if (src === 'builtin') return 'Built-in'
  return 'Custom'
}
</script>

<template>
  <div class="space-y-5">
    <!-- Top Profile Selector Bar (Unlimited Profiles) -->
    <div class="space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            Your Profiles ({{ profiles.length }})
          </span>
          <div v-if="profiles.length > 6" class="relative">
            <Search class="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-muted-foreground" />
            <Input
              v-model="profileSearch"
              placeholder="Filter profiles..."
              class="h-9 sm:h-7 pl-8 text-base sm:text-xs w-48"
            />
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <label class="flex items-center gap-2 text-xs px-2.5 py-1.5 rounded-md border border-border bg-card cursor-pointer select-none">
            <input v-model="showRawScores" type="checkbox" class="accent-primary" />
            <span>Show Raw TRaSH / Profilarr Scores</span>
          </label>
          <Button size="sm" variant="outline" @click="emit('openCatalog')">
            <Sparkles class="mr-1.5 h-3.5 w-3.5" />
            Add from TRaSH / Profilarr
          </Button>
          <Button size="sm" @click="showNewProfile = !showNewProfile">
            <Plus class="mr-1.5 h-3.5 w-3.5" />
            New Profile
          </Button>
        </div>
      </div>

      <!-- Inline New Profile Card -->
      <Card v-if="showNewProfile" class="border-primary/40">
        <CardContent class="pt-4 grid gap-3 sm:grid-cols-4 items-end">
          <div class="sm:col-span-2 space-y-1">
            <Label class="text-xs">Profile Name</Label>
            <Input v-model="newProfileName" placeholder="e.g. 4K Streaming (Family)" />
          </div>
          <div class="space-y-1">
            <Label class="text-xs">Media Type</Label>
            <select
              v-model="newProfileMediaType"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option value="any">Movies &amp; TV</option>
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="anime">Anime</option>
            </select>
          </div>
          <div class="flex gap-2">
            <Button size="sm" class="flex-1" :disabled="saving" @click="createNewProfile">
              Create
            </Button>
            <Button size="sm" variant="ghost" @click="showNewProfile = false">
              <X class="h-4 w-4" />
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- Profile Cards Grid -->
      <div class="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
        <button
          v-for="p in filteredProfiles"
          :key="p.id"
          type="button"
          class="text-left rounded-xl border p-3 transition-colors"
          :class="
            selectedId === p.id
              ? 'border-primary bg-primary/5 ring-1 ring-primary'
              : 'border-border bg-card hover:border-muted-foreground/50'
          "
          @click="selectProfile(p)"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="text-sm font-semibold truncate">{{ p.name }}</span>
            <Badge
              :variant="p.source === 'trash' || p.source === 'profilarr' ? 'default' : 'secondary'"
              class="text-[10px] shrink-0"
            >
              {{ sourceBadgeLabel(p.source) }}
            </Badge>
          </div>
          <div class="mt-1 flex items-center justify-between text-xs text-muted-foreground">
            <span>Target: {{ qualityDisplayLabel(p.cutoff_quality) }}</span>
            <span class="capitalize">{{ p.media_type }}</span>
          </div>
        </button>
      </div>
    </div>

    <!-- Active Profile Unified Workspace -->
    <template v-if="draft">
      <!-- Plain-English Outcome Banner -->
      <Card>
        <CardHeader class="pb-3">
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <CardTitle class="text-lg">{{ draft.name }}</CardTitle>
                <Badge variant="outline" class="text-xs capitalize">{{ draft.media_type }}</Badge>
                <Badge variant="secondary" class="text-xs">{{ sourceBadgeLabel(draft.source) }}</Badge>
              </div>
              <CardDescription class="text-sm">
                {{ simulation?.summary.narrative ?? 'Evaluating profile...' }}
              </CardDescription>
            </div>
            <div class="flex items-center gap-2">
              <Button v-if="dirty" size="sm" :disabled="saving" @click="saveProfile">
                <Save class="mr-1.5 h-3.5 w-3.5" />
                Save Changes
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="text-destructive hover:text-destructive"
                :disabled="saving"
                @click="deleteActiveProfile"
              >
                <Trash2 class="h-4 w-4" />
              </Button>
            </div>
          </div>
        </CardHeader>
        <CardContent v-if="simulation" class="pt-0">
          <div class="grid gap-3 md:grid-cols-3 pt-3 border-t border-border">
            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-2">
              <div class="text-xs font-semibold text-emerald-500">✓ Will Download</div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="q in simulation.summary.will_download"
                  :key="q"
                  variant="outline"
                  class="text-[11px] border-emerald-500/40 text-emerald-400"
                >
                  {{ q }}
                </Badge>
                <span v-if="!simulation.summary.will_download.length" class="text-xs text-muted-foreground">
                  Nothing allowed
                </span>
              </div>
            </div>

            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-2">
              <div class="text-xs font-semibold text-destructive">✕ Always Ignored / Blocked</div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="b in simulation.summary.will_block"
                  :key="b"
                  variant="outline"
                  class="text-[11px] border-destructive/40 text-destructive"
                >
                  {{ b }}
                </Badge>
              </div>
            </div>

            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-1.5">
              <div class="text-xs font-semibold text-primary">↑ Upgrade Story</div>
              <p class="text-xs text-muted-foreground leading-relaxed">
                {{ simulation.summary.upgrade_story }}
              </p>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- Two-Column Workspace: Left = Step 1 + Step 2, Right = Live Release Simulator -->
      <div class="grid gap-5 lg:grid-cols-12 items-start">
        <div class="lg:col-span-7 space-y-5">
          <!-- Step 1: Allowed Qualities & Upgrade Target -->
          <Card>
            <CardHeader class="pb-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">Step 1</Badge>
                  <CardTitle class="text-sm">Allowed Qualities &amp; Upgrade Target</CardTitle>
                </div>
                <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                  <input
                    v-model="draft.upgrade_allowed"
                    type="checkbox"
                    class="accent-primary"
                    @change="dirty = true; scheduleSimulation()"
                  />
                  Allow automatic upgrades
                </label>
              </div>
              <CardDescription class="text-xs">
                Ordered highest to lowest priority. Check qualities to allow, and click <strong>Set Target</strong> to move the upgrade finish line.
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-1.5">
              <div
                v-for="(tier, idx) in draft.qualities"
                :key="tier.name"
                class="rounded-lg border px-3 py-2 transition-colors space-y-2"
                :class="
                  tier.allowed
                    ? 'border-border bg-muted/20'
                    : 'border-dashed border-border/70 opacity-60'
                "
              >
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-2 min-w-0">
                    <input
                      type="checkbox"
                      :checked="tier.allowed"
                      class="accent-primary cursor-pointer"
                      @change="toggleTierAllowed(idx)"
                    />
                    <span class="text-xs font-medium">{{ qualityDisplayLabel(tier.name) }}</span>
                    <span v-if="showRawScores" class="text-[11px] font-mono text-muted-foreground">
                      {{ tier.name }}
                    </span>
                    <Badge
                      v-if="tier.allowed && tier.name === draft.cutoff_quality"
                      class="text-[10px]"
                    >
                      ★ Upgrade Target
                    </Badge>
                    <Badge
                      v-if="tierSizeHint(tier).isOverride"
                      variant="outline"
                      class="text-[10px] border-amber-500/40 text-amber-400"
                    >
                      Custom Limits
                    </Badge>
                  </div>
                  <div class="flex flex-wrap items-center gap-2 shrink-0">
                    <span class="text-[11px] text-muted-foreground">
                      {{ tierSizeHint(tier).label }}
                    </span>
                    <Button
                      v-if="tier.allowed && (showRawScores || tierSizeHint(tier).isOverride)"
                      size="sm"
                      variant="ghost"
                      class="h-6 px-2 text-[11px]"
                      @click="editingLimitsTier = editingLimitsTier === tier.name ? null : tier.name"
                    >
                      {{ editingLimitsTier === tier.name ? 'Hide Limits' : 'Limits' }}
                    </Button>
                    <Button
                      v-if="tier.allowed && tier.name !== draft.cutoff_quality"
                      size="sm"
                      variant="outline"
                      class="h-6 px-2 text-[11px]"
                      @click="setCutoff(tier.name)"
                    >
                      Set Target
                    </Button>
                  </div>
                </div>

                <div
                  v-if="editingLimitsTier === tier.name"
                  class="grid grid-cols-1 gap-2 border-t border-border/60 pt-2 sm:grid-cols-3"
                >
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">Min MB/min (blank = global)</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.min_mb_per_min ?? ''"
                      placeholder="Global default"
                      class="h-9 sm:h-7 text-base sm:text-xs font-mono"
                      @update:model-value="updateTierLimit(idx, 'min_mb_per_min', String($event ?? ''))"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">Max MB/min (blank = global)</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.max_mb_per_min ?? ''"
                      placeholder="Global default"
                      class="h-9 sm:h-7 text-base sm:text-xs font-mono"
                      @update:model-value="updateTierLimit(idx, 'max_mb_per_min', String($event ?? ''))"
                    />
                  </div>
                  <div class="flex items-end">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      class="h-9 sm:h-7 w-full text-xs"
                      :disabled="!tierSizeHint(tier).isOverride"
                      @click="resetTierLimits(idx)"
                    >
                      Reset to Global
                    </Button>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>

          <!-- Step 2: Grouped Preferences & Filters (Custom Formats) -->
          <Card>
            <CardHeader class="pb-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">Step 2</Badge>
                  <CardTitle class="text-sm">Preferences &amp; Filters (Custom Formats)</CardTitle>
                </div>
                <Button
                  v-if="showRawScores"
                  size="sm"
                  variant="outline"
                  class="h-7 text-xs"
                  @click="showNewFormat = !showNewFormat"
                >
                  <Plus class="mr-1 h-3 w-3" />
                  New Regex Format
                </Button>
              </div>
              <CardDescription class="text-xs">
                Powered 1-to-1 by TRaSH Guides &amp; Profilarr formats, grouped by meaning. Pick a stance—or enable Raw Scores above for exact numbers.
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-4">
              <!-- Advanced Raw Thresholds -->
              <div
                v-if="showRawScores"
                class="grid gap-3 sm:grid-cols-3 rounded-lg border border-border bg-muted/20 p-3"
              >
                <div class="space-y-1">
                  <Label class="text-[11px] font-mono">minFormatScore</Label>
                  <Input
                    v-model.number="draft.min_format_score"
                    type="number"
                    class="h-9 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                </div>
                <div class="space-y-1">
                  <Label class="text-[11px] font-mono">cutoffFormatScore</Label>
                  <Input
                    v-model.number="draft.cutoff_format_score"
                    type="number"
                    class="h-9 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                </div>
                <div class="space-y-1">
                  <Label class="text-[11px] font-mono">minUpgradeIncrement</Label>
                  <Input
                    v-model.number="draft.min_upgrade_increment"
                    type="number"
                    class="h-9 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                </div>
              </div>

              <!-- Optional New Custom Format Creator (Advanced) -->
              <div
                v-if="showRawScores && showNewFormat"
                class="rounded-lg border border-primary/40 bg-muted/20 p-3 space-y-2.5"
              >
                <div class="text-xs font-semibold">Create Custom Format</div>
                <div class="grid gap-2 sm:grid-cols-2">
                  <Input
                    v-model="newFormatName"
                    placeholder="Format name (e.g. IMAX Enhanced)"
                    class="h-9 sm:h-8 text-base sm:text-xs"
                  />
                  <select
                    v-model="newFormatType"
                    class="flex h-9 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  >
                    <option value="release_title">Release Title Regex</option>
                    <option value="release_group">Release Group</option>
                    <option value="hdr">HDR / DV</option>
                    <option value="audio_codec">Audio Codec</option>
                    <option value="video_codec">Video Codec</option>
                    <option value="edition">Edition</option>
                  </select>
                </div>
                <Input
                  v-model="newFormatPattern"
                  placeholder="Regex or token (e.g. \bIMAX\b)"
                  class="h-9 sm:h-8 text-base sm:text-xs font-mono"
                />
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-3">
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatNegate" type="checkbox" class="accent-primary" />
                      Negate (match when NOT present)
                    </label>
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatIncludeWhenRenaming" type="checkbox" class="accent-primary" />
                      Include when renaming
                    </label>
                  </div>
                  <Button size="sm" class="h-7 text-xs" :disabled="saving" @click="createCustomFormat">
                    Add Format
                  </Button>
                </div>
              </div>

              <!-- Grouped Custom Formats -->
              <div v-for="group in groupedFormats" :key="group.key" class="space-y-2">
                <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                  {{ group.label }}
                </div>
                <div
                  v-for="cf in group.items"
                  :key="cf.id"
                  class="rounded-lg border border-border bg-muted/15 p-2.5 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-2"
                >
                  <div class="min-w-0">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="text-xs font-medium">{{ cf.name }}</span>
                      <Badge
                        v-if="cf.include_when_renaming"
                        variant="outline"
                        class="text-[10px] text-muted-foreground"
                      >
                        Rename
                      </Badge>
                    </div>
                    <div
                      v-if="cf.description && !showRawScores"
                      class="text-[11px] text-muted-foreground truncate"
                    >
                      {{ cf.description }}
                    </div>
                    <div v-if="showRawScores" class="flex flex-wrap items-center gap-3 text-[11px] font-mono text-muted-foreground mt-0.5">
                      <span>{{ cf.source }} · {{ cf.conditions.length }} condition(s)</span>
                      <label class="inline-flex cursor-pointer items-center gap-1 font-sans">
                        <input
                          type="checkbox"
                          class="accent-primary"
                          :checked="cf.include_when_renaming"
                          :disabled="togglingFormatId === cf.id"
                          @change="toggleFormatIncludeWhenRenaming(cf)"
                        />
                        <span>Include when renaming</span>
                      </label>
                    </div>
                  </div>
                  <div class="flex flex-wrap items-center gap-1 shrink-0">
                    <template v-if="showRawScores">
                      <Input
                        type="number"
                        :model-value="getFormatScore(cf.id)"
                        class="h-9 sm:h-7 w-24 text-base sm:text-xs font-mono"
                        @update:model-value="setFormatScore(cf.id, Number($event) || 0)"
                      />
                    </template>
                    <template v-else>
                      <button
                        v-for="st in STANCES"
                        :key="st.key"
                        type="button"
                        class="text-[11px] px-2 py-1 rounded-md border transition-colors"
                        :class="
                          scoreToStance(getFormatScore(cf.id)) === st.key
                            ? st.key === 'never'
                              ? 'border-destructive/50 bg-destructive/15 text-destructive font-semibold'
                              : st.key === 'avoid'
                                ? 'border-amber-500/50 bg-amber-500/15 text-amber-400 font-semibold'
                                : st.key === 'top'
                                  ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-400 font-semibold'
                                  : st.key === 'prefer'
                                    ? 'border-primary/50 bg-primary/15 text-primary font-semibold'
                                    : 'border-border bg-muted text-foreground font-semibold'
                            : 'border-border text-muted-foreground hover:text-foreground'
                        "
                        @click="setFormatScore(cf.id, st.score)"
                      >
                        {{ st.label }}
                      </button>
                    </template>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>
        </div>

        <!-- Right Column: Live Release Simulator -->
        <div class="lg:col-span-5 lg:sticky lg:top-4 space-y-4">
          <Card>
            <CardHeader class="pb-3">
              <div class="flex items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">Live Preview</Badge>
                  <CardTitle class="text-sm">What Happens to Real Releases?</CardTitle>
                </div>
                <span v-if="simulating" class="text-[11px] text-muted-foreground">Updating...</span>
              </div>
              <CardDescription class="text-xs">
                Evaluated live by Marquee's real scorer against sample indexer releases (plus any release you paste below).
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-3">
              <!-- Optional Custom Release Input -->
              <div class="flex gap-1.5">
                <Input
                  v-model="customReleaseTitle"
                  placeholder="Test any release name..."
                  class="h-9 sm:h-8 text-base sm:text-xs font-mono"
                  @keyup.enter="runSimulation"
                />
                <Input
                  v-model="customSizeGb"
                  type="number"
                  step="0.5"
                  class="h-9 sm:h-8 w-20 sm:w-16 text-base sm:text-xs font-mono"
                  title="Size in GB"
                />
                <Button size="sm" variant="outline" class="h-8 px-2.5" @click="runSimulation">
                  <FlaskConical class="h-3.5 w-3.5" />
                </Button>
              </div>

              <!-- Best Pick Callout -->
              <div
                v-if="simulation?.best_pick"
                class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 p-3 space-y-1"
              >
                <div class="text-xs font-semibold text-emerald-400 flex items-center gap-1.5">
                  <Check class="h-3.5 w-3.5" />
                  Marquee Would Grab First: {{ simulation.best_pick.quality_label }} ({{ simulation.best_pick.size_gb }} GB)
                </div>
                <div class="text-[11px] font-mono text-muted-foreground truncate">
                  {{ simulation.best_pick.raw_title }}
                </div>
              </div>
              <div
                v-else-if="simulation"
                class="rounded-lg border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
              >
                No sample release would be grabbed with your current rules.
              </div>

              <!-- Ranked Release List -->
              <div v-if="simulation" class="space-y-2 max-h-[620px] overflow-y-auto pr-1">
                <div
                  v-for="rel in simulation.releases"
                  :key="rel.raw_title"
                  class="rounded-lg border p-2.5 space-y-1.5"
                  :class="
                    rel.is_best_pick
                      ? 'border-emerald-500/50 bg-emerald-500/5'
                      : rel.accepted
                        ? 'border-border bg-muted/15'
                        : 'border-dashed border-border/70 opacity-75'
                  "
                >
                  <div class="flex items-start justify-between gap-2">
                    <div class="min-w-0">
                      <div class="flex flex-wrap items-center gap-1.5 text-xs">
                        <span class="font-semibold">{{ rel.quality_label }}</span>
                        <span class="text-muted-foreground">· {{ rel.size_gb }} GB</span>
                        <span v-if="showRawScores" class="font-mono text-muted-foreground">
                          · Score {{ rel.custom_format_score > 0 ? '+' : '' }}{{ rel.custom_format_score }}
                        </span>
                      </div>
                      <div class="text-[11px] font-mono text-muted-foreground truncate" :title="rel.raw_title">
                        {{ rel.raw_title }}
                      </div>
                    </div>
                    <Badge
                      :variant="rel.is_best_pick ? 'default' : rel.accepted ? 'secondary' : 'destructive'"
                      class="text-[10px] shrink-0"
                    >
                      {{ rel.is_best_pick ? '#1 Best Pick' : rel.accepted ? `Accepted (#${rel.rank})` : 'Blocked' }}
                    </Badge>
                  </div>
                  <div class="text-[11px] pt-1 border-t border-border/60">
                    <span v-if="!rel.accepted" class="text-destructive">
                      {{ rel.rejection_reasons[0] }}
                    </span>
                    <span v-else-if="rel.matched_formats.length" class="text-muted-foreground">
                      Matches:
                      <span
                        v-for="(mf, i) in rel.matched_formats"
                        :key="mf.id"
                        :class="mf.score > 0 ? 'text-emerald-400' : mf.score < 0 ? 'text-amber-400' : ''"
                      >
                        {{ mf.name }}<template v-if="showRawScores"> ({{ mf.score > 0 ? '+' : '' }}{{ mf.score }})</template><template v-if="i < rel.matched_formats.length - 1"> · </template>
                      </span>
                    </span>
                    <span v-else class="text-muted-foreground">Clean baseline release</span>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>
        </div>
      </div>
    </template>
  </div>
</template>
