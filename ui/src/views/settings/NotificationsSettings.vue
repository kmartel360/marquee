<script setup lang="ts">
import {
  Bell,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  CircleX,
  Clock,
  Eye,
  EyeOff,
  Pencil,
  Plus,
  Power,
  Send,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { formatRelativeTime as formatIntlRelativeTime } from '@/lib/format'

const { t, locale } = useI18n()

type ChannelType = 'discord' | 'ntfy' | 'gotify' | 'pushover' | 'telegram' | 'webhook'

interface ChannelPublicConfig {
  url?: string
  username?: string
  chat_id?: string
  priority?: number
}

interface NotificationChannel {
  id: string
  name: string
  channel_type: ChannelType
  enabled: boolean
  allow_insecure_tls: boolean
  on_grab: boolean
  on_import: boolean
  on_upgrade: boolean
  on_rename: boolean
  on_delete: boolean
  on_download_failed: boolean
  on_health_issue: boolean
  config: ChannelPublicConfig
  has_secret: boolean
  last_status: string | null
  last_error: string | null
  last_sent_at: string | null
}

const providerOptions = computed<{ value: ChannelType; label: string; subtitle: string }[]>(() => [
  { value: 'discord', label: 'Discord', subtitle: t('settingsNotifications.providers.discordSubtitle') },
  { value: 'ntfy', label: 'ntfy', subtitle: t('settingsNotifications.providers.ntfySubtitle') },
  { value: 'gotify', label: 'Gotify', subtitle: t('settingsNotifications.providers.gotifySubtitle') },
  { value: 'pushover', label: 'Pushover', subtitle: t('settingsNotifications.providers.pushoverSubtitle') },
  { value: 'telegram', label: 'Telegram', subtitle: t('settingsNotifications.providers.telegramSubtitle') },
  {
    value: 'webhook',
    label: t('settingsNotifications.providers.webhookLabel'),
    subtitle: t('settingsNotifications.providers.webhookSubtitle'),
  },
])

const channels = ref<NotificationChannel[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Modal state
const showForm = ref(false)
const editingId = ref<string | null>(null)
const editingHasSecret = ref(false)
const clearOptionalSecret = ref(false)
const saving = ref(false)
const testing = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)
const showPrimarySecret = ref(false)
const showSecondarySecret = ref(false)

// Collapsible sections
const showTriggersSection = ref(false)
const showAdvancedSection = ref(false)

// Card states (per-card maps so concurrent actions don't clobber each other)
const testingIds = ref<Record<string, boolean>>({})
const togglingIds = ref<Record<string, boolean>>({})

// Delete confirmation modal
const deleteTarget = ref<NotificationChannel | null>(null)
const deleting = ref(false)
const deleteError = ref<string | null>(null)

const form = ref({
  name: '',
  channel_type: 'discord' as ChannelType,
  enabled: true,
  allow_insecure_tls: false,
  on_grab: true,
  on_import: true,
  on_upgrade: true,
  on_rename: true,
  on_delete: false,
  on_download_failed: true,
  on_health_issue: true,
  url: '',
  username: '',
  chat_id: '',
  priority: '',
  webhook_url: '',
  token: '',
  user_key: '',
  signing_secret: '',
})

const triggersSummary = computed(() => {
  if (!form.value.enabled) return t('settingsNotifications.triggersDisabled')
  const count = [
    form.value.on_grab,
    form.value.on_import,
    form.value.on_upgrade,
    form.value.on_rename,
    form.value.on_delete,
    form.value.on_download_failed,
    form.value.on_health_issue,
  ].filter(Boolean).length
  return t('settingsNotifications.triggersActiveCount', { count })
})

const advancedSummary = computed(() => {
  const parts: string[] = []
  if (
    (form.value.channel_type === 'pushover' || form.value.channel_type === 'telegram') &&
    form.value.url.trim()
  ) {
    parts.push(t('settingsNotifications.customApiUrl'))
  }
  if (form.value.allow_insecure_tls) {
    parts.push(t('settingsNotifications.selfSignedTls'))
  }
  return parts.length > 0 ? parts.join(' · ') : t('settingsNotifications.defaults')
})

const anyModalOpen = computed(() => showForm.value || deleteTarget.value !== null)

watch(anyModalOpen, (open) => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = open ? 'hidden' : ''
  }
})

function onKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (deleteTarget.value && !deleting.value) {
      deleteTarget.value = null
    } else if (showForm.value && !saving.value) {
      showForm.value = false
    }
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
    channels.value = await apiFetch<NotificationChannel[]>('/api/v1/notifications')
  } catch (err) {
    error.value = formatApiError(err, t('settingsNotifications.loadFailed'))
  } finally {
    loading.value = false
  }
}

function openCreate() {
  editingId.value = null
  editingHasSecret.value = false
  clearOptionalSecret.value = false
  modalError.value = null
  modalNotice.value = null
  showPrimarySecret.value = false
  showSecondarySecret.value = false
  showTriggersSection.value = false
  showAdvancedSection.value = false
  form.value = {
    name: '',
    channel_type: 'discord',
    enabled: true,
    allow_insecure_tls: false,
    on_grab: true,
    on_import: true,
    on_upgrade: true,
    on_rename: true,
    on_delete: false,
    on_download_failed: true,
    on_health_issue: true,
    url: '',
    username: '',
    chat_id: '',
    priority: '',
    webhook_url: '',
    token: '',
    user_key: '',
    signing_secret: '',
  }
  showForm.value = true
}

function openEdit(ch: NotificationChannel) {
  editingId.value = ch.id
  editingHasSecret.value = ch.has_secret
  clearOptionalSecret.value = false
  modalError.value = null
  modalNotice.value = null
  showPrimarySecret.value = false
  showSecondarySecret.value = false
  showTriggersSection.value =
    !ch.enabled ||
    !ch.on_grab ||
    !ch.on_import ||
    !ch.on_upgrade ||
    !ch.on_rename ||
    ch.on_delete ||
    !ch.on_download_failed ||
    !ch.on_health_issue
  showAdvancedSection.value =
    ch.allow_insecure_tls ||
    ((ch.channel_type === 'pushover' || ch.channel_type === 'telegram') &&
      Boolean(ch.config.url?.trim()))
  form.value = {
    name: ch.name,
    channel_type: ch.channel_type,
    enabled: ch.enabled,
    allow_insecure_tls: ch.allow_insecure_tls,
    on_grab: ch.on_grab,
    on_import: ch.on_import,
    on_upgrade: ch.on_upgrade,
    on_rename: ch.on_rename,
    on_delete: ch.on_delete,
    on_download_failed: ch.on_download_failed,
    on_health_issue: ch.on_health_issue,
    url: ch.config.url ?? '',
    username: ch.config.username ?? '',
    chat_id: ch.config.chat_id ?? '',
    priority: ch.config.priority !== undefined ? String(ch.config.priority) : '',
    webhook_url: '',
    token: '',
    user_key: '',
    signing_secret: '',
  }
  showForm.value = true
}

function selectProvider(ct: ChannelType) {
  if (editingId.value) return
  form.value.channel_type = ct
  form.value.priority = ''
  form.value.url = ''
  modalError.value = null
  modalNotice.value = null
}

function parseIntPriority(raw: string): number | undefined {
  const trimmed = raw.trim()
  if (trimmed === '') return undefined
  const num = Number(trimmed)
  if (!Number.isFinite(num)) return undefined
  return Math.trunc(num)
}

function buildPayload() {
  const ct = form.value.channel_type
  const prioNum = parseIntPriority(form.value.priority)
  const config: NotificationChannel['config'] = {}
  const secrets: Record<string, string | undefined> = {}

  if (ct === 'discord') {
    config.username = form.value.username.trim() || undefined
    secrets.webhook_url = form.value.webhook_url.trim() || undefined
  } else if (ct === 'ntfy') {
    config.url = form.value.url.trim() || undefined
    config.priority = prioNum
    secrets.token = clearOptionalSecret.value ? '' : form.value.token.trim() || undefined
  } else if (ct === 'gotify') {
    config.url = form.value.url.trim() || undefined
    config.priority = prioNum
    secrets.token = form.value.token.trim() || undefined
  } else if (ct === 'pushover') {
    config.url = form.value.url.trim() || undefined
    config.priority = prioNum
    secrets.token = form.value.token.trim() || undefined
    secrets.user_key = form.value.user_key.trim() || undefined
  } else if (ct === 'telegram') {
    config.chat_id = form.value.chat_id.trim() || undefined
    config.url = form.value.url.trim() || undefined
    secrets.token = form.value.token.trim() || undefined
  } else if (ct === 'webhook') {
    config.url = form.value.url.trim() || undefined
    secrets.signing_secret = clearOptionalSecret.value
      ? ''
      : form.value.signing_secret.trim() || undefined
  }

  return {
    name: form.value.name,
    channel_type: ct,
    enabled: form.value.enabled,
    allow_insecure_tls: form.value.allow_insecure_tls,
    on_grab: form.value.on_grab,
    on_import: form.value.on_import,
    on_upgrade: form.value.on_upgrade,
    on_rename: form.value.on_rename,
    on_delete: form.value.on_delete,
    on_download_failed: form.value.on_download_failed,
    on_health_issue: form.value.on_health_issue,
    config,
    secrets,
  }
}

async function testFormChannel() {
  if (testing.value || saving.value) return
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const payload = buildPayload()
    await apiFetch('/api/v1/notifications/test', {
      method: 'POST',
      body: JSON.stringify({
        id: editingId.value,
        channel_type: payload.channel_type,
        allow_insecure_tls: payload.allow_insecure_tls,
        config: payload.config,
        secrets: payload.secrets,
      }),
    })
    modalNotice.value = t('settingsNotifications.testDelivered')
    if (editingId.value) {
      await load()
    }
  } catch (err) {
    modalError.value = formatApiError(err, t('settingsNotifications.testFailed'))
  } finally {
    testing.value = false
  }
}

async function testSavedChannel(ch: NotificationChannel) {
  if (testingIds.value[ch.id]) return
  testingIds.value = { ...testingIds.value, [ch.id]: true }
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/notifications/test', {
      method: 'POST',
      body: JSON.stringify({ id: ch.id }),
    })
    notice.value = t('settingsNotifications.testSentTo', { name: ch.name })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsNotifications.testFailedFor', { name: ch.name }))
    await load()
  } finally {
    const next = { ...testingIds.value }
    delete next[ch.id]
    testingIds.value = next
  }
}

async function toggleEnabled(ch: NotificationChannel) {
  if (togglingIds.value[ch.id]) return
  togglingIds.value = { ...togglingIds.value, [ch.id]: true }
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/notifications/${ch.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: ch.name,
        channel_type: ch.channel_type,
        enabled: !ch.enabled,
        allow_insecure_tls: ch.allow_insecure_tls,
        on_grab: ch.on_grab,
        on_import: ch.on_import,
        on_upgrade: ch.on_upgrade,
        on_rename: ch.on_rename,
        on_delete: ch.on_delete,
        on_download_failed: ch.on_download_failed,
        on_health_issue: ch.on_health_issue,
        config: ch.config,
        secrets: {},
      }),
    })
    notice.value = ch.enabled
      ? t('settingsNotifications.toggledDisabled', { name: ch.name })
      : t('settingsNotifications.toggledEnabled', { name: ch.name })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsNotifications.updateFailedFor', { name: ch.name }))
  } finally {
    const next = { ...togglingIds.value }
    delete next[ch.id]
    togglingIds.value = next
  }
}

async function saveChannel() {
  if (saving.value || testing.value) return
  saving.value = true
  modalError.value = null
  modalNotice.value = null
  error.value = null
  notice.value = null
  try {
    const payload = buildPayload()
    if (editingId.value) {
      await apiFetch(`/api/v1/notifications/${editingId.value}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
      notice.value = t('settingsNotifications.updatedNotice', { name: form.value.name })
    } else {
      await apiFetch('/api/v1/notifications', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      notice.value = t('settingsNotifications.addedNotice', { name: form.value.name })
    }
    showForm.value = false
    await load()
  } catch (err) {
    modalError.value = formatApiError(err, t('settingsNotifications.saveFailed'))
  } finally {
    saving.value = false
  }
}

async function confirmDeleteChannel() {
  if (!deleteTarget.value || deleting.value) return
  deleting.value = true
  deleteError.value = null
  notice.value = null
  const target = deleteTarget.value
  try {
    await apiFetch(`/api/v1/notifications/${target.id}`, { method: 'DELETE' })
    deleteTarget.value = null
    notice.value = t('settingsNotifications.removedNotice', { name: target.name })
    await load()
  } catch (err) {
    deleteError.value = formatApiError(err, t('settingsNotifications.deleteFailed'))
  } finally {
    deleting.value = false
  }
}

function typeLabel(ct: ChannelType): string {
  const labels: Record<ChannelType, string> = {
    discord: 'Discord',
    ntfy: 'ntfy',
    gotify: 'Gotify',
    pushover: 'Pushover',
    telegram: 'Telegram',
    webhook: t('settingsNotifications.providers.webhookLabel'),
  }
  return labels[ct] ?? ct
}

function channelTargetSummary(ch: NotificationChannel): string | null {
  if (ch.config.url) return ch.config.url
  if (ch.channel_type === 'telegram' && ch.config.chat_id) {
    return t('settingsNotifications.chatSummary', { id: ch.config.chat_id })
  }
  if (ch.channel_type === 'discord' && ch.config.username) {
    return t('settingsNotifications.asUsernameSummary', { username: ch.config.username })
  }
  return null
}

function formatRelativeTime(iso: string | null): string {
  if (!iso) return t('settingsNotifications.neverSent')
  return formatIntlRelativeTime(iso, undefined, locale.value)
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
          {{ t('settingsNotifications.headerDesc') }}
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
          <Plus class="size-4" />
          {{ t('settingsNotifications.addChannel') }}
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

    <!-- Configured Channels List -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="text-base">{{ t('settingsNotifications.configuredTitle') }}</CardTitle>
        <CardDescription>
          {{ t('settingsNotifications.configuredDesc') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">{{ t('settingsNotifications.loading') }}</p>
        <div
          v-else-if="channels.length === 0"
          class="flex flex-col items-center justify-center gap-3 rounded-md border border-dashed py-10 px-4 text-center"
        >
          <Bell class="size-8 text-muted-foreground/60" />
          <div class="space-y-1">
            <p class="text-sm font-medium">{{ t('settingsNotifications.emptyTitle') }}</p>
            <p class="max-w-md text-xs text-muted-foreground">
              {{ t('settingsNotifications.emptyDesc') }}
            </p>
          </div>
          <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
            <Plus class="size-4" />
            {{ t('settingsNotifications.addChannel') }}
          </Button>
        </div>
        <div v-else class="divide-y rounded-md border">
          <div
            v-for="ch in channels"
            :key="ch.id"
            class="flex flex-col gap-3 p-3.5 sm:flex-row sm:items-center sm:justify-between"
            :class="{ 'opacity-70': !ch.enabled }"
          >
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="max-w-full truncate text-sm font-medium">{{ ch.name }}</span>
                <Badge variant="outline">{{ typeLabel(ch.channel_type) }}</Badge>
                <Badge v-if="!ch.enabled" variant="secondary">{{ t('settingsNotifications.disabledBadge') }}</Badge>
                <Badge v-else-if="ch.last_status === 'ok'" variant="success">
                  <CircleCheck class="mr-1 size-3" />
                  {{ t('settingsNotifications.deliveredBadge') }}
                </Badge>
                <Badge v-else-if="ch.last_status === 'error'" variant="destructive">
                  <CircleX class="mr-1 size-3" />
                  {{ t('settingsNotifications.errorBadge') }}
                </Badge>
                <Badge v-else variant="outline">{{ t('settingsNotifications.untestedBadge') }}</Badge>
                <Badge
                  v-if="ch.allow_insecure_tls"
                  variant="outline"
                  class="border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-300"
                >
                  {{ t('settingsNotifications.selfSignedTlsBadge') }}
                </Badge>
              </div>

              <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                <span
                  v-if="channelTargetSummary(ch)"
                  class="break-all font-mono"
                >
                  {{ channelTargetSummary(ch) }}
                </span>
                <span class="inline-flex items-center gap-1">
                  <Clock class="size-3 shrink-0" />
                  {{ formatRelativeTime(ch.last_sent_at) }}
                </span>
              </div>

              <div class="flex flex-wrap items-center gap-1.5 pt-0.5">
                <Badge
                  v-if="ch.on_grab"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeGrab') }}
                </Badge>
                <Badge
                  v-if="ch.on_import"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeImport') }}
                </Badge>
                <Badge
                  v-if="ch.on_upgrade"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeUpgrade') }}
                </Badge>
                <Badge
                  v-if="ch.on_rename"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeRename') }}
                </Badge>
                <Badge
                  v-if="ch.on_delete"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeDelete') }}
                </Badge>
                <Badge
                  v-if="ch.on_download_failed"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeFailed') }}
                </Badge>
                <Badge
                  v-if="ch.on_health_issue"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  {{ t('settingsNotifications.badgeHealth') }}
                </Badge>
              </div>

              <p v-if="ch.last_error" class="break-words text-xs text-destructive">
                {{ ch.last_error }}
              </p>
            </div>

            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="Boolean(testingIds[ch.id])"
                @click="testSavedChannel(ch)"
              >
                <Send class="size-3.5" />
                {{ testingIds[ch.id] ? t('settingsNotifications.sending') : t('settingsNotifications.test') }}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :disabled="Boolean(togglingIds[ch.id])"
                :aria-label="ch.enabled ? t('settingsNotifications.disableAria', { name: ch.name }) : t('settingsNotifications.enableAria', { name: ch.name })"
                @click="toggleEnabled(ch)"
              >
                <Power
                  class="size-4 sm:size-3.5"
                  :class="
                    ch.enabled
                      ? 'text-emerald-600 dark:text-emerald-400'
                      : 'text-muted-foreground'
                  "
                />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="t('settingsNotifications.editAria', { name: ch.name })"
                @click="openEdit(ch)"
              >
                <Pencil class="size-4 sm:size-3.5" />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="t('settingsNotifications.deleteAria', { name: ch.name })"
                @click="deleteError = null; deleteTarget = ch"
              >
                <Trash2 class="size-4 text-destructive sm:size-3.5" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Standardized Add / Edit Notification Channel Modal -->
    <div
      v-if="showForm"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
      role="dialog"
      aria-modal="true"
      :aria-label="editingId ? t('settingsNotifications.editModalTitle') : t('settingsNotifications.addModalTitle')"
    >
      <div
        class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
      >
        <!-- Pinned Header -->
        <div class="flex items-start justify-between gap-3 border-b px-4 py-3.5 sm:px-6">
          <div class="min-w-0">
            <h2 class="text-base font-semibold">
              {{ editingId ? t('settingsNotifications.editModalTitle') : t('settingsNotifications.addModalTitle') }}
            </h2>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t('settingsNotifications.modalSubtitle') }}
            </p>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="size-10 shrink-0 p-0 sm:size-8"
            :aria-label="t('settingsNotifications.closeModalAria')"
            :disabled="saving"
            @click="showForm = false"
          >
            <X class="size-4" />
          </Button>
        </div>

        <!-- Scrollable Body -->
        <form
          id="notification-channel-form"
          class="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-4 sm:px-6"
          @submit.prevent="saveChannel"
        >
          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive break-words"
          >
            {{ modalError }}
          </div>
          <div
            v-if="modalNotice"
            class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300 break-words"
          >
            {{ modalNotice }}
          </div>

          <!-- Provider Picker (locked on edit) -->
          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-2">
              <Label>{{ t('settingsNotifications.providerLabel') }}</Label>
              <Badge v-if="editingId" variant="outline" class="text-xs font-normal">
                {{ t('settingsNotifications.providerFixed', { label: typeLabel(form.channel_type) }) }}
              </Badge>
            </div>
            <div v-if="!editingId" class="grid grid-cols-2 gap-2 sm:grid-cols-3">
              <button
                v-for="opt in providerOptions"
                :key="opt.value"
                type="button"
                class="flex min-h-12 flex-col items-start rounded-md border p-2.5 text-left transition-colors"
                :class="
                  form.channel_type === opt.value
                    ? 'border-primary bg-primary/10'
                    : 'border-border bg-card hover:bg-muted/40'
                "
                @click="selectProvider(opt.value)"
              >
                <span class="text-sm font-medium">{{ opt.label }}</span>
                <span class="mt-0.5 text-[11px] text-muted-foreground">{{ opt.subtitle }}</span>
              </button>
            </div>
          </div>

          <!-- Channel Name -->
          <div class="space-y-1.5">
            <Label for="nf-name">{{ t('settingsNotifications.channelNameLabel') }}</Label>
            <Input
              id="nf-name"
              v-model="form.name"
              class="text-base sm:text-sm"
              :placeholder="t('settingsNotifications.channelNamePlaceholder')"
              required
            />
          </div>

          <!-- Provider-Specific Fields -->
          <!-- Discord -->
          <div
            v-if="form.channel_type === 'discord'"
            class="grid grid-cols-1 gap-4 sm:grid-cols-2"
          >
            <div class="space-y-1.5 sm:col-span-2">
              <Label for="nf-discord-url">{{ t('settingsNotifications.discordWebhookUrlLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-discord-url"
                  v-model="form.webhook_url"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    editingId
                      ? t('settingsNotifications.leaveBlankKeepUrl')
                      : 'https://discord.com/api/webhooks/...'
                  "
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideWebhookUrlAria') : t('settingsNotifications.showWebhookUrlAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
            <div class="space-y-1.5 sm:col-span-2">
              <Label for="nf-discord-user">{{ t('settingsNotifications.botUsernameLabel') }}</Label>
              <Input
                id="nf-discord-user"
                v-model="form.username"
                class="text-base sm:text-sm"
                placeholder="Marquee"
              />
            </div>
          </div>

          <!-- ntfy -->
          <div
            v-else-if="form.channel_type === 'ntfy'"
            class="grid grid-cols-1 gap-4 sm:grid-cols-2"
          >
            <div class="space-y-1.5">
              <Label for="nf-ntfy-url">{{ t('settingsNotifications.ntfyTopicUrlLabel') }}</Label>
              <Input
                id="nf-ntfy-url"
                v-model="form.url"
                class="text-base sm:text-sm"
                placeholder="https://ntfy.sh/my-marquee-topic"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="nf-ntfy-prio">{{ t('settingsNotifications.ntfyPriorityLabel') }}</Label>
              <Input
                id="nf-ntfy-prio"
                v-model="form.priority"
                type="number"
                step="1"
                min="1"
                max="5"
                class="text-base sm:text-sm"
                placeholder="3"
              />
            </div>
            <div class="space-y-1.5 sm:col-span-2">
              <Label for="nf-ntfy-tok">{{ t('settingsNotifications.accessTokenOptionalLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-ntfy-tok"
                  v-model="form.token"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    clearOptionalSecret
                      ? t('settingsNotifications.willBeClearedPlaceholder')
                      : editingId && editingHasSecret
                        ? t('settingsNotifications.leaveBlankKeepToken')
                        : 'tk_...'
                  "
                  @input="clearOptionalSecret = false"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideTokenAria') : t('settingsNotifications.showTokenAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
                <Button
                  v-if="editingId && editingHasSecret"
                  type="button"
                  size="sm"
                  :variant="clearOptionalSecret ? 'destructive' : 'outline'"
                  class="h-10 shrink-0 sm:h-9"
                  @click="
                    clearOptionalSecret = !clearOptionalSecret;
                    if (clearOptionalSecret) form.token = ''
                  "
                >
                  {{ clearOptionalSecret ? t('settingsNotifications.undoClear') : t('settingsNotifications.clear') }}
                </Button>
              </div>
            </div>
          </div>

          <!-- Gotify -->
          <div
            v-else-if="form.channel_type === 'gotify'"
            class="grid grid-cols-1 gap-4 sm:grid-cols-2"
          >
            <div class="space-y-1.5">
              <Label for="nf-gotify-url">{{ t('settingsNotifications.gotifyUrlLabel') }}</Label>
              <Input
                id="nf-gotify-url"
                v-model="form.url"
                class="text-base sm:text-sm"
                placeholder="https://gotify.example.com"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="nf-gotify-prio">{{ t('settingsNotifications.gotifyPriorityLabel') }}</Label>
              <Input
                id="nf-gotify-prio"
                v-model="form.priority"
                type="number"
                step="1"
                min="0"
                max="10"
                class="text-base sm:text-sm"
                placeholder="5"
              />
            </div>
            <div class="space-y-1.5 sm:col-span-2">
              <Label for="nf-gotify-tok">{{ t('settingsNotifications.gotifyTokenLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-gotify-tok"
                  v-model="form.token"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="editingId ? t('settingsNotifications.leaveBlankKeepToken') : t('settingsNotifications.gotifyTokenPlaceholder')"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideTokenAria') : t('settingsNotifications.showTokenAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
          </div>

          <!-- Pushover -->
          <div
            v-else-if="form.channel_type === 'pushover'"
            class="grid grid-cols-1 gap-4 sm:grid-cols-2"
          >
            <div class="space-y-1.5">
              <Label for="nf-po-tok">{{ t('settingsNotifications.pushoverTokenLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-po-tok"
                  v-model="form.token"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    editingId ? t('settingsNotifications.leaveBlankKeepToken') : t('settingsNotifications.pushoverTokenPlaceholder')
                  "
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideApiTokenAria') : t('settingsNotifications.showApiTokenAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
            <div class="space-y-1.5">
              <Label for="nf-po-user">{{ t('settingsNotifications.pushoverUserKeyLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-po-user"
                  v-model="form.user_key"
                  :type="showSecondarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    editingId ? t('settingsNotifications.leaveBlankKeepUserKey') : t('settingsNotifications.pushoverUserKeyPlaceholder')
                  "
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showSecondarySecret ? t('settingsNotifications.hideUserKeyAria') : t('settingsNotifications.showUserKeyAria')"
                  @click="showSecondarySecret = !showSecondarySecret"
                >
                  <EyeOff v-if="showSecondarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
            <div class="space-y-1.5 sm:col-span-2">
              <Label for="nf-po-prio">{{ t('settingsNotifications.priorityLabel') }}</Label>
              <select
                id="nf-po-prio"
                v-model="form.priority"
                class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:h-9 sm:text-sm"
              >
                <option value="">{{ t('settingsNotifications.pushoverPrioDefault') }}</option>
                <option value="-2">{{ t('settingsNotifications.pushoverPrioLowest') }}</option>
                <option value="-1">{{ t('settingsNotifications.pushoverPrioLow') }}</option>
                <option value="0">{{ t('settingsNotifications.pushoverPrioNormal') }}</option>
                <option value="1">{{ t('settingsNotifications.pushoverPrioHigh') }}</option>
              </select>
            </div>
          </div>

          <!-- Telegram -->
          <div
            v-else-if="form.channel_type === 'telegram'"
            class="grid grid-cols-1 gap-4 sm:grid-cols-2"
          >
            <div class="space-y-1.5">
              <Label for="nf-tg-tok">{{ t('settingsNotifications.telegramTokenLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-tg-tok"
                  v-model="form.token"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    editingId ? t('settingsNotifications.leaveBlankKeepToken') : '123456:ABC-DEF...'
                  "
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideBotTokenAria') : t('settingsNotifications.showBotTokenAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
            <div class="space-y-1.5">
              <Label for="nf-tg-chat">{{ t('settingsNotifications.telegramChatIdLabel') }}</Label>
              <Input
                id="nf-tg-chat"
                v-model="form.chat_id"
                class="text-base sm:text-sm"
                placeholder="-1001234567890"
              />
            </div>
          </div>

          <!-- Generic Webhook -->
          <div v-else class="space-y-4">
            <div class="space-y-1.5">
              <Label for="nf-wh-url">{{ t('settingsNotifications.webhookTargetUrlLabel') }}</Label>
              <Input
                id="nf-wh-url"
                v-model="form.url"
                class="text-base sm:text-sm"
                placeholder="https://n8n.example.com/webhook/marquee"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="nf-wh-sec">{{ t('settingsNotifications.webhookSigningSecretLabel') }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="nf-wh-sec"
                  v-model="form.signing_secret"
                  :type="showPrimarySecret ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="
                    clearOptionalSecret
                      ? t('settingsNotifications.willBeClearedPlaceholder')
                      : editingId && editingHasSecret
                        ? t('settingsNotifications.leaveBlankKeepSecret')
                        : t('settingsNotifications.optionalSharedSecret')
                  "
                  @input="clearOptionalSecret = false"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showPrimarySecret ? t('settingsNotifications.hideSigningSecretAria') : t('settingsNotifications.showSigningSecretAria')"
                  @click="showPrimarySecret = !showPrimarySecret"
                >
                  <EyeOff v-if="showPrimarySecret" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
                <Button
                  v-if="editingId && editingHasSecret"
                  type="button"
                  size="sm"
                  :variant="clearOptionalSecret ? 'destructive' : 'outline'"
                  class="h-10 shrink-0 sm:h-9"
                  @click="
                    clearOptionalSecret = !clearOptionalSecret;
                    if (clearOptionalSecret) form.signing_secret = ''
                  "
                >
                  {{ clearOptionalSecret ? t('settingsNotifications.undoClear') : t('settingsNotifications.clear') }}
                </Button>
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('settingsNotifications.webhookSignatureHintPrefix') }}
                <code class="font-mono">X-Marquee-Event</code>
                {{ t('settingsNotifications.webhookSignatureHintMiddle') }}
                <code class="font-mono">X-Marquee-Signature-256: sha256=&lt;hex&gt;</code>
                {{ t('settingsNotifications.webhookSignatureHintSuffix') }}
              </p>
            </div>
          </div>

          <!-- Collapsible Section: Event Triggers & Status -->
          <div class="rounded-md border">
            <button
              type="button"
              class="flex min-h-11 w-full items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium hover:bg-muted/40"
              @click="showTriggersSection = !showTriggersSection"
            >
              <span class="flex items-center gap-2">
                <ChevronDown v-if="showTriggersSection" class="size-4 text-muted-foreground" />
                <ChevronRight v-else class="size-4 text-muted-foreground" />
                {{ t('settingsNotifications.eventTriggersTitle') }}
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ triggersSummary }}
              </Badge>
            </button>
            <div v-if="showTriggersSection" class="space-y-1 border-t px-3.5 py-3 text-sm">
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input v-model="form.enabled" type="checkbox" class="size-4 rounded border-input" />
                <span>{{ t('settingsNotifications.enabledCheckbox') }}</span>
              </label>
              <div class="grid grid-cols-1 gap-1 pt-1 sm:grid-cols-2">
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_grab"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onGrab') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_import"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onImport') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_upgrade"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onUpgrade') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_rename"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onRename') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_delete"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onDelete') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_download_failed"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onDownloadFailed') }}</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.on_health_issue"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>{{ t('settingsNotifications.onHealthIssue') }}</span>
                </label>
              </div>
            </div>
          </div>

          <!-- Collapsible Section: Advanced & TLS -->
          <div class="rounded-md border">
            <button
              type="button"
              class="flex min-h-11 w-full items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium hover:bg-muted/40"
              @click="showAdvancedSection = !showAdvancedSection"
            >
              <span class="flex items-center gap-2">
                <ChevronDown v-if="showAdvancedSection" class="size-4 text-muted-foreground" />
                <ChevronRight v-else class="size-4 text-muted-foreground" />
                {{ t('settingsNotifications.advancedTlsTitle') }}
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ advancedSummary }}
              </Badge>
            </button>
            <div v-if="showAdvancedSection" class="space-y-3 border-t px-3.5 py-3">
              <div v-if="form.channel_type === 'pushover'" class="space-y-1.5">
                <Label for="nf-po-url">{{ t('settingsNotifications.customApiUrlLabel') }}</Label>
                <Input
                  id="nf-po-url"
                  v-model="form.url"
                  class="text-base sm:text-sm"
                  placeholder="https://api.pushover.net/1/messages.json"
                />
              </div>
              <div v-if="form.channel_type === 'telegram'" class="space-y-1.5">
                <Label for="nf-tg-url">{{ t('settingsNotifications.customTelegramUrlLabel') }}</Label>
                <Input
                  id="nf-tg-url"
                  v-model="form.url"
                  class="text-base sm:text-sm"
                  placeholder="https://api.telegram.org"
                />
              </div>
              <label class="flex min-h-10 cursor-pointer items-start gap-2.5 text-sm sm:min-h-8">
                <input
                  v-model="form.allow_insecure_tls"
                  type="checkbox"
                  class="mt-0.5 size-4 shrink-0 rounded border-input"
                />
                <span class="min-w-0">
                  <span class="block font-medium">{{ t('settingsNotifications.allowSelfSignedTls') }}</span>
                  <span class="block text-xs text-muted-foreground">
                    {{ t('settingsNotifications.allowSelfSignedTlsHint') }}
                  </span>
                </span>
              </label>
            </div>
          </div>
        </form>

        <!-- Pinned Footer -->
        <div
          class="flex flex-wrap items-center justify-between gap-2 border-t bg-muted/20 px-4 py-3 sm:px-6"
        >
          <Button
            type="button"
            variant="outline"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="testing || saving"
            @click="testFormChannel"
          >
            <Send class="size-3.5" />
            {{ testing ? t('settingsNotifications.sending') : t('settingsNotifications.sendTest') }}
          </Button>
          <div class="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="saving"
              @click="showForm = false"
            >
              {{ t('common.cancel') }}
            </Button>
            <Button
              type="submit"
              form="notification-channel-form"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="saving || testing"
            >
              {{ saving ? t('common.saving') : editingId ? t('common.saveChanges') : t('settingsNotifications.addChannel') }}
            </Button>
          </div>
        </div>
      </div>
    </div>

    <!-- Delete Confirmation Modal -->
    <div
      v-if="deleteTarget"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
      role="dialog"
      aria-modal="true"
      :aria-label="t('settingsNotifications.deleteModalAria')"
    >
      <div
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
      >
        <div class="flex items-start gap-3 border-b px-4 py-3.5 sm:px-5">
          <ShieldAlert class="mt-0.5 size-5 shrink-0 text-destructive" />
          <div class="min-w-0">
            <h2 class="text-base font-semibold">{{ t('settingsNotifications.removeTitle') }}</h2>
            <p class="mt-0.5 text-xs text-muted-foreground">
              {{ t('settingsNotifications.removeSubtitle') }}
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
            {{ t('settingsNotifications.removeConfirmPrefix') }}
            <span class="font-semibold break-words">"{{ deleteTarget.name }}"</span>{{ t('settingsNotifications.removeConfirmSuffix') }}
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
            @click="confirmDeleteChannel"
          >
            {{ deleting ? t('settingsNotifications.removing') : t('settingsNotifications.removeChannel') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>
