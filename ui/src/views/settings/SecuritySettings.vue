<script setup lang="ts">
import { Copy, Key, LogOut, Shield, Trash2 } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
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
const createdRawKey = ref<string | null>(null)
const error = ref<string | null>(null)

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
  try {
    const res = await apiFetch<{ key: ApiKeyItem; raw_key: string }>('/api/v1/security/api-keys', {
      method: 'POST',
      body: JSON.stringify({ name: newKeyName.value.trim(), scopes: null }),
    })
    createdRawKey.value = res.raw_key
    newKeyName.value = ''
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

        <form class="flex gap-2" @submit.prevent="createKey">
          <Input v-model="newKeyName" placeholder="Key name (e.g. Homepage Widget)" required />
          <Button type="submit" size="sm">Create Key</Button>
        </form>

        <div class="divide-y text-sm">
          <div v-for="k in apiKeys" :key="k.id" class="flex items-center justify-between gap-3 py-2.5">
            <div class="min-w-0">
              <div class="font-medium truncate">{{ k.name }}</div>
              <div class="font-mono text-xs text-muted-foreground break-all">
                {{ k.key_prefix }}•••••••• · Created {{ new Date(k.created_at).toLocaleDateString() }}
                · {{ k.last_used_at ? `Last used ${new Date(k.last_used_at).toLocaleDateString()}` : 'Never used' }}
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
