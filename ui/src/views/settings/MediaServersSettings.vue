<script setup lang="ts">
import {
  CircleCheck,
  CircleX,
  Clock,
  FlaskConical,
  Pencil,
  Plus,
  Power,
  RefreshCw,
  ShieldAlert,
  Trash2,
  Tv,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import MediaServerFormModal, {
  type MediaServerPathMapping,
  type MediaServerType,
} from '@/components/MediaServerFormModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch } from '@/lib/api'
import { formatRelativeTime as formatIntlRelativeTime } from '@/lib/format'

const { t, locale } = useI18n()

interface MediaServer {
  id: string
  name: string
  server_type: MediaServerType
  base_url: string
  has_api_token: boolean
  allow_insecure_tls: boolean
  enabled: boolean
  notify_on_import: boolean
  notify_on_upgrade: boolean
  notify_on_rename: boolean
  notify_on_delete: boolean
  path_mappings: MediaServerPathMapping[]
  server_name: string | null
  server_version: string | null
  last_status: string | null
  last_error: string | null
  last_synced_at: string | null
}

interface RemoteLibrary {
  id: string
  name: string
  media_type: string
  locations: string[]
}

interface TestResult {
  server_name: string
  server_version: string
  libraries: RemoteLibrary[]
}

interface RefreshResult {
  server_id: string
  server_name: string
  server_type: string
  status: string
  detail: string
}

const servers = ref<MediaServer[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Shared Add / Edit Media Server Modal state
const showForm = ref(false)
const editingServer = ref<MediaServer | null>(null)

// Card action states (per-card maps so concurrent actions don't clobber each other)
const refreshingIds = ref<Record<string, boolean>>({})
const refreshingAll = ref(false)
const testingCardIds = ref<Record<string, boolean>>({})
const togglingIds = ref<Record<string, boolean>>({})

// Delete confirmation dialog
const deleteTarget = ref<MediaServer | null>(null)
const deleting = ref(false)
const deleteError = ref<string | null>(null)

const enabledServersCount = computed(() => servers.value.filter((s) => s.enabled).length)

const anyModalOpen = computed(() => showForm.value || deleteTarget.value !== null)

watch(anyModalOpen, (open) => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = open ? 'hidden' : ''
  }
})

function onKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape' && deleteTarget.value && !deleting.value) {
    deleteTarget.value = null
  }
}

onBeforeUnmount(() => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = ''
  }
  if (typeof window !== 'undefined') {
    window.removeEventListener('keydown', onKeyDown)
  }
})

async function load() {
  loading.value = true
  error.value = null
  try {
    servers.value = await apiFetch<MediaServer[]>('/api/v1/media-servers')
  } catch (err) {
    error.value = formatApiError(err, 'settingsMediaServers.loadFailed')
  } finally {
    loading.value = false
  }
}

function openCreate() {
  editingServer.value = null
  showForm.value = true
}

function openEdit(srv: MediaServer) {
  editingServer.value = srv
  showForm.value = true
}

function closeForm() {
  showForm.value = false
  editingServer.value = null
}

async function onMediaServerSaved(msg: string) {
  notice.value = msg
  await load()
}

async function testSavedServer(srv: MediaServer) {
  if (testingCardIds.value[srv.id]) return
  testingCardIds.value = { ...testingCardIds.value, [srv.id]: true }
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<TestResult>('/api/v1/media-servers/test', {
      method: 'POST',
      body: JSON.stringify({ id: srv.id }),
    })
    notice.value = t(
      'settingsMediaServers.testConnectedNotice',
      {
        name: srv.name,
        serverName: res.server_name,
        version: res.server_version,
        count: res.libraries.length,
      },
      res.libraries.length,
    )
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError
        ? err.displayMessage()
        : t('settingsMediaServers.testFailedFor', { name: srv.name })
    await load()
  } finally {
    const next = { ...testingCardIds.value }
    delete next[srv.id]
    testingCardIds.value = next
  }
}

async function toggleEnabled(srv: MediaServer) {
  if (togglingIds.value[srv.id]) return
  togglingIds.value = { ...togglingIds.value, [srv.id]: true }
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/media-servers/${srv.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: srv.name,
        server_type: srv.server_type,
        base_url: srv.base_url,
        api_token: null,
        allow_insecure_tls: srv.allow_insecure_tls,
        enabled: !srv.enabled,
        notify_on_import: srv.notify_on_import,
        notify_on_upgrade: srv.notify_on_upgrade,
        notify_on_rename: srv.notify_on_rename,
        notify_on_delete: srv.notify_on_delete,
        path_mappings: srv.path_mappings,
      }),
    })
    notice.value = srv.enabled
      ? t('settingsMediaServers.toggledDisabled', { name: srv.name })
      : t('settingsMediaServers.toggledEnabled', { name: srv.name })
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError
        ? err.displayMessage()
        : t('settingsMediaServers.updateFailedFor', { name: srv.name })
  } finally {
    const next = { ...togglingIds.value }
    delete next[srv.id]
    togglingIds.value = next
  }
}

async function confirmDeleteServer() {
  if (!deleteTarget.value || deleting.value) return
  deleting.value = true
  deleteError.value = null
  notice.value = null
  const target = deleteTarget.value
  try {
    await apiFetch(`/api/v1/media-servers/${target.id}`, { method: 'DELETE' })
    deleteTarget.value = null
    notice.value = t('settingsMediaServers.removedNotice', { name: target.name })
    await load()
  } catch (err) {
    deleteError.value = formatApiError(err, 'settingsMediaServers.deleteFailed')
  } finally {
    deleting.value = false
  }
}

async function refreshNow(srv: MediaServer) {
  if (refreshingIds.value[srv.id] || refreshingAll.value) return
  refreshingIds.value = { ...refreshingIds.value, [srv.id]: true }
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<RefreshResult>(`/api/v1/media-servers/${srv.id}/refresh`, {
      method: 'POST',
      body: JSON.stringify({}),
    })
    notice.value = `${srv.name}: ${res.detail}`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError
        ? err.displayMessage()
        : t('settingsMediaServers.refreshFailedFor', { name: srv.name })
    await load()
  } finally {
    const next = { ...refreshingIds.value }
    delete next[srv.id]
    refreshingIds.value = next
  }
}

async function refreshAllNow() {
  refreshingAll.value = true
  error.value = null
  notice.value = null
  try {
    const results = await apiFetch<RefreshResult[]>('/api/v1/media-servers/refresh-all', {
      method: 'POST',
    })
    const okCount = results.filter((r) => r.status === 'ok').length
    const errCount = results.length - okCount
    if (results.length === 0) {
      notice.value = t('settingsMediaServers.noEnabledToRefresh')
    } else if (errCount === 0) {
      notice.value = t('settingsMediaServers.refreshedAllNotice', { count: okCount }, okCount)
    } else {
      error.value = t('settingsMediaServers.refreshedPartialError', { ok: okCount, failed: errCount })
    }
    await load()
  } catch (err) {
    error.value = formatApiError(err, 'settingsMediaServers.refreshAllFailed')
  } finally {
    refreshingAll.value = false
  }
}

function serverLabel(type: string): string {
  if (type === 'plex') return 'Plex'
  if (type === 'jellyfin') return 'Jellyfin'
  if (type === 'emby') return 'Emby'
  return type
}

function formatLastSynced(iso: string | null): string {
  if (!iso) return t('settingsMediaServers.neverSynced')
  return formatIntlRelativeTime(iso, Date.now(), locale.value) || t('settingsMediaServers.neverSynced')
}

onMounted(() => {
  load()
  if (typeof window !== 'undefined') {
    window.addEventListener('keydown', onKeyDown)
  }
})
</script>

<template>
  <div class="space-y-6">
    <!-- Top Action Bar -->
    <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div class="min-w-0">
        <p class="text-sm text-muted-foreground">
          {{ t('settingsMediaServers.headerDesc') }}
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <Button
          v-if="enabledServersCount > 0"
          size="sm"
          variant="outline"
          class="h-10 sm:h-8"
          :disabled="refreshingAll"
          @click="refreshAllNow"
        >
          <RefreshCw class="size-4" :class="{ 'animate-spin': refreshingAll }" />
          {{ refreshingAll ? t('settingsMediaServers.refreshing') : t('settingsMediaServers.refreshAll') }}
        </Button>
        <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
          <Plus class="size-4" />
          {{ t('settingsMediaServers.addMediaServer') }}
        </Button>
      </div>
    </div>

    <!-- Page Feedback Banners -->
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

    <!-- Configured Servers List -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="text-base">{{ t('settingsMediaServers.cardTitle') }}</CardTitle>
        <CardDescription>
          {{ t('settingsMediaServers.cardDesc') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">{{ t('settingsMediaServers.loading') }}</p>
        <div
          v-else-if="servers.length === 0"
          class="flex flex-col items-center justify-center gap-3 rounded-md border border-dashed py-10 px-4 text-center"
        >
          <Tv class="size-8 text-muted-foreground/60" />
          <div class="space-y-1">
            <p class="text-sm font-medium">{{ t('settingsMediaServers.emptyTitle') }}</p>
            <p class="max-w-md text-xs text-muted-foreground">
              {{ t('settingsMediaServers.emptyDesc') }}
            </p>
          </div>
          <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
            <Plus class="size-4" />
            {{ t('settingsMediaServers.addMediaServer') }}
          </Button>
        </div>
        <div v-else class="divide-y rounded-md border">
          <div
            v-for="srv in servers"
            :key="srv.id"
            class="flex flex-col gap-3 p-3.5 sm:flex-row sm:items-center sm:justify-between"
            :class="{ 'opacity-70': !srv.enabled }"
          >
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="max-w-full truncate text-sm font-medium">{{ srv.name }}</span>
                <Badge variant="outline">{{ serverLabel(srv.server_type) }}</Badge>
                <Badge v-if="!srv.enabled" variant="secondary">{{ t('settingsMediaServers.disabledBadge') }}</Badge>
                <Badge v-else-if="srv.last_status === 'ok'" variant="success">
                  <CircleCheck class="mr-1 size-3" />
                  {{ t('settingsMediaServers.healthyBadge') }}
                </Badge>
                <Badge v-else-if="srv.last_status === 'error'" variant="destructive">
                  <CircleX class="mr-1 size-3" />
                  {{ t('settingsMediaServers.errorBadge') }}
                </Badge>
                <Badge v-else variant="outline">{{ t('settingsMediaServers.untestedBadge') }}</Badge>
                <Badge
                  v-if="srv.allow_insecure_tls"
                  variant="outline"
                  class="border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-300"
                >
                  {{ t('settingsMediaServers.selfSignedTlsBadge') }}
                </Badge>
              </div>

              <p class="break-all font-mono text-xs text-muted-foreground">{{ srv.base_url }}</p>

              <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                <span v-if="srv.server_name" class="font-medium text-foreground/80">
                  {{ srv.server_name
                  }}<template v-if="srv.server_version"> v{{ srv.server_version }}</template>
                </span>
                <span class="inline-flex items-center gap-1">
                  <Clock class="size-3 shrink-0" />
                  {{ formatLastSynced(srv.last_synced_at) }}
                </span>
                <span v-if="srv.path_mappings.length > 0">
                  {{ t('settingsMediaServers.pathMappingsCount', { count: srv.path_mappings.length }, srv.path_mappings.length) }}
                </span>
              </div>

              <div class="flex flex-wrap items-center gap-1.5 pt-0.5">
                <Badge
                  v-if="srv.notify_on_import"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsMediaServers.triggerImport') }}
                </Badge>
                <Badge
                  v-if="srv.notify_on_upgrade"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsMediaServers.triggerUpgrade') }}
                </Badge>
                <Badge
                  v-if="srv.notify_on_rename"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsMediaServers.triggerRename') }}
                </Badge>
                <Badge
                  v-if="srv.notify_on_delete"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsMediaServers.triggerDelete') }}
                </Badge>
              </div>

              <p v-if="srv.last_error" class="break-words text-xs text-destructive">
                {{ srv.last_error }}
              </p>
            </div>

            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="Boolean(testingCardIds[srv.id])"
                @click="testSavedServer(srv)"
              >
                <FlaskConical
                  class="size-3.5"
                  :class="{ 'animate-pulse': Boolean(testingCardIds[srv.id]) }"
                />
                {{ testingCardIds[srv.id] ? t('settingsMediaServers.testing') : t('settingsMediaServers.test') }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="Boolean(refreshingIds[srv.id]) || refreshingAll"
                @click="refreshNow(srv)"
              >
                <RefreshCw
                  class="size-3.5"
                  :class="{ 'animate-spin': Boolean(refreshingIds[srv.id]) }"
                />
                {{ t('common.refresh') }}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :disabled="Boolean(togglingIds[srv.id])"
                :aria-label="srv.enabled ? t('settingsMediaServers.disableAria', { name: srv.name }) : t('settingsMediaServers.enableAria', { name: srv.name })"
                @click="toggleEnabled(srv)"
              >
                <Power
                  class="size-4 sm:size-3.5"
                  :class="srv.enabled ? 'text-emerald-600 dark:text-emerald-400' : 'text-muted-foreground'"
                />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="t('settingsMediaServers.editAria', { name: srv.name })"
                @click="openEdit(srv)"
              >
                <Pencil class="size-4 sm:size-3.5" />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="t('settingsMediaServers.deleteAria', { name: srv.name })"
                @click="deleteError = null; deleteTarget = srv"
              >
                <Trash2 class="size-4 text-destructive sm:size-3.5" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Standardized Add / Edit Media Server Modal (shared with Setup Wizard) -->
    <MediaServerFormModal
      :open="showForm"
      :server="editingServer"
      @close="closeForm"
      @saved="onMediaServerSaved"
      @tested="load"
    />

    <!-- Delete Confirmation Modal -->
    <div
      v-if="deleteTarget"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
      role="dialog"
      aria-modal="true"
      :aria-label="t('settingsMediaServers.deleteModalAria')"
    >
      <div
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
      >
        <div class="flex items-start gap-3 border-b px-4 py-3.5 sm:px-5">
          <ShieldAlert class="mt-0.5 size-5 shrink-0 text-destructive" />
          <div class="min-w-0">
            <h2 class="text-base font-semibold">{{ t('settingsMediaServers.removeTitle') }}</h2>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t('settingsMediaServers.removeSubtitle') }}
            </p>
          </div>
        </div>
        <div class="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-4 text-sm sm:px-5">
          <div
            v-if="deleteError"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {{ deleteError }}
          </div>
          <p>
            {{ t('settingsMediaServers.removeConfirmPrefix') }}
            <span class="font-semibold break-words">"{{ deleteTarget.name }}"</span>{{ t('settingsMediaServers.removeConfirmSuffix') }}
          </p>
        </div>
        <div class="flex items-center justify-end gap-2 border-t bg-muted/20 px-4 py-3 sm:px-5">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="deleting"
            @click="deleteTarget = null"
          >
            {{ t('common.cancel') }}
          </Button>
          <Button
            type="button"
            variant="destructive"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="deleting"
            @click="confirmDeleteServer"
          >
            {{ deleting ? t('settingsMediaServers.removing') : t('settingsMediaServers.removeServer') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
