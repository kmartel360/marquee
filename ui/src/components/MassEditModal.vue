<script setup lang="ts">
import { LoaderCircle, SlidersHorizontal, Trash2, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

interface QualityProfileOption {
  id: string
  name: string
  media_type: string
}

interface RootFolderOption {
  id: string
  path: string
}

const props = defineProps<{
  open: boolean
  selectedIds: string[]
  libraryId?: string | null
  mediaType?: string
  rootFolders?: RootFolderOption[]
}>()

const emit = defineEmits<{
  close: []
  applied: [message: string]
}>()

const { t } = useI18n()

const profiles = ref<QualityProfileOption[]>([])
const loadingProfiles = ref(false)
const saving = ref(false)
const error = ref('')

// Form fields (empty string = "No change")
const monitoredChoice = ref<'' | 'true' | 'false'>('')
const qualityProfileId = ref('')
const rootFolderId = ref('')
const minimumAvailability = ref('')
const monitorPreset = ref('')
const tagMode = ref<'' | 'add' | 'remove' | 'replace'>('')
const tagsInput = ref('')

// Delete confirmation section
const showDeletePanel = ref(false)
const deleteFiles = ref(false)
const addExclusion = ref(false)

const isMovies = computed(() => (props.mediaType ?? '').toLowerCase() === 'movies')
const isTvOrAnime = computed(() => {
  const mt = (props.mediaType ?? '').toLowerCase()
  return mt === 'tv' || mt === 'anime' || mt === ''
})

const filteredProfiles = computed(() => {
  const mt = (props.mediaType ?? '').toLowerCase()
  if (!mt) return profiles.value
  return profiles.value.filter((p) => {
    const pm = p.media_type.toLowerCase()
    return pm === 'any' || pm === mt || (mt === 'anime' && pm === 'tv')
  })
})

function resetForm() {
  monitoredChoice.value = ''
  qualityProfileId.value = ''
  rootFolderId.value = ''
  minimumAvailability.value = ''
  monitorPreset.value = ''
  tagMode.value = ''
  tagsInput.value = ''
  showDeletePanel.value = false
  deleteFiles.value = false
  addExclusion.value = false
  error.value = ''
}

watch(
  () => props.open,
  async (isOpen) => {
    if (!isOpen) return
    resetForm()
    if (profiles.value.length === 0) {
      loadingProfiles.value = true
      try {
        profiles.value = await apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles')
      } catch {
        // Non-fatal
      } finally {
        loadingProfiles.value = false
      }
    }
  },
)

const hasAnyEdit = computed(
  () =>
    monitoredChoice.value !== '' ||
    qualityProfileId.value !== '' ||
    rootFolderId.value !== '' ||
    minimumAvailability.value !== '' ||
    monitorPreset.value !== '' ||
    (tagMode.value !== '' && (tagMode.value === 'replace' || tagsInput.value.trim().length > 0)),
)

async function applyBulkEdit() {
  if (!hasAnyEdit.value || props.selectedIds.length === 0) return
  saving.value = true
  error.value = ''
  try {
    const parsedTags = tagsInput.value
      .split(',')
      .map((tag) => tag.trim())
      .filter(Boolean)

    const payload: Record<string, unknown> = {
      media_item_ids: props.selectedIds,
      library_id: props.libraryId || null,
    }
    if (monitoredChoice.value === 'true') payload.monitored = true
    if (monitoredChoice.value === 'false') payload.monitored = false
    if (qualityProfileId.value) payload.quality_profile_id = qualityProfileId.value
    if (rootFolderId.value) payload.root_folder_id = rootFolderId.value
    if (minimumAvailability.value) payload.minimum_availability = minimumAvailability.value
    if (monitorPreset.value) payload.monitor_preset = monitorPreset.value
    if (tagMode.value) {
      payload.tag_mode = tagMode.value
      payload.tags = parsedTags
    }

    const res = await apiFetch<{
      updated_items: number
      updated_targets: number
      deleted_items: number
    }>('/api/v1/library/items/bulk-edit', {
      method: 'POST',
      body: JSON.stringify(payload),
    })

    const count = Math.max(res.updated_targets, res.updated_items)
    emit(
      'applied',
      t('massEdit.updatedNotice', { count, selected: props.selectedIds.length }),
    )
    emit('close')
  } catch (e) {
    error.value = formatApiError(e, t('massEdit.bulkEditFailed'))
  } finally {
    saving.value = false
  }
}

async function applyBulkDelete() {
  if (props.selectedIds.length === 0) return
  saving.value = true
  error.value = ''
  try {
    const res = await apiFetch<{
      updated_items: number
      updated_targets: number
      deleted_items: number
    }>('/api/v1/library/items/bulk-edit', {
      method: 'POST',
      body: JSON.stringify({
        media_item_ids: props.selectedIds,
        library_id: props.libraryId || null,
        delete: true,
        delete_files: deleteFiles.value,
        add_exclusion: addExclusion.value,
      }),
    })
    emit(
      'applied',
      t('massEdit.deletedNotice', { count: res.deleted_items || props.selectedIds.length }),
    )
    emit('close')
  } catch (e) {
    error.value = formatApiError(e, t('massEdit.bulkDeleteFailed'))
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open"
      class="fixed inset-0 z-50 flex items-center justify-center bg-background/80 p-3 backdrop-blur-xs sm:p-4"
      @click.self="emit('close')"
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="mass-edit-title"
        class="flex max-h-[90dvh] w-full max-w-xl flex-col overflow-hidden rounded-xl border bg-card shadow-xl"
      >
        <div class="flex items-center justify-between gap-3 border-b px-4 py-3 sm:px-5">
          <div class="flex min-w-0 items-center gap-2">
            <SlidersHorizontal class="size-4 shrink-0 text-primary" />
            <h2 id="mass-edit-title" class="truncate text-base font-semibold">
              {{ t('massEdit.title', { count: selectedIds.length }) }}
            </h2>
          </div>
          <Button
            size="icon"
            variant="ghost"
            class="size-10 shrink-0 sm:size-8"
            :aria-label="t('massEdit.closeAria')"
            @click="emit('close')"
          >
            <X class="size-4" />
          </Button>
        </div>

        <div class="flex-1 space-y-4 overflow-y-auto p-4 sm:p-5">
          <div
            v-if="error"
            role="alert"
            class="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
          >
            {{ error }}
          </div>

          <p class="text-xs text-muted-foreground">
            {{ t('massEdit.hintPrefix') }} <strong>{{ t('massEdit.noChange') }}</strong>
            {{ t('massEdit.hintSuffix') }}
          </p>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="me-monitored" class="text-xs">{{ t('massEdit.monitoringLabel') }}</Label>
              <select
                id="me-monitored"
                v-model="monitoredChoice"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option value="true">{{ t('massEdit.monitored') }}</option>
                <option value="false">{{ t('massEdit.unmonitored') }}</option>
              </select>
            </div>

            <div class="space-y-1.5">
              <Label for="me-profile" class="text-xs">{{ t('massEdit.qualityProfileLabel') }}</Label>
              <select
                id="me-profile"
                v-model="qualityProfileId"
                :disabled="loadingProfiles"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option v-for="p in filteredProfiles" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </div>

            <div v-if="rootFolders && rootFolders.length > 0" class="space-y-1.5 sm:col-span-2">
              <Label for="me-root" class="text-xs">{{ t('massEdit.rootFolderLabel') }}</Label>
              <select
                id="me-root"
                v-model="rootFolderId"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option v-for="rf in rootFolders" :key="rf.id" :value="rf.id">
                  {{ rf.path }}
                </option>
              </select>
            </div>

            <div v-if="isMovies || !mediaType" class="space-y-1.5">
              <Label for="me-avail" class="text-xs">{{ t('massEdit.minAvailabilityLabel') }}</Label>
              <select
                id="me-avail"
                v-model="minimumAvailability"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option value="announced">{{ t('massEdit.availAnnounced') }}</option>
                <option value="in_cinemas">{{ t('massEdit.availInCinemas') }}</option>
                <option value="released">{{ t('massEdit.availReleased') }}</option>
              </select>
            </div>

            <div v-if="isTvOrAnime" class="space-y-1.5">
              <Label for="me-preset" class="text-xs">{{ t('massEdit.seasonPassLabel') }}</Label>
              <select
                id="me-preset"
                v-model="monitorPreset"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option value="all">{{ t('massEdit.presetAll') }}</option>
                <option value="future">{{ t('massEdit.presetFuture') }}</option>
                <option value="missing">{{ t('massEdit.presetMissing') }}</option>
                <option value="existing">{{ t('massEdit.presetExisting') }}</option>
                <option value="first_season">{{ t('massEdit.presetFirstSeason') }}</option>
                <option value="latest_season">{{ t('massEdit.presetLatestSeason') }}</option>
                <option value="pilot">{{ t('massEdit.presetPilot') }}</option>
                <option value="none">{{ t('massEdit.presetNone') }}</option>
              </select>
            </div>
          </div>

          <div class="space-y-2 rounded-lg border bg-muted/20 p-3">
            <Label class="text-xs font-medium">{{ t('massEdit.tagsLabel') }}</Label>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <select
                v-model="tagMode"
                :aria-label="t('massEdit.tagOperationAria')"
                class="h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('massEdit.noChange') }}</option>
                <option value="add">{{ t('massEdit.tagAdd') }}</option>
                <option value="remove">{{ t('massEdit.tagRemove') }}</option>
                <option value="replace">{{ t('massEdit.tagReplace') }}</option>
              </select>
              <Input
                v-model="tagsInput"
                :disabled="!tagMode"
                :placeholder="t('massEdit.tagsPlaceholder')"
                class="h-10 text-base sm:col-span-2 sm:h-9 sm:text-sm"
              />
            </div>
          </div>

          <div class="rounded-lg border border-destructive/30 bg-destructive/5 p-3 space-y-2.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2 text-xs font-medium text-destructive">
                <Trash2 class="size-3.5" />
                <span>{{ t('massEdit.dangerZoneTitle') }}</span>
              </div>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 text-xs border-destructive/40 text-destructive hover:bg-destructive/10"
                @click="showDeletePanel = !showDeletePanel"
              >
                {{ showDeletePanel ? t('massEdit.hideDeleteOptions') : t('massEdit.deleteSelected') }}
              </Button>
            </div>
            <div v-if="showDeletePanel" class="space-y-2 border-t border-destructive/20 pt-2.5">
              <label class="flex items-center gap-2 text-xs cursor-pointer py-1">
                <input v-model="deleteFiles" type="checkbox" class="accent-destructive" />
                <span>{{ t('massEdit.deleteFilesLabel') }}</span>
              </label>
              <label class="flex items-center gap-2 text-xs cursor-pointer py-1">
                <input v-model="addExclusion" type="checkbox" class="accent-destructive" />
                <span>{{ t('massEdit.addExclusionLabel') }}</span>
              </label>
              <Button
                size="sm"
                variant="destructive"
                class="h-10 sm:h-8 text-xs"
                :disabled="saving"
                @click="applyBulkDelete"
              >
                <LoaderCircle v-if="saving" class="mr-1.5 size-3.5 animate-spin" />
                {{ t('massEdit.confirmDelete', { count: selectedIds.length }) }}
              </Button>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-end gap-2 border-t px-4 py-3 sm:px-5">
          <Button variant="ghost" class="h-10 sm:h-8 text-xs" :disabled="saving" @click="emit('close')">
            {{ t('common.cancel') }}
          </Button>
          <Button
            class="h-10 sm:h-8 text-xs"
            :disabled="saving || !hasAnyEdit"
            @click="applyBulkEdit"
          >
            <LoaderCircle v-if="saving" class="mr-1.5 size-3.5 animate-spin" />
            {{ t('massEdit.applyChanges') }}
          </Button>
        </div>
      </div>
    </div>
  </Teleport>
</template>
