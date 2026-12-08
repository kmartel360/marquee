<script setup lang="ts">
import {
  Check,
  Copy,
  FileText,
  Key,
  LogOut,
  RefreshCw,
  Search,
  Shield,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { formatDate, formatDateTime } from '@/lib/format'
import { useAuthStore } from '@/stores/auth'

const { t, locale } = useI18n()

type SecurityTabId = 'api_keys' | 'sessions' | 'audit'
type AuditCategory = '' | 'auth.' | 'iam.' | 'security.' | 'settings.'

interface SessionItem {
  id: string
  ip_address: string | null
  user_agent: string | null
  created_at: string
  expires_at: string
  is_current: boolean
}

interface ApiKeyItem {
  id: string
  name: string
  key_prefix: string
  scopes: string[] | null
  last_used_at: string | null
  created_at: string
}

interface AuditItem {
  id: string
  user_id: string | null
  username: string | null
  event_type: string
  provider: string | null
  ip_address: string | null
  user_agent: string | null
  details: Record<string, unknown> | null
  created_at: string
}

const auditCategories = computed<{ id: AuditCategory; label: string }[]>(() => [
  { id: '', label: t('settingsSecurity.auditCategories.all') },
  { id: 'auth.', label: t('settingsSecurity.auditCategories.auth') },
  { id: 'iam.', label: t('settingsSecurity.auditCategories.iam') },
  { id: 'security.', label: t('settingsSecurity.auditCategories.security') },
  { id: 'settings.', label: t('settingsSecurity.auditCategories.settings') },
])

const apiKeyPresets = computed(() => [
  {
    id: 'bazarr',
    label: t('settingsSecurity.presets.bazarr'),
    defaultName: 'Bazarr',
    scopes: ['library.view'],
  },
  {
    id: 'homepage',
    label: t('settingsSecurity.presets.homepage'),
    defaultName: 'Homepage Widget',
    scopes: ['library.view', 'queue.view', 'calendar.view'],
  },
  {
    id: 'recyclarr',
    label: t('settingsSecurity.presets.recyclarr'),
    defaultName: 'Recyclarr',
    scopes: ['library.view', 'system.settings'],
  },
  {
    id: 'seerr',
    label: t('settingsSecurity.presets.seerr'),
    defaultName: 'Seerr',
    scopes: ['library.view', 'library.manage', 'queue.manage'],
  },
])

const auth = useAuthStore()
const route = useRoute()
const router = useRouter()

const activeTab = ref<SecurityTabId>('api_keys')
const loading = ref(true)
const loadedOnce = ref(false)
const refreshingAudit = ref(false)
const sessions = ref<SessionItem[]>([])
const apiKeys = ref<ApiKeyItem[]>([])
const auditLogs = ref<AuditItem[]>([])
const auditError = ref<string | null>(null)
const auditCategory = ref<AuditCategory>('')
const auditSearch = ref('')

const newKeyName = ref('')
const keyScopeMode = ref<'full' | 'restricted'>('full')
const selectedScopes = ref<string[]>([])
const creatingKey = ref(false)
const createdRawKey = ref<string | null>(null)
const copiedRawKey = ref(false)
const confirmDeleteKeyId = ref<string | null>(null)
const confirmLogoutAll = ref(false)
const error = ref<string | null>(null)

const tabs = computed<PageTabItem<SecurityTabId>[]>(() => [
  { id: 'api_keys', label: t('settingsSecurity.tabApiKeys'), icon: Key, count: apiKeys.value.length },
  { id: 'sessions', label: t('settingsSecurity.tabSessions'), icon: Shield, count: sessions.value.length },
  {
    id: 'audit',
    label: t('settingsSecurity.tabAudit'),
    icon: FileText,
    count: auditError.value ? undefined : auditLogs.value.length,
  },
])

const availableScopes = computed(() => [...(auth.user?.permissions ?? [])].sort())

const groupedScopes = computed(() => {
  const groups: Record<string, string[]> = {}
  for (const perm of availableScopes.value) {
    const prefix = perm.split('.')[0] || 'other'
    if (!groups[prefix]) groups[prefix] = []
    groups[prefix].push(perm)
  }
  return Object.entries(groups).map(([group, permissions]) => ({ group, permissions }))
})

const filteredAuditLogs = computed(() => {
  const q = auditSearch.value.trim().toLowerCase()
  return auditLogs.value.filter((a) => {
    if (auditCategory.value && !a.event_type.startsWith(auditCategory.value)) {
      return false
    }
    if (!q) return true
    const haystack = [
      a.event_type,
      a.username ?? '',
      a.user_id ?? '',
      a.provider ?? '',
      a.ip_address ?? '',
      a.details ? JSON.stringify(a.details) : '',
    ]
      .join(' ')
      .toLowerCase()
    return haystack.includes(q)
  })
})

function auditBadgeClass(eventType: string): string {
  if (eventType.includes('failed') || eventType.includes('deleted') || eventType.includes('revoked')) {
    return 'border-destructive/40 bg-destructive/10 text-destructive'
  }
  if (eventType.includes('success') || eventType.includes('created')) {
    return 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
  }
  return ''
}

function toggleScope(perm: string) {
  if (selectedScopes.value.includes(perm)) {
    selectedScopes.value = selectedScopes.value.filter((p) => p !== perm)
  } else {
    selectedScopes.value = [...selectedScopes.value, perm]
  }
}

function applyPreset(presetId: string) {
  const normalized = presetId === 'profilarr' ? 'recyclarr' : presetId
  const preset = apiKeyPresets.value.find((p) => p.id === normalized)
  if (!preset) return
  activeTab.value = 'api_keys'
  keyScopeMode.value = 'restricted'
  selectedScopes.value = availableScopes.value.filter((p) =>
    (preset.scopes as readonly string[]).includes(p),
  )
  if (!newKeyName.value.trim()) {
    newKeyName.value = presetId === 'profilarr' ? 'Profilarr' : preset.defaultName
  }
}

async function fetchAuditLogs() {
  auditError.value = null
  const params = new URLSearchParams({ limit: '100' })
  if (auditCategory.value) {
    params.set('event_prefix', auditCategory.value)
  }
  try {
    auditLogs.value = await apiFetch<AuditItem[]>(`/api/v1/security/audit-logs?${params.toString()}`)
  } catch (err) {
    auditError.value =
      err instanceof ApiError && err.status === 403
        ? t('settingsSecurity.auditForbidden')
        : formatApiError(err, t('settingsSecurity.auditLoadFailed'))
    auditLogs.value = []
  }
}

async function refreshAudit() {
  refreshingAudit.value = true
  try {
    await fetchAuditLogs()
  } finally {
    refreshingAudit.value = false
  }
}

async function selectAuditCategory(cat: AuditCategory) {
  auditCategory.value = cat
  await refreshAudit()
}

async function load() {
  loading.value = true
  error.value = null
  try {
    const [s, k] = await Promise.all([
      apiFetch<SessionItem[]>('/api/v1/security/sessions'),
      apiFetch<ApiKeyItem[]>('/api/v1/security/api-keys'),
      fetchAuditLogs(),
    ])
    sessions.value = s
    apiKeys.value = k
    loadedOnce.value = true
  } catch (err) {
    error.value = formatApiError(err, t('settingsSecurity.loadFailed'))
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void load()
  const presetParam = typeof route.query.preset === 'string' ? route.query.preset : null
  if (presetParam) {
    applyPreset(presetParam)
  }
})

async function revokeSession(session: SessionItem) {
  error.value = null
  try {
    await apiFetch(`/api/v1/security/sessions/${session.id}`, { method: 'DELETE' })
    if (session.is_current) {
      auth.user = null
      await router.replace({ name: 'login' })
      return
    }
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSecurity.revokeSessionFailed'))
  }
}

async function logoutAllDevices() {
  error.value = null
  try {
    await apiFetch('/api/v1/security/sessions/revoke-all', { method: 'POST' })
    confirmLogoutAll.value = false
    auth.user = null
    await router.replace({ name: 'login' })
  } catch (err) {
    error.value = formatApiError(err, t('settingsSecurity.logoutAllFailed'))
  }
}

async function createKey() {
  error.value = null
  if (!newKeyName.value.trim()) return
  if (keyScopeMode.value === 'restricted' && selectedScopes.value.length === 0) {
    error.value = t('settingsSecurity.selectScopeError')
    return
  }
  creatingKey.value = true
  try {
    const scopes = keyScopeMode.value === 'restricted' ? [...selectedScopes.value] : null
    const res = await apiFetch<{ key: ApiKeyItem; raw_key: string }>('/api/v1/security/api-keys', {
      method: 'POST',
      body: JSON.stringify({ name: newKeyName.value.trim(), scopes }),
    })
    createdRawKey.value = res.raw_key
    copiedRawKey.value = false
    newKeyName.value = ''
    keyScopeMode.value = 'full'
    selectedScopes.value = []
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSecurity.createKeyFailed'))
  } finally {
    creatingKey.value = false
  }
}

async function deleteKey(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/security/api-keys/${id}`, { method: 'DELETE' })
    confirmDeleteKeyId.value = null
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSecurity.deleteKeyFailed'))
  }
}

async function copyRawKey() {
  if (!createdRawKey.value) return
  const ok = await copyToClipboard(createdRawKey.value)
  if (ok) {
    copiedRawKey.value = true
    setTimeout(() => {
      copiedRawKey.value = false
    }, 2000)
  } else {
    error.value = t('settingsSecurity.copyKeyFailed')
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !loadedOnce"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      {{ t('settingsSecurity.loading') }}
    </div>

    <div
      v-else-if="!loadedOnce && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 shrink-0 sm:h-8" @click="load">
        <RefreshCw class="size-3.5" />
        {{ t('settingsSecurity.retry') }}
      </Button>
    </div>

    <template v-if="loadedOnce">
      <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsSecurity.tabsAria')" />

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <!-- TAB 1: API Keys -->
      <Card v-if="activeTab === 'api_keys'">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2 text-base">
            <Key class="size-4 text-muted-foreground" />
            {{ t('settingsSecurity.apiKeysTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsSecurity.apiKeysDescPrefix') }}
            <code class="font-mono">X-Api-Key</code>
            {{ t('settingsSecurity.apiKeysDescSuffix') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-if="createdRawKey"
            class="flex flex-col gap-3 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-xs sm:flex-row sm:items-center sm:justify-between"
          >
            <div class="min-w-0 flex-1">
              <p class="font-medium text-emerald-700 dark:text-emerald-300">
                {{ t('settingsSecurity.newKeyBannerTitle') }}
              </p>
              <code class="mt-1 block break-all font-mono text-foreground">{{ createdRawKey }}</code>
            </div>
            <div class="flex shrink-0 items-center gap-1.5">
              <Button size="sm" variant="outline" class="h-9 sm:h-8" @click="copyRawKey">
                <Check v-if="copiedRawKey" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
                {{ copiedRawKey ? t('settingsSecurity.copied') : t('settingsSecurity.copy') }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-9 sm:size-8"
                :aria-label="t('settingsSecurity.dismissBannerAria')"
                @click="createdRawKey = null"
              >
                <X class="size-4" />
              </Button>
            </div>
          </div>

          <form class="space-y-3" @submit.prevent="createKey">
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
              <Input
                v-model="newKeyName"
                class="min-w-0 flex-1 text-base sm:text-sm"
                :placeholder="t('settingsSecurity.keyNamePlaceholder')"
                required
              />
              <Button type="submit" size="sm" class="h-10 shrink-0 sm:h-9" :disabled="creatingKey">
                {{ creatingKey ? t('settingsSecurity.creating') : t('settingsSecurity.createKey') }}
              </Button>
            </div>

            <div class="space-y-2 rounded-md border bg-muted/20 p-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap items-center gap-3 text-xs">
                  <label class="flex min-h-10 cursor-pointer items-center gap-1.5 sm:min-h-0">
                    <input v-model="keyScopeMode" type="radio" value="full" class="accent-primary" />
                    <span>{{ t('settingsSecurity.fullAccessRadio') }}</span>
                  </label>
                  <label class="flex min-h-10 cursor-pointer items-center gap-1.5 sm:min-h-0">
                    <input v-model="keyScopeMode" type="radio" value="restricted" class="accent-primary" />
                    <span>{{ t('settingsSecurity.restrictedScopesRadio') }}</span>
                  </label>
                </div>
                <div v-if="availableScopes.length > 0" class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[11px] text-muted-foreground">{{ t('settingsSecurity.presetsLabel') }}</span>
                  <Button
                    v-for="preset in apiKeyPresets"
                    :key="preset.id"
                    type="button"
                    size="sm"
                    variant="outline"
                    class="h-9 text-xs sm:h-7"
                    @click="applyPreset(preset.id)"
                  >
                    {{ preset.label }}
                  </Button>
                </div>
              </div>

              <div v-if="keyScopeMode === 'restricted'" class="space-y-2.5 border-t pt-2.5">
                <p class="text-[11px] text-muted-foreground">
                  {{ t('settingsSecurity.restrictedScopesHint') }}
                </p>
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                  <div v-for="grp in groupedScopes" :key="grp.group" class="space-y-1">
                    <div class="text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
                      {{ grp.group }}
                    </div>
                    <label
                      v-for="perm in grp.permissions"
                      :key="perm"
                      class="flex min-h-9 cursor-pointer items-center gap-2 text-xs sm:min-h-6"
                    >
                      <input
                        type="checkbox"
                        class="shrink-0 accent-primary"
                        :checked="selectedScopes.includes(perm)"
                        @change="toggleScope(perm)"
                      />
                      <span class="break-all font-mono">{{ perm }}</span>
                    </label>
                  </div>
                </div>
              </div>
            </div>
          </form>

          <div v-if="apiKeys.length === 0" class="rounded-md border border-dashed p-6 text-center text-xs text-muted-foreground">
            {{ t('settingsSecurity.emptyKeys') }}
          </div>

          <div v-else class="divide-y text-sm">
            <div v-for="k in apiKeys" :key="k.id" class="flex flex-col gap-2 py-3 sm:flex-row sm:items-start sm:justify-between sm:gap-3">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="truncate font-medium">{{ k.name }}</span>
                  <Badge v-if="!k.scopes" variant="secondary" class="text-[10px]">
                    {{ t('settingsSecurity.fullAccessBadge') }}
                  </Badge>
                </div>
                <div class="break-all font-mono text-xs text-muted-foreground">
                  {{ k.key_prefix }}•••••••• · {{ t('settingsSecurity.createdOn', { date: formatDate(k.created_at, undefined, locale) }) }}
                  · {{ k.last_used_at ? t('settingsSecurity.lastUsedOn', { date: formatDate(k.last_used_at, undefined, locale) }) : t('settingsSecurity.neverUsed') }}
                </div>
                <div v-if="k.scopes && k.scopes.length > 0" class="flex flex-wrap gap-1 pt-0.5">
                  <Badge
                    v-for="scope in k.scopes"
                    :key="scope"
                    variant="outline"
                    class="font-mono text-[10px]"
                  >
                    {{ scope }}
                  </Badge>
                </div>
              </div>

              <div v-if="confirmDeleteKeyId === k.id" class="flex shrink-0 items-center gap-2">
                <span class="text-xs font-medium text-destructive">{{ t('settingsSecurity.revokeKeyPrompt') }}</span>
                <Button size="sm" variant="ghost" class="h-9 sm:h-8" @click="confirmDeleteKeyId = null">
                  {{ t('common.cancel') }}
                </Button>
                <Button size="sm" variant="destructive" class="h-9 sm:h-8" @click="deleteKey(k.id)">
                  {{ t('settingsSecurity.confirm') }}
                </Button>
              </div>
              <Button
                v-else
                size="icon"
                variant="ghost"
                class="size-10 shrink-0 sm:size-8"
                :aria-label="t('settingsSecurity.deleteKeyAria', { name: k.name })"
                @click="confirmDeleteKeyId = k.id"
              >
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 2: Active Sessions -->
      <Card v-else-if="activeTab === 'sessions'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2 text-base">
              <Shield class="size-4 text-muted-foreground" />
              {{ t('settingsSecurity.sessionsTitle') }}
            </CardTitle>
            <CardDescription>{{ t('settingsSecurity.sessionsDesc') }}</CardDescription>
          </div>
          <div v-if="confirmLogoutAll" class="flex flex-wrap items-center gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="confirmLogoutAll = false">
              {{ t('common.cancel') }}
            </Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" @click="logoutAllDevices">
              {{ t('settingsSecurity.confirmLogoutAll') }}
            </Button>
          </div>
          <Button
            v-else
            size="sm"
            variant="destructive"
            class="h-10 shrink-0 sm:h-8"
            :disabled="sessions.length === 0"
            @click="confirmLogoutAll = true"
          >
            <LogOut class="size-3.5" />
            {{ t('settingsSecurity.logoutAllDevices') }}
          </Button>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="divide-y text-sm">
            <div
              v-for="s in sessions"
              :key="s.id"
              class="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
            >
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="break-all font-mono text-xs">{{ s.ip_address || t('settingsSecurity.unknownIp') }}</span>
                  <Badge
                    v-if="s.is_current"
                    variant="secondary"
                    class="bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400"
                  >
                    {{ t('settingsSecurity.currentBadge') }}
                  </Badge>
                </div>
                <p class="truncate text-xs text-muted-foreground">
                  {{ s.user_agent || t('settingsSecurity.unknownBrowser') }} · {{ formatDateTime(s.created_at, undefined, locale) }}
                </p>
              </div>
              <Button
                size="sm"
                variant="outline"
                class="h-10 shrink-0 sm:h-8"
                @click="revokeSession(s)"
              >
                {{ s.is_current ? t('settingsSecurity.revokeSignOut') : t('settingsSecurity.revoke') }}
              </Button>
            </div>
            <p v-if="sessions.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              {{ t('settingsSecurity.emptySessions') }}
            </p>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 3: Audit Log -->
      <Card v-else-if="activeTab === 'audit'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2 text-base">
              <FileText class="size-4 text-muted-foreground" />
              {{ t('settingsSecurity.auditTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('settingsSecurity.auditDesc') }}
            </CardDescription>
          </div>
          <Button
            v-if="!auditError"
            type="button"
            size="sm"
            variant="outline"
            class="h-10 shrink-0 sm:h-8"
            :disabled="refreshingAudit"
            @click="refreshAudit"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingAudit }" />
            {{ t('settingsSecurity.refresh') }}
          </Button>
        </CardHeader>
        <CardContent class="space-y-3 p-4 pt-0 sm:p-6 sm:pt-0">
          <p v-if="auditError" class="text-xs text-muted-foreground">
            {{ auditError }}
          </p>
          <template v-else>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <div class="flex flex-wrap items-center gap-1.5">
                <Button
                  v-for="cat in auditCategories"
                  :key="cat.id"
                  type="button"
                  size="sm"
                  :variant="auditCategory === cat.id ? 'default' : 'outline'"
                  class="h-9 text-xs sm:h-7"
                  @click="selectAuditCategory(cat.id)"
                >
                  {{ cat.label }}
                </Button>
              </div>
              <div class="relative w-full sm:w-60">
                <Search class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <Input
                  v-model="auditSearch"
                  :placeholder="t('settingsSecurity.filterPlaceholder')"
                  class="h-10 pl-8 text-base sm:h-8 sm:text-xs"
                />
              </div>
            </div>

            <p v-if="filteredAuditLogs.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              {{ t('settingsSecurity.emptyAudit') }}
            </p>
            <div v-else class="max-h-[28rem] divide-y overflow-y-auto text-xs">
              <div v-for="a in filteredAuditLogs" :key="a.id" class="space-y-1 py-2.5">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex min-w-0 flex-wrap items-center gap-2">
                    <Badge
                      variant="outline"
                      class="font-mono text-[10px]"
                      :class="auditBadgeClass(a.event_type)"
                    >
                      {{ a.event_type }}
                    </Badge>
                    <span v-if="a.username" class="font-medium text-foreground">
                      {{ a.username }}
                    </span>
                    <span
                      v-else-if="a.user_id"
                      class="font-mono text-[11px] text-muted-foreground"
                      :title="a.user_id"
                    >
                      {{ t('settingsSecurity.userPrefix', { id: a.user_id.slice(0, 8) }) }}
                    </span>
                    <span v-if="a.provider" class="text-muted-foreground">{{ a.provider }}</span>
                    <span v-if="a.ip_address" class="break-all font-mono text-muted-foreground">
                      {{ a.ip_address }}
                    </span>
                  </div>
                  <span class="shrink-0 text-muted-foreground">
                    {{ formatDateTime(a.created_at, undefined, locale) }}
                  </span>
                </div>
                <div v-if="a.details" class="break-all font-mono text-[11px] text-muted-foreground">
                  {{ JSON.stringify(a.details) }}
                </div>
                <div v-if="a.user_agent" class="truncate text-[11px] text-muted-foreground/80" :title="a.user_agent">
                  {{ t('settingsSecurity.uaPrefix', { ua: a.user_agent }) }}
                </div>
              </div>
            </div>
          </template>
        </CardContent>
      </Card>
    </template>
  </div>
</template>
