<script setup lang="ts">
import { ArrowRightLeft, Pencil, Search, Trash2 } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()
import {
  type QualityProfile,
  defaultSimpleProfileConfig,
  qualityDisplayLabel,
} from '@/lib/quality'

const props = defineProps<{
  profiles: QualityProfile[]
}>()

const emit = defineEmits<{
  edit: [profile: QualityProfile]
  reload: []
  notify: [message: string]
  error: [message: string]
}>()

const search = ref('')
const filterMode = ref<'all' | 'simple' | 'advanced'>('all')
const busyId = ref<string | null>(null)

const simpleCount = computed(() => props.profiles.filter((p) => p.simple_config?.enabled).length)
const advancedCount = computed(() => props.profiles.filter((p) => !p.simple_config?.enabled).length)

const filtered = computed(() => {
  const q = search.value.trim().toLowerCase()
  return props.profiles.filter((p) => {
    const isSimple = Boolean(p.simple_config?.enabled)
    if (filterMode.value === 'simple' && !isSimple) return false
    if (filterMode.value === 'advanced' && isSimple) return false
    if (!q) return true
    return (
      p.name.toLowerCase().includes(q) ||
      p.media_type.toLowerCase().includes(q) ||
      p.source.toLowerCase().includes(q)
    )
  })
})

function sourceBadgeLabel(src: string): string {
  if (src === 'trash') return 'TRaSH'
  if (src === 'profilarr') return 'Profilarr'
  if (src === 'builtin' || src === 'simple') return t('qualitySaved.sourceBuiltin')
  return t('qualitySaved.sourceCustom')
}

function formatMediaType(mt: string): string {
  switch (mt.toLowerCase()) {
    case 'tv':
      return t('common.mediaTypes.tv')
    case 'movies':
      return t('common.movies')
    case 'anime':
      return t('common.anime')
    default:
      return t('qualitySaved.mediaMoviesAndTv')
  }
}

function targetSummary(p: QualityProfile): string {
  const allowed = p.qualities.filter((q) => q.allowed)
  if (!allowed.length) return t('qualitySaved.noQualitiesAllowed')
  const lowest = qualityDisplayLabel(allowed[allowed.length - 1].name)
  const target = qualityDisplayLabel(p.cutoff_quality)
  if (lowest === target) return target
  return `${lowest} → ${target}`
}

async function toggleProfileMode(p: QualityProfile) {
  busyId.value = p.id
  try {
    const current = p.simple_config ?? defaultSimpleProfileConfig(p.source)
    const nextEnabled = !current.enabled
    await apiFetch(`/api/v1/quality/profiles/${p.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: p.name,
        media_type: p.media_type,
        upgrade_allowed: p.upgrade_allowed,
        cutoff_quality: p.cutoff_quality,
        min_format_score: p.min_format_score,
        cutoff_format_score: p.cutoff_format_score,
        min_upgrade_increment: p.min_upgrade_increment,
        qualities: p.qualities,
        format_scores: p.format_scores,
        simple_config: {
          ...current,
          enabled: nextEnabled,
        },
      }),
    })
    emit(
      'notify',
      t('qualitySaved.movedNotice', {
        name: p.name,
        mode: nextEnabled ? t('qualitySaved.modeSimple') : t('qualitySaved.modeAdvanced'),
      }),
    )
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualitySaved.updateModeFailed'))
  } finally {
    busyId.value = null
  }
}

async function deleteProfile(p: QualityProfile) {
  busyId.value = p.id
  try {
    await apiFetch(`/api/v1/quality/profiles/${p.id}`, { method: 'DELETE' })
    emit('notify', t('qualitySaved.deletedNotice', { name: p.name }))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualitySaved.deleteFailed'))
  } finally {
    busyId.value = null
  }
}
</script>

<template>
  <Card>
    <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
      <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div>
          <CardTitle class="text-base">{{ t('qualitySaved.title', { count: profiles.length }) }}</CardTitle>
          <CardDescription class="text-xs">
            {{ t('qualitySaved.descriptionPrefix') }} <strong>{{ t('qualitySaved.descriptionAction') }}</strong> {{ t('qualitySaved.descriptionSuffix') }}
          </CardDescription>
        </div>
        <div class="relative w-full sm:w-64">
          <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2.5 size-3.5 text-muted-foreground" />
          <Input
            v-model="search"
            :placeholder="t('qualitySaved.searchPlaceholder')"
            class="h-10 sm:h-8 pl-8 text-base sm:text-xs"
          />
        </div>
      </div>

      <div class="mt-3 flex flex-wrap items-center gap-1.5">
        <button
          v-for="pill in ([
            { key: 'all', label: t('qualitySaved.filterAll', { count: profiles.length }) },
            { key: 'simple', label: t('qualitySaved.filterSimple', { count: simpleCount }) },
            { key: 'advanced', label: t('qualitySaved.filterAdvanced', { count: advancedCount }) },
          ] as const)"
          :key="pill.key"
          type="button"
          class="min-h-10 sm:min-h-7 cursor-pointer rounded-md border px-2.5 py-1 text-xs font-medium transition-colors"
          :class="
            filterMode === pill.key
              ? 'border-primary bg-primary text-primary-foreground'
              : 'border-border bg-background text-muted-foreground hover:text-foreground'
          "
          @click="filterMode = pill.key"
        >
          {{ pill.label }}
        </button>
      </div>
    </CardHeader>

    <CardContent class="p-4 pt-2 sm:p-6 sm:pt-2">
      <div
        v-if="!filtered.length"
        class="rounded-lg border border-dashed bg-muted/20 p-8 text-center text-sm text-muted-foreground"
      >
        {{ t('qualitySaved.emptyFiltered') }}
      </div>

      <div v-else class="divide-y divide-border rounded-lg border border-border">
        <div
          v-for="p in filtered"
          :key="p.id"
          class="flex flex-col gap-3 p-3.5 sm:flex-row sm:items-center sm:justify-between"
        >
          <div class="min-w-0 space-y-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="text-sm font-semibold break-words">{{ p.name }}</span>
              <Badge
                v-if="p.simple_config?.enabled"
                variant="outline"
                class="text-[10px] border-emerald-500/40 text-emerald-700 dark:text-emerald-400"
              >
                {{ t('qualitySaved.modeSimple') }}
              </Badge>
              <Badge
                v-else
                variant="outline"
                class="text-[10px] border-primary/40 text-primary"
              >
                {{ t('qualitySaved.modeAdvanced') }}
              </Badge>
              <Badge variant="secondary" class="text-[10px]">
                {{ sourceBadgeLabel(p.source) }}
              </Badge>
              <Badge variant="outline" class="text-[10px]">
                {{ formatMediaType(p.media_type) }}
              </Badge>
            </div>
            <div class="text-xs text-muted-foreground">
              {{ targetSummary(p) }}
              <span v-if="!p.upgrade_allowed"> · {{ t('qualitySaved.noUpgrades') }}</span>
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-1.5 shrink-0">
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8 text-xs"
              :disabled="busyId === p.id"
              @click="emit('edit', p)"
            >
              <Pencil class="mr-1.5 size-3.5" />
              {{ t('qualitySaved.edit') }}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="h-10 sm:h-8 text-xs"
              :disabled="busyId === p.id"
              :title="
                p.simple_config?.enabled
                  ? t('qualitySaved.switchToAdvancedTitle')
                  : t('qualitySaved.switchToSimpleTitle')
              "
              @click="toggleProfileMode(p)"
            >
              <ArrowRightLeft class="mr-1.5 size-3.5" />
              {{ p.simple_config?.enabled ? t('qualitySaved.toTrash') : t('qualitySaved.toSimple') }}
            </Button>
            <Button
              size="icon"
              variant="ghost"
              class="size-10 sm:size-8 text-destructive hover:text-destructive"
              :aria-label="t('qualitySaved.deleteAria', { name: p.name })"
              :disabled="busyId === p.id"
              @click="deleteProfile(p)"
            >
              <Trash2 class="size-4" />
            </Button>
          </div>
        </div>
      </div>
    </CardContent>
  </Card>
</template>
