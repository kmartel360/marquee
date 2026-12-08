<script setup lang="ts">
import { ChevronDown, ChevronRight, X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

export type DownloadClientKind =
  | 'qbittorrent'
  | 'transmission'
  | 'deluge'
  | 'rtorrent'
  | 'torrent_blackhole'
  | 'sabnzbd'
  | 'nzbget'
  | 'usenet_blackhole'

export interface DownloadClientModalItem {
  id: string
  name: string
  client_type: string
  base_url: string
  username: string | null
  has_secret: boolean
  category_movies: string
  category_tv: string
  category_anime: string
  tags?: string[]
  priority: number
  enabled: boolean
  remove_completed?: boolean
  remove_failed?: boolean
  add_paused: boolean
  ignore_tls_errors: boolean
  seed_relocate_path?: string | null
}

const props = withDefaults(
  defineProps<{
    open: boolean
    client?: DownloadClientModalItem | null
    initialKind?: DownloadClientKind
  }>(),
  {
    client: null,
    initialKind: 'qbittorrent',
  },
)

const emit = defineEmits<{
  close: []
  saved: [message: string]
}>()

interface ClientPresetInfo {
  label: string
  protocol: 'torrent' | 'usenet'
  defaultUrl: string
  needsUser: boolean
  needsSecret: boolean
  defaultUser: string
  secretLabelKey: string
  isBlackhole?: boolean
  supportsRelocate?: boolean
}

const presets: Record<DownloadClientKind, ClientPresetInfo> = {
  qbittorrent: {
    label: 'qBittorrent',
    protocol: 'torrent',
    defaultUrl: 'http://qbittorrent:8080',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'admin',
    secretLabelKey: 'downloadClientModal.secretLabels.password',
    supportsRelocate: true,
  },
  transmission: {
    label: 'Transmission',
    protocol: 'torrent',
    defaultUrl: 'http://transmission:9091',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'admin',
    secretLabelKey: 'downloadClientModal.secretLabels.password',
    supportsRelocate: true,
  },
  deluge: {
    label: 'Deluge Web',
    protocol: 'torrent',
    defaultUrl: 'http://deluge:8112',
    needsUser: false,
    needsSecret: true,
    defaultUser: '',
    secretLabelKey: 'downloadClientModal.secretLabels.webUiPassword',
    supportsRelocate: true,
  },
  rtorrent: {
    label: 'rTorrent / ruTorrent',
    protocol: 'torrent',
    defaultUrl: 'http://rtorrent:8080/RPC2',
    needsUser: true,
    needsSecret: true,
    defaultUser: '',
    secretLabelKey: 'downloadClientModal.secretLabels.httpPasswordOptional',
    supportsRelocate: true,
  },
  torrent_blackhole: {
    label: 'Torrent Blackhole',
    protocol: 'torrent',
    defaultUrl: '/downloads/blackhole/torrents',
    needsUser: false,
    needsSecret: false,
    defaultUser: '',
    secretLabelKey: '',
    isBlackhole: true,
  },
  sabnzbd: {
    label: 'SABnzbd',
    protocol: 'usenet',
    defaultUrl: 'http://sabnzbd:8080',
    needsUser: false,
    needsSecret: true,
    defaultUser: '',
    secretLabelKey: 'downloadClientModal.secretLabels.apiKey',
  },
  nzbget: {
    label: 'NZBGet',
    protocol: 'usenet',
    defaultUrl: 'http://nzbget:6789',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'nzbget',
    secretLabelKey: 'downloadClientModal.secretLabels.controlPassword',
  },
  usenet_blackhole: {
    label: 'Usenet Blackhole',
    protocol: 'usenet',
    defaultUrl: '/downloads/blackhole/nzb',
    needsUser: false,
    needsSecret: false,
    defaultUser: '',
    secretLabelKey: '',
    isBlackhole: true,
  },
}

const torrentClientKinds: DownloadClientKind[] = [
  'qbittorrent',
  'transmission',
  'deluge',
  'rtorrent',
  'torrent_blackhole',
]
const usenetClientKinds: DownloadClientKind[] = ['sabnzbd', 'nzbget', 'usenet_blackhole']

const clientType = ref<DownloadClientKind>('qbittorrent')
const qbitAuthMode = ref<'api_key' | 'login'>('api_key')
const categoriesExpanded = ref(false)
const advancedExpanded = ref(false)
const name = ref('qBittorrent')
const baseUrl = ref('http://qbittorrent:8080')
const username = ref('')
const secret = ref('')
const catMovies = ref('')
const catTv = ref('')
const catAnime = ref('')
const tagsText = ref('')
const priority = ref(1)
const enabled = ref(true)
const removeCompleted = ref(true)
const removeFailed = ref(true)
const addPaused = ref(false)
const ignoreTls = ref(false)
const seedRelocatePath = ref('')
const clearSecret = ref(false)
const testing = ref(false)
const saving = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)

const editingClientId = computed(() => props.client?.id ?? null)
const editingHasSecret = computed(() => Boolean(props.client?.has_secret))

const activePreset = computed(() => presets[clientType.value])
const isBlackholeClient = computed(() => Boolean(activePreset.value.isBlackhole))
const showUsernameField = computed(() => {
  if (isBlackholeClient.value) return false
  if (clientType.value === 'qbittorrent') return qbitAuthMode.value === 'login'
  return activePreset.value.needsUser
})
const activeSecretLabel = computed(() => {
  if (clientType.value === 'qbittorrent' && qbitAuthMode.value === 'api_key') {
    return t('downloadClientModal.apiKey')
  }
  return activePreset.value.secretLabelKey ? t(activePreset.value.secretLabelKey) : ''
})
const parsedTagsCount = computed(
  () =>
    tagsText.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean).length,
)
const categoriesSummary = computed(() => {
  const m = catMovies.value.trim() || '—'
  const tv = catTv.value.trim() || '—'
  const a = catAnime.value.trim() || '—'
  return `${m} · ${tv} · ${a}`
})
const advancedSummary = computed(() => {
  const parts: string[] = []
  if (removeCompleted.value && removeFailed.value) {
    parts.push(t('downloadClientModal.summaryAutoRemoveBoth'))
  } else if (removeCompleted.value) {
    parts.push(t('downloadClientModal.summaryAutoRemoveCompleted'))
  } else if (removeFailed.value) {
    parts.push(t('downloadClientModal.summaryAutoRemoveFailed'))
  }
  if (!isBlackholeClient.value && addPaused.value) parts.push(t('downloadClientModal.summaryAddPaused'))
  if (!isBlackholeClient.value && ignoreTls.value) parts.push(t('downloadClientModal.summarySelfSignedTls'))
  if (activePreset.value.supportsRelocate && seedRelocatePath.value.trim()) {
    parts.push(t('downloadClientModal.summarySeedRelocation'))
  }
  return parts.length > 0 ? parts.join(' · ') : t('downloadClientModal.summaryDefaultBehavior')
})

function setQbitAuthMode(mode: 'api_key' | 'login') {
  qbitAuthMode.value = mode
  if (mode === 'api_key') {
    username.value = ''
  } else if (!username.value.trim()) {
    username.value = 'admin'
  }
}

function selectPreset(kind: DownloadClientKind) {
  if (editingClientId.value) return
  clientType.value = kind
  const info = presets[kind]
  name.value = info.label
  baseUrl.value = info.defaultUrl
  if (kind === 'qbittorrent') {
    qbitAuthMode.value = 'api_key'
    username.value = ''
  } else {
    username.value = info.defaultUser
  }
  secret.value = ''
  clearSecret.value = false
  if (info.isBlackhole) {
    seedRelocatePath.value =
      kind === 'torrent_blackhole'
        ? '/downloads/completed/torrents'
        : '/downloads/completed/usenet'
  } else {
    seedRelocatePath.value = ''
  }
}

function initForm() {
  clearSecret.value = false
  categoriesExpanded.value = false
  advancedExpanded.value = false
  modalError.value = null
  modalNotice.value = null

  if (props.client) {
    const c = props.client
    const validKind = (Object.keys(presets) as DownloadClientKind[]).includes(
      c.client_type as DownloadClientKind,
    )
      ? (c.client_type as DownloadClientKind)
      : 'qbittorrent'
    clientType.value = validKind
    name.value = c.name
    baseUrl.value = c.base_url
    username.value = c.username ?? ''
    if (validKind === 'qbittorrent') {
      qbitAuthMode.value = !c.username ? 'api_key' : 'login'
    }
    secret.value = ''
    catMovies.value = c.category_movies
    catTv.value = c.category_tv
    catAnime.value = c.category_anime
    tagsText.value = (c.tags ?? []).join(', ')
    priority.value = c.priority
    enabled.value = c.enabled
    removeCompleted.value = c.remove_completed ?? true
    removeFailed.value = c.remove_failed ?? true
    addPaused.value = c.add_paused
    ignoreTls.value = c.ignore_tls_errors
    seedRelocatePath.value = c.seed_relocate_path ?? ''
  } else {
    selectPreset(props.initialKind ?? 'qbittorrent')
    catMovies.value = ''
    catTv.value = ''
    catAnime.value = ''
    tagsText.value = ''
    priority.value = 1
    enabled.value = true
    removeCompleted.value = true
    removeFailed.value = true
    addPaused.value = false
    ignoreTls.value = false
  }
}

watch(
  () => [props.open, props.client?.id, props.initialKind],
  () => {
    if (props.open) initForm()
  },
  { immediate: true },
)

function closeModal() {
  if (saving.value) return
  modalError.value = null
  modalNotice.value = null
  emit('close')
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && props.open) {
    closeModal()
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))

async function testFormClient() {
  if (testing.value || saving.value) return
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const effectiveUsername = showUsernameField.value ? username.value.trim() : ''
    const payload = {
      ...(editingClientId.value ? { id: editingClientId.value } : {}),
      client_type: clientType.value,
      base_url: baseUrl.value,
      username: effectiveUsername,
      secret: isBlackholeClient.value ? null : clearSecret.value ? '' : secret.value || null,
      ignore_tls_errors: ignoreTls.value,
      seed_relocate_path: seedRelocatePath.value.trim() || null,
    }
    const res = await apiFetch<{ message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
    modalNotice.value = res.message
  } catch (err) {
    modalError.value = formatApiError(err, 'downloadClientModal.testFailed')
  } finally {
    testing.value = false
  }
}

async function saveClient() {
  if (saving.value || testing.value) return
  saving.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const isEdit = Boolean(editingClientId.value)
    const url = isEdit
      ? `/api/v1/downloads/clients/${encodeURIComponent(editingClientId.value!)}`
      : '/api/v1/downloads/clients'
    await apiFetch(url, {
      method: isEdit ? 'PUT' : 'POST',
      body: JSON.stringify({
        name: name.value,
        client_type: clientType.value,
        base_url: baseUrl.value,
        username: showUsernameField.value ? username.value.trim() || null : null,
        secret: isBlackholeClient.value ? null : clearSecret.value ? '' : secret.value || null,
        category_movies: catMovies.value,
        category_tv: catTv.value,
        category_anime: catAnime.value,
        tags: tagsText.value
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        priority: Number(priority.value) || 1,
        enabled: enabled.value,
        remove_completed: removeCompleted.value,
        remove_failed: removeFailed.value,
        add_paused: addPaused.value,
        ignore_tls_errors: ignoreTls.value,
        seed_relocate_path: seedRelocatePath.value.trim() || null,
      }),
    })
    secret.value = ''
    emit(
      'saved',
      isEdit
        ? t('downloadClientModal.updatedNotice')
        : t('downloadClientModal.savedNotice'),
    )
    emit('close')
  } catch (err) {
    modalError.value = formatApiError(err, 'downloadClientModal.saveFailed')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div
    v-if="open"
    role="dialog"
    aria-modal="true"
    :aria-label="editingClientId ? t('downloadClientModal.editTitle') : t('downloadClientModal.addTitle')"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
  >
    <Card class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden shadow-2xl">
      <CardHeader class="shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b">
        <div class="min-w-0">
          <CardTitle class="text-base">
            {{ editingClientId ? t('downloadClientModal.editTitle') : t('downloadClientModal.addTitle') }}
          </CardTitle>
          <CardDescription>
            {{
              editingClientId
                ? t('downloadClientModal.editDescription')
                : t('downloadClientModal.addDescription')
            }}
          </CardDescription>
        </div>
        <Button size="icon" variant="ghost" class="size-9 sm:size-8 shrink-0" :aria-label="t('downloadClientModal.closeAria')" @click="closeModal">
          <X class="size-4" />
        </Button>
      </CardHeader>
      <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto pt-4">
        <div
          v-if="modalError"
          class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          {{ modalError }}
        </div>
        <div
          v-if="modalNotice"
          class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-400"
        >
          {{ modalNotice }}
        </div>

        <!-- Grouped Client Type Picker (Add) / Locked Badge (Edit) -->
        <div v-if="!editingClientId" class="space-y-3 rounded-lg border bg-muted/20 p-3">
          <div class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('downloadClientModal.torrents') }}
            </div>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="kind in torrentClientKinds"
                :key="kind"
                type="button"
                size="sm"
                :variant="clientType === kind ? 'default' : 'outline'"
                @click="selectPreset(kind)"
              >
                {{ presets[kind].label }}
              </Button>
            </div>
          </div>
          <div class="space-y-1.5 border-t pt-2.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('downloadClientModal.usenet') }}
            </div>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="kind in usenetClientKinds"
                :key="kind"
                type="button"
                size="sm"
                :variant="clientType === kind ? 'default' : 'outline'"
                @click="selectPreset(kind)"
              >
                {{ presets[kind].label }}
              </Button>
            </div>
          </div>
        </div>
        <div v-else class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <span>{{ t('downloadClientModal.clientTypeLabel') }}</span>
          <Badge variant="secondary" class="text-xs">
            {{ activePreset.label }} · {{ activePreset.protocol }}
          </Badge>
          <span class="text-[11px]">{{ t('downloadClientModal.lockedAfterCreation') }}</span>
        </div>

        <!-- ALWAYS VISIBLE: Core Connection, Auth & Priority -->
        <div class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>{{ t('downloadClientModal.name') }}</Label>
              <Input v-model="name" class="text-base sm:text-sm" />
            </div>
            <div class="space-y-1.5">
              <Label>{{ isBlackholeClient ? t('downloadClientModal.watchFolder') : t('downloadClientModal.baseUrl') }}</Label>
              <Input
                v-model="baseUrl"
                class="font-mono text-base sm:text-sm"
                :placeholder="activePreset.defaultUrl"
              />
            </div>
          </div>

          <!-- Blackhole Completed Folder -->
          <div v-if="isBlackholeClient" class="space-y-1.5">
            <Label>{{ t('downloadClientModal.completedDownloadsFolder') }}</Label>
            <Input
              v-model="seedRelocatePath"
              class="font-mono text-base sm:text-sm"
              :placeholder="
                clientType === 'torrent_blackhole'
                  ? '/downloads/completed/torrents'
                  : '/downloads/completed/usenet'
              "
            />
            <p class="text-[11px] text-muted-foreground">
              {{
                t('downloadClientModal.blackholeHint', {
                  fileTypes: clientType === 'torrent_blackhole' ? '.torrent / .magnet' : '.nzb',
                })
              }}
            </p>
          </div>

          <!-- qBittorrent Auth Mode Toggle -->
          <div
            v-if="clientType === 'qbittorrent'"
            class="flex flex-wrap items-center justify-between gap-2 rounded-lg border bg-muted/20 px-3 py-2.5"
          >
            <div class="min-w-0">
              <div class="text-xs font-medium">{{ t('downloadClientModal.authMethod') }}</div>
              <div class="text-[11px] text-muted-foreground">
                {{
                  qbitAuthMode === 'api_key'
                    ? t('downloadClientModal.qbitApiKeyHint')
                    : t('downloadClientModal.qbitLoginHint')
                }}
              </div>
            </div>
            <div class="inline-flex rounded-md border bg-background p-0.5 text-xs">
              <button
                type="button"
                class="rounded px-2.5 py-1 font-medium transition-colors cursor-pointer"
                :class="
                  qbitAuthMode === 'api_key'
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:text-foreground'
                "
                @click="setQbitAuthMode('api_key')"
              >
                {{ t('downloadClientModal.apiKey') }}
              </button>
              <button
                type="button"
                class="rounded px-2.5 py-1 font-medium transition-colors cursor-pointer"
                :class="
                  qbitAuthMode === 'login'
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:text-foreground'
                "
                @click="setQbitAuthMode('login')"
              >
                {{ t('downloadClientModal.usernameAndPassword') }}
              </button>
            </div>
          </div>

          <!-- Credentials Row -->
          <div v-if="activePreset.needsSecret" class="grid gap-4 sm:grid-cols-2">
            <div v-if="showUsernameField" class="space-y-1.5">
              <Label>{{ t('downloadClientModal.username') }}</Label>
              <Input v-model="username" class="text-base sm:text-sm" />
            </div>
            <div class="space-y-1.5" :class="{ 'sm:col-span-2': !showUsernameField }">
              <Label>{{ activeSecretLabel }}</Label>
              <div class="flex items-center gap-2">
                <Input
                  v-model="secret"
                  type="password"
                  class="text-base sm:text-sm"
                  :placeholder="
                    clearSecret
                      ? t('downloadClientModal.secretPlaceholderClear')
                      : editingClientId && editingHasSecret
                        ? t('downloadClientModal.secretPlaceholderKeep')
                        : clientType === 'qbittorrent' && qbitAuthMode === 'api_key'
                          ? t('downloadClientModal.secretPlaceholderQbitKey')
                          : t('downloadClientModal.secretPlaceholderEncrypted')
                  "
                  @input="clearSecret = false"
                />
                <Button
                  v-if="editingClientId && editingHasSecret"
                  type="button"
                  size="sm"
                  :variant="clearSecret ? 'destructive' : 'outline'"
                  class="shrink-0"
                  @click="
                    clearSecret = !clearSecret;
                    if (clearSecret) secret = ''
                  "
                >
                  {{ clearSecret ? t('downloadClientModal.undoClear') : t('downloadClientModal.clear') }}
                </Button>
              </div>
            </div>
          </div>

          <!-- Priority + Enabled -->
          <div class="grid gap-4 sm:grid-cols-2 items-end">
            <div class="space-y-1.5">
              <Label>{{ t('downloadClientModal.priority') }}</Label>
              <Input v-model.number="priority" type="number" min="1" max="50" class="text-base sm:text-sm" />
            </div>
            <label class="flex cursor-pointer items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
              <span class="font-medium text-xs">{{ t('downloadClientModal.clientEnabled') }}</span>
              <input v-model="enabled" type="checkbox" class="size-4 accent-primary" />
            </label>
          </div>
        </div>

        <!-- EXPANDABLE BOX 1: Categories & Tags -->
        <div class="rounded-lg border bg-muted/15 overflow-hidden">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
            @click="categoriesExpanded = !categoriesExpanded"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs font-semibold">{{ t('downloadClientModal.categoriesAndTags') }}</span>
                <Badge variant="outline" class="font-mono text-[10px] font-normal">
                  {{ categoriesSummary }}
                </Badge>
                <Badge v-if="parsedTagsCount > 0" variant="secondary" class="text-[10px]">
                  {{ t('downloadClientModal.tagCount', { count: parsedTagsCount }, parsedTagsCount) }}
                </Badge>
              </div>
              <p class="mt-0.5 text-[11px] text-muted-foreground">
                {{ t('downloadClientModal.categoriesDescription') }}
              </p>
            </div>
            <ChevronDown v-if="categoriesExpanded" class="size-4 shrink-0 text-muted-foreground" />
            <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
          </button>

          <div v-if="categoriesExpanded" class="space-y-4 border-t p-3.5">
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('downloadClientModal.moviesCategory') }}</Label>
                <Input v-model="catMovies" class="font-mono text-base sm:text-xs" />
              </div>
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('downloadClientModal.tvCategory') }}</Label>
                <Input v-model="catTv" class="font-mono text-base sm:text-xs" />
              </div>
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('downloadClientModal.animeCategory') }}</Label>
                <Input v-model="catAnime" class="font-mono text-base sm:text-xs" />
              </div>
            </div>

            <div class="space-y-1.5 border-t pt-3">
              <Label class="text-xs">{{ t('downloadClientModal.tagsLabel') }}</Label>
              <Input
                v-model="tagsText"
                class="text-base sm:text-sm"
                :placeholder="t('downloadClientModal.tagsPlaceholder')"
              />
              <p class="text-[11px] text-muted-foreground">
                <template v-if="clientType === 'qbittorrent'">
                  {{ t('downloadClientModal.tagsHintQbit') }}
                </template>
                <template v-else-if="clientType === 'transmission'">
                  {{ t('downloadClientModal.tagsHintTransmission') }}
                </template>
                <template v-else>
                  {{ t('downloadClientModal.tagsHintGeneric', { client: activePreset.label }) }}
                </template>
              </p>
            </div>
          </div>
        </div>

        <!-- EXPANDABLE BOX 2: Behavior & Advanced -->
        <div class="rounded-lg border bg-muted/15 overflow-hidden">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
            @click="advancedExpanded = !advancedExpanded"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs font-semibold">{{ t('downloadClientModal.behaviorAndAdvanced') }}</span>
                <Badge variant="outline" class="text-[10px] font-normal">
                  {{ advancedSummary }}
                </Badge>
              </div>
              <p class="mt-0.5 text-[11px] text-muted-foreground">
                {{
                  isBlackholeClient
                    ? t('downloadClientModal.behaviorDescBlackhole')
                    : activePreset.supportsRelocate
                      ? t('downloadClientModal.behaviorDescRelocate')
                      : t('downloadClientModal.behaviorDescStandard')
                }}
              </p>
            </div>
            <ChevronDown v-if="advancedExpanded" class="size-4 shrink-0 text-muted-foreground" />
            <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
          </button>

          <div v-if="advancedExpanded" class="space-y-4 border-t p-3.5">
            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 text-sm">
              <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2">
                <input v-model="removeCompleted" type="checkbox" class="size-4 accent-primary" />
                <span class="text-xs">{{ t('downloadClientModal.autoRemoveCompleted') }}</span>
              </label>
              <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2">
                <input v-model="removeFailed" type="checkbox" class="size-4 accent-primary" />
                <span class="text-xs">{{ t('downloadClientModal.autoRemoveFailed') }}</span>
              </label>
              <label
                v-if="!isBlackholeClient"
                class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2"
              >
                <input v-model="addPaused" type="checkbox" class="size-4 accent-primary" />
                <span class="text-xs">{{ t('downloadClientModal.addPaused') }}</span>
              </label>
              <label
                v-if="!isBlackholeClient"
                class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2"
              >
                <input v-model="ignoreTls" type="checkbox" class="size-4 accent-primary" />
                <span class="text-xs">{{ t('downloadClientModal.allowSelfSignedTls') }}</span>
              </label>
            </div>

            <div v-if="activePreset.supportsRelocate" class="space-y-1.5 border-t pt-3">
              <Label class="text-xs">{{ t('downloadClientModal.seedRelocatePath') }}</Label>
              <Input
                v-model="seedRelocatePath"
                class="font-mono text-base sm:text-sm"
                :placeholder="t('downloadClientModal.seedRelocatePlaceholder')"
              />
              <p class="text-[11px] text-muted-foreground">
                {{ t('downloadClientModal.seedRelocateHint') }}
              </p>
            </div>
          </div>
        </div>

      </CardContent>
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t px-6 py-3">
        <Button
          size="sm"
          variant="outline"
          class="min-h-10 sm:min-h-9"
          :disabled="testing || saving || !baseUrl.trim()"
          @click="testFormClient"
        >
          {{ testing ? t('downloadClientModal.testing') : t('downloadClientModal.testConnection') }}
        </Button>
        <div class="flex items-center gap-2">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" :disabled="saving" @click="closeModal">
            {{ t('common.cancel') }}
          </Button>
          <Button
            size="sm"
            class="min-h-10 sm:min-h-9"
            :disabled="saving || testing || !name.trim() || !baseUrl.trim()"
            @click="saveClient"
          >
            {{ saving ? t('common.saving') : editingClientId ? t('common.saveChanges') : t('downloadClientModal.saveClient') }}
          </Button>
        </div>
      </div>
    </Card>
  </div>
</template>
