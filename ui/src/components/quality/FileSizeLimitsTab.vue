<script setup lang="ts">
import { Check, HardDrive, Save } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()
import {
  type GlobalSizeLimits,
  type TierSizeLimit,
  formatSizeFromMbMin,
  qualityDisplayLabel,
} from '@/lib/quality'

const props = defineProps<{
  sizeLimits: GlobalSizeLimits
}>()

const emit = defineEmits<{
  updated: [limits: GlobalSizeLimits]
  notify: [message: string]
  error: [message: string]
}>()

interface TierSample {
  label: string
  mbMin: number
}

interface TierMeta {
  id: string
  group: '4K (2160p)' | 'Full HD (1080p)' | 'HD (720p)' | 'Legacy / SD'
  scaleMaxMbMin: number
  samples: TierSample[]
}

const TIER_META: TierMeta[] = [
  {
    id: 'Remux-2160p',
    group: '4K (2160p)',
    scaleMaxMbMin: 600,
    samples: [
      { label: 'Suspicious / Re-encoded "Remux"', mbMin: 110 },
      { label: 'Typical 4K Remux (FraMeSToR)', mbMin: 390 },
      { label: 'Massive 3-hour IMAX Remux', mbMin: 560 },
    ],
  },
  {
    id: 'Bluray-2160p',
    group: '4K (2160p)',
    scaleMaxMbMin: 400,
    samples: [
      { label: 'Over-compressed 4K mini-encode', mbMin: 35 },
      { label: 'Clean 4K Blu-ray (DON / CtrlHD)', mbMin: 165 },
      { label: 'High-bitrate 4K Blu-ray encode', mbMin: 290 },
    ],
  },
  {
    id: 'WEBDL-2160p',
    group: '4K (2160p)',
    scaleMaxMbMin: 300,
    samples: [
      { label: 'Low-bitrate 4K stream rip', mbMin: 22 },
      { label: 'Apple TV+ / Movies Anywhere 4K', mbMin: 120 },
      { label: 'Sony Bravia Core 4K WEB-DL', mbMin: 240 },
    ],
  },
  {
    id: 'WEBRip-2160p',
    group: '4K (2160p)',
    scaleMaxMbMin: 300,
    samples: [
      { label: 'Tiny low-bitrate 4K WEBRip', mbMin: 20 },
      { label: 'Standard 4K WEBRip', mbMin: 110 },
      { label: 'Oversized 4K WEBRip', mbMin: 230 },
    ],
  },
  {
    id: 'Remux-1080p',
    group: 'Full HD (1080p)',
    scaleMaxMbMin: 350,
    samples: [
      { label: 'Too small for real 1080p Remux', mbMin: 60 },
      { label: 'Standard 1080p Remux', mbMin: 195 },
      { label: 'Dual-audio heavy 1080p Remux', mbMin: 290 },
    ],
  },
  {
    id: 'Bluray-1080p',
    group: 'Full HD (1080p)',
    scaleMaxMbMin: 300,
    samples: [
      { label: 'Micro-encode (YTS / PSA)', mbMin: 16 },
      { label: 'x265 10-bit encode (QxR)', mbMin: 42 },
      { label: 'Transparent x264 Blu-ray (SPARKS)', mbMin: 98 },
      { label: 'Huge uncompressed Blu-ray', mbMin: 270 },
    ],
  },
  {
    id: 'WEBDL-1080p',
    group: 'Full HD (1080p)',
    scaleMaxMbMin: 200,
    samples: [
      { label: 'Fake / broken sample file', mbMin: 5 },
      { label: 'Standard Netflix / Hulu 1080p', mbMin: 38 },
      { label: 'High-bitrate Amazon / ATVP 1080p', mbMin: 78 },
      { label: 'Bloated multi-track 1080p WEB', mbMin: 155 },
    ],
  },
  {
    id: 'WEBRip-1080p',
    group: 'Full HD (1080p)',
    scaleMaxMbMin: 200,
    samples: [
      { label: 'Tiny low-quality WEBRip', mbMin: 9 },
      { label: 'Standard 1080p WEBRip', mbMin: 45 },
      { label: 'Oversized re-encoded WEBRip', mbMin: 145 },
    ],
  },
  {
    id: 'Bluray-720p',
    group: 'HD (720p)',
    scaleMaxMbMin: 180,
    samples: [
      { label: 'Micro 720p rip', mbMin: 8 },
      { label: 'Clean 720p Blu-ray', mbMin: 42 },
      { label: 'Oversized 720p file', mbMin: 150 },
    ],
  },
  {
    id: 'WEBDL-720p',
    group: 'HD (720p)',
    scaleMaxMbMin: 180,
    samples: [
      { label: 'Suspiciously tiny 720p', mbMin: 4 },
      { label: 'Standard 720p WEB-DL', mbMin: 26 },
      { label: 'Oversized 720p WEB-DL', mbMin: 145 },
    ],
  },
  {
    id: 'WEBRip-720p',
    group: 'HD (720p)',
    scaleMaxMbMin: 180,
    samples: [
      { label: 'Suspiciously tiny 720p', mbMin: 4 },
      { label: 'Standard 720p WEBRip', mbMin: 24 },
      { label: 'Oversized 720p WEBRip', mbMin: 145 },
    ],
  },
  {
    id: 'HDTV-1080p',
    group: 'Legacy / SD',
    scaleMaxMbMin: 180,
    samples: [
      { label: 'Tiny 1080p broadcast', mbMin: 6 },
      { label: 'Standard 1080p HDTV', mbMin: 45 },
    ],
  },
  {
    id: 'HDTV-720p',
    group: 'Legacy / SD',
    scaleMaxMbMin: 120,
    samples: [
      { label: 'Tiny 720p broadcast', mbMin: 4 },
      { label: 'Standard 720p HDTV', mbMin: 25 },
    ],
  },
  {
    id: 'SD',
    group: 'Legacy / SD',
    scaleMaxMbMin: 80,
    samples: [
      { label: 'Broken tiny file', mbMin: 0.8 },
      { label: 'Standard DVD / 480p', mbMin: 12 },
    ],
  },
]

const runtimeOptions = computed(() => [
  { id: 'movie' as const, label: t('qualitySizeLimits.runtimes.movie'), mins: 120 },
  { id: 'drama' as const, label: t('qualitySizeLimits.runtimes.drama'), mins: 45 },
  { id: 'sitcom' as const, label: t('qualitySizeLimits.runtimes.sitcom'), mins: 22 },
])

const presetOptions = computed(() => [
  {
    key: 'trash',
    name: t('qualitySizeLimits.presets.trashName'),
    badge: t('qualitySizeLimits.presets.trashBadge'),
    tagline: t('qualitySizeLimits.presets.trashTagline'),
  },
  {
    key: 'balanced',
    name: t('qualitySizeLimits.presets.balancedName'),
    badge: t('qualitySizeLimits.presets.balancedBadge'),
    tagline: t('qualitySizeLimits.presets.balancedTagline'),
  },
  {
    key: 'compact',
    name: t('qualitySizeLimits.presets.compactName'),
    badge: t('qualitySizeLimits.presets.compactBadge'),
    tagline: t('qualitySizeLimits.presets.compactTagline'),
  },
] as const)

function cloneLimits(val: GlobalSizeLimits): GlobalSizeLimits {
  return JSON.parse(JSON.stringify(val)) as GlobalSizeLimits
}

const draft = ref<GlobalSizeLimits>(cloneLimits(props.sizeLimits))
const dirty = ref(false)
const saving = ref(false)
const runtimeId = ref<'movie' | 'drama' | 'sitcom'>('movie')
const selectedTierId = ref<string>('Bluray-1080p')
const showMbMin = ref(false)

watch(
  () => props.sizeLimits,
  (val) => {
    draft.value = cloneLimits(val)
    dirty.value = false
  },
  { deep: true },
)

const activeRuntime = computed(
  () => runtimeOptions.value.find((r) => r.id === runtimeId.value) ?? runtimeOptions.value[0],
)

const mainGroups = computed(() => {
  const groups: { key: TierMeta['group']; name: string; items: TierMeta[] }[] = [
    { key: '4K (2160p)', name: t('qualitySizeLimits.groups.uhd'), items: [] },
    { key: 'Full HD (1080p)', name: t('qualitySizeLimits.groups.fhd'), items: [] },
    { key: 'HD (720p)', name: t('qualitySizeLimits.groups.hd'), items: [] },
  ]
  for (const m of TIER_META) {
    const g = groups.find((x) => x.key === m.group)
    if (g) g.items.push(m)
  }
  return groups
})

const legacyTiers = computed(() => TIER_META.filter((m) => m.group === 'Legacy / SD'))

function getTierLimit(id: string): TierSizeLimit {
  const found = draft.value.tiers.find((tier) => tier.name === id)
  if (found) return found
  return { name: id, min_mb_per_min: 10, max_mb_per_min: 150 }
}

const selectedMeta = computed(
  () => TIER_META.find((m) => m.id === selectedTierId.value) ?? TIER_META[5],
)
const selectedLimit = computed(() => getTierLimit(selectedTierId.value))

function formatRange(lim: TierSizeLimit): string {
  const mins = activeRuntime.value.mins
  const minStr = formatSizeFromMbMin(lim.min_mb_per_min, mins)
  const maxStr = formatSizeFromMbMin(lim.max_mb_per_min, mins)
  if (showMbMin.value) {
    const rawMax = lim.max_mb_per_min === null ? '∞' : Math.round(lim.max_mb_per_min).toString()
    return `${minStr} – ${maxStr} (${Math.round(lim.min_mb_per_min)}–${rawMax} MB/m)`
  }
  return `${minStr} – ${maxStr}`
}

function barStyle(meta: TierMeta) {
  const lim = getTierLimit(meta.id)
  const leftPct = Math.min(94, (lim.min_mb_per_min / meta.scaleMaxMbMin) * 100)
  const rightPct =
    lim.max_mb_per_min === null ? 100 : Math.min(100, (lim.max_mb_per_min / meta.scaleMaxMbMin) * 100)
  const widthPct = Math.max(4, rightPct - leftPct)
  return {
    left: `${leftPct}%`,
    width: `${widthPct}%`,
  }
}

function updateSelectedMin(val: number) {
  const tier = draft.value.tiers.find((item) => item.name === selectedTierId.value)
  if (!tier) return
  tier.min_mb_per_min = val
  if (tier.max_mb_per_min !== null && tier.max_mb_per_min < val + 5) {
    tier.max_mb_per_min = val + 5
  }
  draft.value.preset = 'custom'
  dirty.value = true
}

function updateSelectedMax(val: number) {
  const tier = draft.value.tiers.find((item) => item.name === selectedTierId.value)
  if (!tier) return
  tier.max_mb_per_min = Math.max(val, tier.min_mb_per_min + 5)
  draft.value.preset = 'custom'
  dirty.value = true
}

function toggleUnlimited(checked: boolean) {
  const tier = draft.value.tiers.find((item) => item.name === selectedTierId.value)
  if (!tier) return
  tier.max_mb_per_min = checked ? null : Math.round(selectedMeta.value.scaleMaxMbMin * 0.75)
  draft.value.preset = 'custom'
  dirty.value = true
}

const storageEstimate = computed(() => {
  const lim = selectedLimit.value
  const rt = activeRuntime.value
  const avgMbMin =
    lim.max_mb_per_min === null ? lim.min_mb_per_min * 1.6 : (lim.min_mb_per_min + lim.max_mb_per_min) / 2
  const singleGb = (avgMbMin * rt.mins) / 1024
  const fmt = (gb: number) => (gb >= 1000 ? `${(gb / 1024).toFixed(1)} TB` : `${Math.round(gb)} GB`)
  if (rt.id === 'movie') {
    return {
      singleGb: singleGb.toFixed(1),
      aLabel: t('qualitySizeLimits.estimate100Movies'),
      aVal: fmt(singleGb * 100),
      bLabel: t('qualitySizeLimits.estimate500Movies'),
      bVal: fmt(singleGb * 500),
    }
  }
  return {
    singleGb: singleGb.toFixed(1),
    aLabel: t('qualitySizeLimits.estimate1Season'),
    aVal: fmt(singleGb * 10),
    bLabel: t('qualitySizeLimits.estimate10Seasons'),
    bVal: fmt(singleGb * 100),
  }
})

async function applyPreset(presetKey: string) {
  saving.value = true
  try {
    const res = await apiFetch<GlobalSizeLimits>('/api/v1/quality/size-limits/preset', {
      method: 'POST',
      body: JSON.stringify({ preset: presetKey }),
    })
    draft.value = res
    dirty.value = false
    emit('updated', res)
    emit('notify', t('qualitySizeLimits.presetApplied', { preset: presetKey }))
  } catch (err) {
    emit('error', formatApiError(err, 'qualitySizeLimits.presetFailed'))
  } finally {
    saving.value = false
  }
}

async function saveLimits() {
  saving.value = true
  try {
    const res = await apiFetch<GlobalSizeLimits>('/api/v1/quality/size-limits', {
      method: 'PUT',
      body: JSON.stringify(draft.value),
    })
    draft.value = res
    dirty.value = false
    emit('updated', res)
    emit('notify', t('qualitySizeLimits.savedNotice'))
  } catch (err) {
    emit('error', formatApiError(err, 'qualitySizeLimits.saveFailed'))
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="space-y-5">
    <!-- Top Strategy & Runtime Strip -->
    <div class="grid gap-4 lg:grid-cols-12">
      <Card class="lg:col-span-8">
        <CardHeader class="pb-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <CardTitle class="text-base">{{ t('qualitySizeLimits.strategyTitle') }}</CardTitle>
              <CardDescription>
                {{ t('qualitySizeLimits.strategyDescription') }}
              </CardDescription>
            </div>
            <label class="flex items-center gap-2 text-xs text-muted-foreground cursor-pointer select-none">
              <input v-model="showMbMin" type="checkbox" class="accent-primary" />
              {{ t('qualitySizeLimits.showRawMbMin') }}
            </label>
          </div>
        </CardHeader>
        <CardContent>
          <div class="grid gap-2.5 sm:grid-cols-3">
            <button
              v-for="p in presetOptions"
              :key="p.key"
              type="button"
              :disabled="saving"
              class="text-left rounded-lg border p-3 transition-colors"
              :class="
                draft.preset === p.key
                  ? 'border-primary bg-primary/5 ring-1 ring-primary'
                  : 'border-border hover:border-muted-foreground/50'
              "
              @click="applyPreset(p.key)"
            >
              <div class="flex items-center justify-between gap-1">
                <span class="text-xs font-semibold">{{ p.name }}</span>
                <Badge :variant="draft.preset === p.key ? 'default' : 'secondary'" class="text-[10px]">
                  {{ p.badge }}
                </Badge>
              </div>
              <p class="mt-1 text-xs text-muted-foreground">{{ p.tagline }}</p>
            </button>
          </div>
        </CardContent>
      </Card>

      <Card class="lg:col-span-4 flex flex-col justify-between">
        <CardHeader class="pb-2">
          <CardTitle class="text-base">{{ t('qualitySizeLimits.showSizesAsTitle') }}</CardTitle>
          <CardDescription>{{ t('qualitySizeLimits.showSizesAsDescription') }}</CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <div class="grid grid-cols-3 gap-1.5">
            <Button
              v-for="rt in runtimeOptions"
              :key="rt.id"
              size="sm"
              :variant="runtimeId === rt.id ? 'default' : 'outline'"
              @click="runtimeId = rt.id"
            >
              {{ rt.label }}
            </Button>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('qualitySizeLimits.runtimeAutoScaleHint') }}
          </p>
        </CardContent>
      </Card>
    </div>

    <!-- Main Workspace -->
    <div class="grid gap-5 lg:grid-cols-12 items-start">
      <!-- Left: Grouped Modern Tiers -->
      <div class="lg:col-span-7 space-y-4">
        <Card v-for="group in mainGroups" :key="group.key">
          <CardHeader class="py-3">
            <CardTitle class="text-xs uppercase tracking-wider text-muted-foreground">
              {{ group.name }}
            </CardTitle>
          </CardHeader>
          <CardContent class="space-y-2 pt-0">
            <button
              v-for="meta in group.items"
              :key="meta.id"
              type="button"
              class="w-full text-left rounded-lg border p-3 transition-colors"
              :class="
                selectedTierId === meta.id
                  ? 'border-primary bg-primary/5 ring-1 ring-primary'
                  : 'border-border hover:border-muted-foreground/50'
              "
              @click="selectedTierId = meta.id"
            >
              <div class="flex flex-wrap items-center justify-between gap-2 mb-2">
                <div class="flex items-center gap-2">
                  <span class="text-xs font-semibold">{{ qualityDisplayLabel(meta.id) }}</span>
                  <Badge v-if="selectedTierId === meta.id" variant="secondary" class="text-[10px]">
                    {{ t('qualitySizeLimits.inspecting') }}
                  </Badge>
                </div>
                <span class="text-xs font-mono">{{ formatRange(getTierLimit(meta.id)) }}</span>
              </div>
              <div class="relative h-2 rounded-full bg-muted overflow-hidden">
                <div
                  class="absolute top-0 bottom-0 rounded-full bg-emerald-500/60 border-x-2 border-emerald-400"
                  :style="barStyle(meta)"
                />
              </div>
            </button>
          </CardContent>
        </Card>

        <!-- Collapsed Legacy Formats -->
        <details class="rounded-xl border border-border bg-card p-4">
          <summary class="text-xs font-semibold text-muted-foreground cursor-pointer select-none">
            {{ t('qualitySizeLimits.showLegacySummary') }}
          </summary>
          <div class="mt-3 space-y-2">
            <button
              v-for="meta in legacyTiers"
              :key="meta.id"
              type="button"
              class="w-full text-left rounded-lg border p-2.5 flex items-center justify-between text-xs"
              :class="
                selectedTierId === meta.id ? 'border-primary bg-primary/5' : 'border-border'
              "
              @click="selectedTierId = meta.id"
            >
              <span class="font-medium">{{ qualityDisplayLabel(meta.id) }}</span>
              <span class="font-mono text-muted-foreground">{{ formatRange(getTierLimit(meta.id)) }}</span>
            </button>
          </div>
        </details>
      </div>

      <!-- Right: Live Inspector + Storage Estimator -->
      <div class="lg:col-span-5 space-y-4 lg:sticky lg:top-4">
        <Card>
          <CardHeader class="pb-3">
            <div class="flex items-center justify-between gap-2">
              <CardTitle class="text-sm">
                {{ t('qualitySizeLimits.liveCheckPrefix') }} <span class="text-primary">{{ qualityDisplayLabel(selectedTierId) }}</span>
              </CardTitle>
              <Badge variant="outline" class="text-[11px]">{{ t('qualitySizeLimits.perRuntime', { runtime: activeRuntime.label }) }}</Badge>
            </div>
          </CardHeader>
          <CardContent class="space-y-4">
            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-3">
              <div class="space-y-1">
                <div class="flex items-center justify-between text-xs">
                  <span class="text-muted-foreground">{{ t('qualitySizeLimits.minLabel') }}</span>
                  <span class="font-mono font-semibold">
                    {{ formatSizeFromMbMin(selectedLimit.min_mb_per_min, activeRuntime.mins) }}
                    <span v-if="showMbMin" class="text-muted-foreground">
                      ({{ Math.round(selectedLimit.min_mb_per_min) }} MB/m)
                    </span>
                  </span>
                </div>
                <input
                  type="range"
                  min="0"
                  :max="Math.round(selectedMeta.scaleMaxMbMin * 0.6)"
                  step="1"
                  :value="Math.round(selectedLimit.min_mb_per_min)"
                  class="w-full accent-primary"
                  @input="updateSelectedMin(Number(($event.target as HTMLInputElement).value))"
                />
              </div>

              <div class="space-y-1">
                <div class="flex items-center justify-between text-xs">
                  <span class="text-muted-foreground">{{ t('qualitySizeLimits.maxLabel') }}</span>
                  <div class="flex items-center gap-2">
                    <label class="flex items-center gap-1 cursor-pointer text-muted-foreground">
                      <input
                        type="checkbox"
                        :checked="selectedLimit.max_mb_per_min === null"
                        class="accent-primary"
                        @change="toggleUnlimited(($event.target as HTMLInputElement).checked)"
                      />
                      {{ t('qualitySizeLimits.unlimited') }}
                    </label>
                    <span class="font-mono font-semibold">
                      {{ formatSizeFromMbMin(selectedLimit.max_mb_per_min, activeRuntime.mins) }}
                    </span>
                  </div>
                </div>
                <input
                  type="range"
                  min="10"
                  :max="selectedMeta.scaleMaxMbMin"
                  step="5"
                  :disabled="selectedLimit.max_mb_per_min === null"
                  :value="
                    selectedLimit.max_mb_per_min === null
                      ? selectedMeta.scaleMaxMbMin
                      : Math.round(selectedLimit.max_mb_per_min)
                  "
                  class="w-full accent-primary disabled:opacity-40"
                  @input="updateSelectedMax(Number(($event.target as HTMLInputElement).value))"
                />
              </div>

              <div v-if="dirty" class="pt-1 flex justify-end">
                <Button size="sm" :disabled="saving" @click="saveLimits">
                  <Save class="mr-1.5 h-3.5 w-3.5" />
                  {{ t('qualitySizeLimits.saveCustomLimits') }}
                </Button>
              </div>
            </div>

            <!-- Real File Checks -->
            <div class="space-y-2">
              <div class="text-xs font-medium text-muted-foreground">
                {{ t('qualitySizeLimits.realFilesHeading') }}
              </div>
              <div
                v-for="sample in selectedMeta.samples"
                :key="sample.label"
                class="rounded-lg border border-border p-2.5 flex items-center justify-between gap-2"
              >
                <div class="min-w-0">
                  <div class="text-xs font-medium truncate">{{ sample.label }}</div>
                  <div class="text-xs text-muted-foreground mt-0.5">
                    <strong>{{ formatSizeFromMbMin(sample.mbMin, activeRuntime.mins) }}</strong>
                    ·
                    <span v-if="sample.mbMin < selectedLimit.min_mb_per_min" class="text-destructive">
                      {{ t('qualitySizeLimits.tooSmall') }}
                    </span>
                    <span
                      v-else-if="
                        selectedLimit.max_mb_per_min !== null &&
                        sample.mbMin > selectedLimit.max_mb_per_min
                      "
                      class="text-amber-500"
                    >
                      {{ t('qualitySizeLimits.tooLarge') }}
                    </span>
                    <span v-else class="text-emerald-500">{{ t('qualitySizeLimits.withinWindow') }}</span>
                  </div>
                </div>
                <Badge
                  :variant="
                    sample.mbMin < selectedLimit.min_mb_per_min ||
                    (selectedLimit.max_mb_per_min !== null &&
                      sample.mbMin > selectedLimit.max_mb_per_min)
                      ? 'destructive'
                      : 'default'
                  "
                  class="text-[10px] shrink-0"
                >
                  <Check
                    v-if="
                      sample.mbMin >= selectedLimit.min_mb_per_min &&
                      (selectedLimit.max_mb_per_min === null ||
                        sample.mbMin <= selectedLimit.max_mb_per_min)
                    "
                    class="mr-1 h-3 w-3"
                  />
                  {{
                    sample.mbMin < selectedLimit.min_mb_per_min ||
                    (selectedLimit.max_mb_per_min !== null &&
                      sample.mbMin > selectedLimit.max_mb_per_min)
                      ? t('qualitySizeLimits.rejected')
                      : t('qualitySizeLimits.accepted')
                  }}
                </Badge>
              </div>
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader class="pb-2">
            <CardTitle class="text-xs uppercase tracking-wider text-muted-foreground flex items-center gap-1.5">
              <HardDrive class="h-3.5 w-3.5" />
              {{ t('qualitySizeLimits.estimatedDiskUsage') }}
            </CardTitle>
          </CardHeader>
          <CardContent class="space-y-2.5">
            <p class="text-xs text-muted-foreground">
              {{ t('qualitySizeLimits.estimateSummaryPrefix') }} <strong>{{ qualityDisplayLabel(selectedTierId) }}</strong>
              {{ t('qualitySizeLimits.estimateSummaryMiddle', { runtime: activeRuntime.label }) }} <strong>{{ storageEstimate.singleGb }} GB</strong>:
            </p>
            <div class="grid grid-cols-2 gap-2">
              <div class="rounded-lg border border-border bg-muted/20 p-2.5">
                <div class="text-xs text-muted-foreground">{{ storageEstimate.aLabel }}</div>
                <div class="text-sm font-semibold font-mono mt-0.5">~{{ storageEstimate.aVal }}</div>
              </div>
              <div class="rounded-lg border border-border bg-muted/20 p-2.5">
                <div class="text-xs text-muted-foreground">{{ storageEstimate.bLabel }}</div>
                <div class="text-sm font-semibold font-mono mt-0.5">~{{ storageEstimate.bVal }}</div>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>
  </div>
</template>
