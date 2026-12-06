<script setup lang="ts">
import { Copy, Key, LogOut, Shield, Trash2 } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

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
  event_type: string
  provider: string | null
  ip_address: string | null
  user_agent: string | null
  details: Record<string, unknown> | null
  created_at: string
}

const auth = useAuthStore()
const router = useRouter()

const sessions = ref<SessionItem[]>([])
const apiKeys = ref<ApiKeyItem[]>([])
const auditLogs = ref<AuditItem[]>([])
const auditError = ref<string | null>(null)
const newKeyName = ref('')
const keyScopeMode = ref<'full' | 'restricted'>('full')
const selectedScopes = ref<string[]>([])
const createdRawKey = ref<string | null>(null)
const error = ref<string | null>(null)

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

function toggleScope(perm: string) {
  if (selectedScopes.value.includes(perm)) {
    selectedScopes.value = selectedScopes.value.filter((p) => p !== perm)
  } else {
    selectedScopes.value = [...selectedScopes.value, perm]
  }
}

function applyReadOnlyPreset() {
  keyScopeMode.value = 'restricted'
  const readOnly = ['library.view', 'queue.view', 'calendar.view']
  selectedScopes.value = availableScopes.value.filter((p) => readOnly.includes(p))
}

async function load() {
  error.value = null
  auditError.value = null
  try {
    const [s, k, a] = await Promise.all([
      apiFetch<SessionItem[]>('/api/v1/security/sessions'),
      apiFetch<ApiKeyItem[]>('/api/v1/security/api-keys'),
      apiFetch<AuditItem[]>('/api/v1/security/audit-logs?limit=50').catch((err) => {
        auditError.value =
          err instanceof ApiError && err.status === 403
            ? 'Viewing the security audit log requires the system.audit permission.'
            : err instanceof ApiError
              ? err.displayMessage()
              : 'Failed to load audit logs.'
        return [] as AuditItem[]
      }),
    ])
    sessions.value = s
    apiKeys.value = k
    auditLogs.value = a
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load security data'
  }
}

onMounted(load)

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
  try {
    const scopes = keyScopeMode.value === 'restricted' ? [...selectedScopes.value] : null
    const res = await apiFetch<{ key: ApiKeyItem; raw_key: string }>('/api/v1/security/api-keys', {
      method: 'POST',
      body: JSON.stringify({ name: newKeyName.value.trim(), scopes }),
    })
    createdRawKey.value = res.raw_key
    newKeyName.value = ''
    keyScopeMode.value = 'full'
    selectedScopes.value = []
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create API key'
  }
}

async function deleteKey(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/security/api-keys/${id}`, { method: 'DELETE' })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete API key'
  }
}

function copyText(text: string) {
  navigator.clipboard?.writeText(text)
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- Active Sessions -->
    <Card>
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex items-center gap-2">
            <Shield class="size-4" />
            Active Sessions
          </CardTitle>
          <CardDescription>Devices currently signed in to your account.</CardDescription>
        </div>
        <Button size="sm" variant="destructive" class="shrink-0" @click="logoutAllDevices">
          <LogOut class="size-3.5" />
          Log Out All Devices
        </Button>
      </CardHeader>
      <CardContent>
        <div class="divide-y text-sm">
          <div
            v-for="s in sessions"
            :key="s.id"
            class="flex items-center justify-between gap-4 py-2.5"
          >
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="font-mono text-xs">{{ s.ip_address || 'unknown IP' }}</span>
                <Badge v-if="s.is_current" variant="success" class="text-[10px]">Current</Badge>
              </div>
              <p class="truncate text-xs text-muted-foreground">
                {{ s.user_agent || 'Unknown browser' }} · {{ new Date(s.created_at).toLocaleString() }}
              </p>
            </div>
            <Button size="sm" variant="outline" class="shrink-0" @click="revokeSession(s)">Revoke</Button>
          </div>
          <p v-if="sessions.length === 0" class="py-4 text-center text-xs text-muted-foreground">
            No active cookie sessions (authenticated via Forward-Auth or API key).
          </p>
        </div>
      </CardContent>
    </Card>

    <!-- API Keys -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Key class="size-4" />
          API Keys
        </CardTitle>
        <CardDescription>
          Send via <code class="font-mono">X-Api-Key</code> header for widgets, scripts, and external integrations.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div
          v-if="createdRawKey"
          class="flex items-center justify-between gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-xs"
        >
          <div class="min-w-0">
            <p class="font-medium text-emerald-300">Copy your new API key now — it will not be shown again:</p>
            <code class="mt-1 block break-all font-mono text-foreground">{{ createdRawKey }}</code>
          </div>
          <Button size="sm" variant="outline" @click="copyText(createdRawKey)">
            <Copy class="size-3.5" />
            Copy
          </Button>
        </div>

        <form class="space-y-3" @submit.prevent="createKey">
          <div class="flex flex-wrap gap-2">
            <Input
              v-model="newKeyName"
              class="min-w-0 flex-1 text-base sm:text-sm"
              placeholder="Key name (e.g. Homepage Widget)"
              required
            />
            <Button type="submit" size="sm" class="shrink-0">Create Key</Button>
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
              <Button
                v-if="availableScopes.length > 0"
                type="button"
                size="sm"
                variant="outline"
                class="h-7 text-xs"
                @click="applyReadOnlyPreset"
              >
                Read-Only Preset
              </Button>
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
                      class="accent-primary shrink-0"
                      :checked="selectedScopes.includes(perm)"
                      @change="toggleScope(perm)"
                    />
                    <span class="font-mono break-all">{{ perm }}</span>
                  </label>
                </div>
              </div>
            </div>
          </div>
        </form>

        <div class="divide-y text-sm">
          <div v-for="k in apiKeys" :key="k.id" class="flex items-start justify-between gap-3 py-2.5">
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="font-medium truncate">{{ k.name }}</span>
                <Badge v-if="!k.scopes" variant="secondary" class="text-[10px]">
                  Full access
                </Badge>
              </div>
              <div class="font-mono text-xs text-muted-foreground break-all">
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
            <Button size="icon" variant="ghost" class="shrink-0" aria-label="Delete API key" @click="deleteKey(k.id)">
              <Trash2 class="size-4 text-destructive" />
            </Button>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Audit Log -->
    <Card>
      <CardHeader>
        <CardTitle>Recent Security Audit Log</CardTitle>
      </CardHeader>
      <CardContent>
        <p v-if="auditError" class="text-xs text-muted-foreground">
          {{ auditError }}
        </p>
        <p v-else-if="auditLogs.length === 0" class="text-xs text-muted-foreground">
          No audit events recorded yet.
        </p>
        <div v-else class="max-h-80 overflow-y-auto divide-y text-xs">
          <div
            v-for="a in auditLogs"
            :key="a.id"
            class="space-y-1 py-2.5"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-2 min-w-0">
                <Badge variant="outline" class="font-mono text-[10px]">{{ a.event_type }}</Badge>
                <span v-if="a.provider" class="text-muted-foreground">{{ a.provider }}</span>
                <span v-if="a.ip_address" class="font-mono text-muted-foreground">{{ a.ip_address }}</span>
                <span v-if="a.user_id" class="font-mono text-[11px] text-muted-foreground" :title="a.user_id">
                  user:{{ a.user_id.slice(0, 8) }}
                </span>
              </div>
              <span class="shrink-0 text-muted-foreground">{{ new Date(a.created_at).toLocaleString() }}</span>
            </div>
            <div v-if="a.details" class="font-mono text-[11px] text-muted-foreground break-all">
              {{ JSON.stringify(a.details) }}
            </div>
            <div v-if="a.user_agent" class="text-[11px] text-muted-foreground/80 truncate" :title="a.user_agent">
              UA: {{ a.user_agent }}
            </div>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
