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
import { useRoute, useRouter } from 'vue-router'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { useAuthStore } from '@/stores/auth'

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

const AUDIT_CATEGORIES: { id: AuditCategory; label: string }[] = [
  { id: '', label: 'All' },
  { id: 'auth.', label: 'Auth' },
  { id: 'iam.', label: 'Users & Roles' },
  { id: 'security.', label: 'Security' },
  { id: 'settings.', label: 'Settings' },
]

const API_KEY_PRESETS = [
  {
    id: 'bazarr',
    label: 'Bazarr',
    defaultName: 'Bazarr',
    scopes: ['library.view'],
  },
  {
    id: 'homepage',
    label: 'Homepage / Homarr',
    defaultName: 'Homepage Widget',
    scopes: ['library.view', 'queue.view', 'calendar.view'],
  },
  {
    id: 'recyclarr',
    label: 'Recyclarr / Profilarr',
    defaultName: 'Recyclarr',
    scopes: ['library.view', 'system.settings'],
  },
  {
    id: 'seerr',
    label: 'Seerr / Requests',
    defaultName: 'Seerr',
    scopes: ['library.view', 'library.manage', 'queue.manage'],
  },
] as const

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
  { id: 'api_keys', label: 'API Keys', icon: Key, count: apiKeys.value.length },
  { id: 'sessions', label: 'Active Sessions', icon: Shield, count: sessions.value.length },
  {
    id: 'audit',
    label: 'Audit Log',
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
  const preset = API_KEY_PRESETS.find((p) => p.id === normalized)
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
        ? 'Viewing the security audit log requires the system.audit permission.'
        : err instanceof ApiError
          ? err.displayMessage()
          : 'Failed to load audit logs.'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load security data'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to revoke session'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to log out all devices'
  }
}

async function createKey() {
  error.value = null
  if (!newKeyName.value.trim()) return
  if (keyScopeMode.value === 'restricted' && selectedScopes.value.length === 0) {
    error.value = 'Select at least one permission scope, or switch to Full access.'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create API key'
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete API key'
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
    error.value = 'Could not copy to clipboard — please select and copy the key manually.'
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
      Loading security &amp; audit data…
    </div>

    <div
      v-else-if="!loadedOnce && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 shrink-0 sm:h-8" @click="load">
        <RefreshCw class="size-3.5" />
        Retry
      </Button>
    </div>

    <template v-if="loadedOnce">
      <PageTabs v-model="activeTab" :tabs="tabs" aria-label="Security and audit sections" />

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
            API Keys
          </CardTitle>
          <CardDescription>
            Send via <code class="font-mono">X-Api-Key</code> header for widgets, scripts, and external integrations.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-if="createdRawKey"
            class="flex flex-col gap-3 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-xs sm:flex-row sm:items-center sm:justify-between"
          >
            <div class="min-w-0 flex-1">
              <p class="font-medium text-emerald-700 dark:text-emerald-300">
                Copy your new API key now — it will not be shown again:
              </p>
              <code class="mt-1 block break-all font-mono text-foreground">{{ createdRawKey }}</code>
            </div>
            <div class="flex shrink-0 items-center gap-1.5">
              <Button size="sm" variant="outline" class="h-9 sm:h-8" @click="copyRawKey">
                <Check v-if="copiedRawKey" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
                {{ copiedRawKey ? 'Copied' : 'Copy' }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-9 sm:size-8"
                aria-label="Dismiss API key banner"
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
                placeholder="Key name (e.g. Homepage Widget)"
                required
              />
              <Button type="submit" size="sm" class="h-10 shrink-0 sm:h-9" :disabled="creatingKey">
                {{ creatingKey ? 'Creating…' : 'Create Key' }}
              </Button>
            </div>

            <div class="space-y-2 rounded-md border bg-muted/20 p-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap items-center gap-3 text-xs">
                  <label class="flex min-h-10 cursor-pointer items-center gap-1.5 sm:min-h-0">
                    <input v-model="keyScopeMode" type="radio" value="full" class="accent-primary" />
                    <span>Full access (all my permissions)</span>
                  </label>
                  <label class="flex min-h-10 cursor-pointer items-center gap-1.5 sm:min-h-0">
                    <input v-model="keyScopeMode" type="radio" value="restricted" class="accent-primary" />
                    <span>Restricted scopes</span>
                  </label>
                </div>
                <div v-if="availableScopes.length > 0" class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[11px] text-muted-foreground">Presets:</span>
                  <Button
                    v-for="preset in API_KEY_PRESETS"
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
                  Select the specific permissions this API key is allowed to exercise.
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
            No API keys created yet. Use a preset above to generate a scoped key for Bazarr, Seerr, Recyclarr, or Homepage.
          </div>

          <div v-else class="divide-y text-sm">
            <div v-for="k in apiKeys" :key="k.id" class="flex flex-col gap-2 py-3 sm:flex-row sm:items-start sm:justify-between sm:gap-3">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="truncate font-medium">{{ k.name }}</span>
                  <Badge v-if="!k.scopes" variant="secondary" class="text-[10px]">
                    Full access
                  </Badge>
                </div>
                <div class="break-all font-mono text-xs text-muted-foreground">
                  {{ k.key_prefix }}•••••••• · Created {{ new Date(k.created_at).toLocaleDateString() }}
                  · {{ k.last_used_at ? `Last used ${new Date(k.last_used_at).toLocaleDateString()}` : 'Never used' }}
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
                <span class="text-xs font-medium text-destructive">Revoke key?</span>
                <Button size="sm" variant="ghost" class="h-9 sm:h-8" @click="confirmDeleteKeyId = null">
                  Cancel
                </Button>
                <Button size="sm" variant="destructive" class="h-9 sm:h-8" @click="deleteKey(k.id)">
                  Confirm
                </Button>
              </div>
              <Button
                v-else
                size="icon"
                variant="ghost"
                class="size-10 shrink-0 sm:size-8"
                :aria-label="`Delete API key ${k.name}`"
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
              Active Sessions
            </CardTitle>
            <CardDescription>Devices currently signed in to your account.</CardDescription>
          </div>
          <div v-if="confirmLogoutAll" class="flex flex-wrap items-center gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="confirmLogoutAll = false">
              Cancel
            </Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" @click="logoutAllDevices">
              Confirm Log Out All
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
            Log Out All Devices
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
                  <span class="break-all font-mono text-xs">{{ s.ip_address || 'unknown IP' }}</span>
                  <Badge
                    v-if="s.is_current"
                    variant="secondary"
                    class="bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400"
                  >
                    Current
                  </Badge>
                </div>
                <p class="truncate text-xs text-muted-foreground">
                  {{ s.user_agent || 'Unknown browser' }} · {{ new Date(s.created_at).toLocaleString() }}
                </p>
              </div>
              <Button
                size="sm"
                variant="outline"
                class="h-10 shrink-0 sm:h-8"
                @click="revokeSession(s)"
              >
                {{ s.is_current ? 'Revoke (Sign Out)' : 'Revoke' }}
              </Button>
            </div>
            <p v-if="sessions.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              No active cookie sessions (authenticated via Forward-Auth or API key).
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
              Security Audit Log
            </CardTitle>
            <CardDescription>
              Recent authentication, IAM, API key, and configuration events.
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
            Refresh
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
                  v-for="cat in AUDIT_CATEGORIES"
                  :key="cat.label"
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
                  placeholder="Filter events, users, IPs…"
                  class="h-10 pl-8 text-base sm:h-8 sm:text-xs"
                />
              </div>
            </div>

            <p v-if="filteredAuditLogs.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              No matching audit events found.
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
                      user:{{ a.user_id.slice(0, 8) }}
                    </span>
                    <span v-if="a.provider" class="text-muted-foreground">{{ a.provider }}</span>
                    <span v-if="a.ip_address" class="break-all font-mono text-muted-foreground">
                      {{ a.ip_address }}
                    </span>
                  </div>
                  <span class="shrink-0 text-muted-foreground">
                    {{ new Date(a.created_at).toLocaleString() }}
                  </span>
                </div>
                <div v-if="a.details" class="break-all font-mono text-[11px] text-muted-foreground">
                  {{ JSON.stringify(a.details) }}
                </div>
                <div v-if="a.user_agent" class="truncate text-[11px] text-muted-foreground/80" :title="a.user_agent">
                  UA: {{ a.user_agent }}
                </div>
              </div>
            </div>
          </template>
        </CardContent>
      </Card>
    </template>
  </div>
</template>
