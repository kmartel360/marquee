<script setup lang="ts">
import {
  ChevronDown,
  CircleCheck,
  Info,
  KeyRound,
  Lock,
  Play,
  Plus,
  ShieldAlert,
  Tv,
  X,
} from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const authStore = useAuthStore()

interface AuthSettingsPayload {
  local_login_enabled: boolean
  trusted_proxies_configured: boolean
  oidc: {
    enabled: boolean
    issuer_url: string
    client_id: string
    scopes: string
    button_label: string
    group_claim: string
    group_role_map: Record<string, string>
    default_role: string
    auto_provision: boolean
    allow_insecure_tls: boolean
    has_client_secret: boolean
  }
  plex: {
    enabled: boolean
    client_identifier: string
    server_machine_id: string | null
    allow_shared_users: boolean
    default_role: string
    auto_provision: boolean
    api_base_url: string
  }
  jellyfin: {
    enabled: boolean
    server_type: 'jellyfin' | 'emby'
    server_url: string
    default_role: string
    auto_provision: boolean
    allow_insecure_tls: boolean
  }
  forward_auth: {
    enabled: boolean
    preset: 'authelia' | 'authentik' | 'pangolin' | 'tailscale' | 'cloudflare' | 'custom'
    user_header: string
    email_header: string
    groups_header: string
    group_delimiter: string
    group_role_map: Record<string, string>
    default_role: string
    auto_provision: boolean
    cf_team_domain: string
    cf_audience_tag: string
    cf_verify_jwt: boolean
  }
}

const settings = ref<AuthSettingsPayload | null>(null)
const savedEnabled = ref({
  oidc: false,
  plex: false,
  jellyfin: false,
  forward_auth: false,
})

const oidcSecretInput = ref('')
const clearOidcSecret = ref(false)
const availableRoles = ref<string[]>(['Admin', 'Moderator', 'User', 'Viewer'])
const showOidcAdvanced = ref(false)
const showJellyfinAdvanced = ref(false)
const newOidcGroup = ref('')
const newOidcRole = ref('User')
const newFaGroup = ref('')
const newFaRole = ref('User')
const statusMessage = ref<string | null>(null)

function addGroupRoleMapping(provider: 'oidc' | 'forward_auth') {
  if (!settings.value) return
  const groupInput = provider === 'oidc' ? newOidcGroup : newFaGroup
  const roleInput = provider === 'oidc' ? newOidcRole : newFaRole
  const group = groupInput.value.trim()
  if (!group) return
  const map = settings.value[provider].group_role_map ?? {}
  settings.value[provider].group_role_map = { ...map, [group]: roleInput.value || 'User' }
  groupInput.value = ''
}

function updateGroupRoleMapping(provider: 'oidc' | 'forward_auth', group: string, role: string) {
  if (!settings.value) return
  settings.value[provider].group_role_map = {
    ...(settings.value[provider].group_role_map ?? {}),
    [group]: role,
  }
}

function removeGroupRoleMapping(provider: 'oidc' | 'forward_auth', group: string) {
  if (!settings.value) return
  const next = { ...(settings.value[provider].group_role_map ?? {}) }
  delete next[group]
  settings.value[provider].group_role_map = next
}
const error = ref<string | null>(null)
const discoveryResult = ref<string | null>(null)
const jellyfinResult = ref<string | null>(null)

async function load() {
  error.value = null
  try {
    const [data, rolesRes] = await Promise.all([
      apiFetch<AuthSettingsPayload>('/api/v1/settings/auth'),
      apiFetch<{ roles: { name: string }[] }>('/api/v1/iam/roles').catch(() => null),
    ])
    settings.value = data
    if (rolesRes?.roles?.length) {
      availableRoles.value = rolesRes.roles.map((r) => r.name)
    }
    savedEnabled.value = {
      oidc: data.oidc.enabled,
      plex: data.plex.enabled,
      jellyfin: data.jellyfin.enabled,
      forward_auth: data.forward_auth.enabled,
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load auth settings'
  }
}

onMounted(load)

function flash(msg: string) {
  statusMessage.value = msg
  error.value = null
  setTimeout(() => {
    if (statusMessage.value === msg) statusMessage.value = null
  }, 4000)
}

async function toggleLocal(next: boolean) {
  if (!settings.value) return
  settings.value.local_login_enabled = next
  try {
    await apiFetch('/api/v1/settings/auth/local', {
      method: 'PUT',
      body: JSON.stringify({ enabled: next }),
    })
    flash(next ? 'Local password login enabled' : 'Local password login disabled')
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update local auth'
    await load()
  }
}

async function saveOidc() {
  if (!settings.value) return
  try {
    await apiFetch('/api/v1/settings/auth/oidc', {
      method: 'PUT',
      body: JSON.stringify({
        ...settings.value.oidc,
        client_secret: clearOidcSecret.value ? '' : oidcSecretInput.value || null,
      }),
    })
    oidcSecretInput.value = ''
    clearOidcSecret.value = false
    flash('OIDC settings saved')
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save OIDC settings'
  }
}

async function testOidcDiscovery() {
  if (!settings.value) return
  discoveryResult.value = null
  error.value = null
  try {
    const doc = await apiFetch<{ issuer: string; authorization_endpoint: string }>(
      '/api/v1/auth/oidc/test',
      {
        method: 'POST',
        body: JSON.stringify({
          issuer_url: settings.value.oidc.issuer_url,
          allow_insecure_tls: settings.value.oidc.allow_insecure_tls,
        }),
      },
    )
    discoveryResult.value = `Connected to ${doc.issuer} (${doc.authorization_endpoint})`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'OIDC discovery test failed'
  }
}

async function savePlex() {
  if (!settings.value) return
  try {
    await apiFetch('/api/v1/settings/auth/plex', {
      method: 'PUT',
      body: JSON.stringify(settings.value.plex),
    })
    flash('Plex settings saved')
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save Plex settings'
  }
}

async function saveJellyfin() {
  if (!settings.value) return
  try {
    await apiFetch('/api/v1/settings/auth/jellyfin', {
      method: 'PUT',
      body: JSON.stringify(settings.value.jellyfin),
    })
    flash('Jellyfin/Emby settings saved')
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save Jellyfin settings'
  }
}

async function testJellyfin() {
  if (!settings.value) return
  jellyfinResult.value = null
  error.value = null
  try {
    const info = await apiFetch<{ ServerName?: string; Version?: string }>(
      '/api/v1/auth/jellyfin/test',
      {
        method: 'POST',
        body: JSON.stringify({
          server_url: settings.value.jellyfin.server_url,
          allow_insecure_tls: settings.value.jellyfin.allow_insecure_tls,
        }),
      },
    )
    jellyfinResult.value = `Connected to ${info.ServerName ?? 'Server'} (v${info.Version ?? '?'})`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Media server test failed'
  }
}

async function saveForwardAuth() {
  if (!settings.value) return
  try {
    await apiFetch('/api/v1/settings/auth/forward-auth', {
      method: 'PUT',
      body: JSON.stringify(settings.value.forward_auth),
    })
    flash('Forward-Auth settings saved')
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save Forward-Auth'
  }
}
</script>

<template>
  <div v-if="settings" class="space-y-4">
    <div
      v-if="statusMessage"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4 shrink-0" />
      {{ statusMessage }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- Account Linking Info Banner -->
    <div class="flex items-start gap-2.5 rounded-lg border bg-card/60 p-3 text-xs text-muted-foreground">
      <Info class="mt-0.5 size-4 shrink-0 text-foreground/70" />
      <p>
        <strong class="font-medium text-foreground">Automatic account linking:</strong>
        Signing in with Plex, OIDC (when the IdP asserts <code class="rounded bg-muted px-1 py-0.5">email_verified</code>),
        or Forward-Auth using an email that matches an existing Marquee account automatically links to that account instead of creating a duplicate.
      </p>
    </div>

    <!-- Local Auth -->
    <Card>
      <CardHeader class="flex-row items-center justify-between gap-4 space-y-0">
        <div class="space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <Lock class="size-4 text-muted-foreground" />
            Local Password Login
            <Badge
              :variant="settings.local_login_enabled ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="settings.local_login_enabled ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
            >
              {{ settings.local_login_enabled ? 'Enabled' : 'Disabled' }}
            </Badge>
          </CardTitle>
          <CardDescription>
            Built-in username or email + password login. Cannot be disabled until at least one external provider is enabled.
          </CardDescription>
        </div>

        <label class="inline-flex shrink-0 cursor-pointer items-center gap-2 text-sm">
          <input
            :checked="settings.local_login_enabled"
            type="checkbox"
            aria-label="Enable local password login"
            class="size-4 rounded accent-primary cursor-pointer"
            @change="toggleLocal(($event.target as HTMLInputElement).checked)"
          />
        </label>
      </CardHeader>
    </Card>

    <!-- OIDC -->
    <Card>
      <CardHeader class="flex-row items-center justify-between gap-4 space-y-0">
        <div class="space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <KeyRound class="size-4 text-muted-foreground" />
            OpenID Connect (OIDC / PKCE)
            <Badge
              :variant="savedEnabled.oidc ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="savedEnabled.oidc ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
            >
              {{ savedEnabled.oidc ? 'Enabled' : 'Disabled' }}
            </Badge>
          </CardTitle>
          <CardDescription>
            Authentik, Authelia, Pocket ID, Keycloak, Zitadel, Google, or Entra ID.
          </CardDescription>
        </div>

        <label class="inline-flex shrink-0 cursor-pointer items-center gap-2 text-sm">
          <input
            v-model="settings.oidc.enabled"
            type="checkbox"
            aria-label="Enable OIDC login"
            class="size-4 rounded accent-primary cursor-pointer"
          />
        </label>
      </CardHeader>

      <CardContent v-if="settings.oidc.enabled" class="space-y-4 border-t pt-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Issuer URL</Label>
            <Input v-model="settings.oidc.issuer_url" placeholder="https://auth.example.com/application/o/marquee/" />
          </div>
          <div class="space-y-1.5">
            <Label>Button Label</Label>
            <Input v-model="settings.oidc.button_label" placeholder="Sign in with Authentik" />
          </div>
          <div class="space-y-1.5">
            <Label>Client ID</Label>
            <Input v-model="settings.oidc.client_id" />
          </div>
          <div class="space-y-1.5">
            <Label>
              Client Secret
              <Badge v-if="settings.oidc.has_client_secret" variant="secondary" class="ml-1 text-[10px]">
                Saved (Encrypted)
              </Badge>
            </Label>
            <div class="flex items-center gap-2">
              <Input
                v-model="oidcSecretInput"
                type="password"
                class="text-base sm:text-sm"
                :placeholder="
                  clearOidcSecret
                    ? 'Will be cleared on save (public PKCE client)'
                    : 'Leave blank to keep existing secret'
                "
                @input="clearOidcSecret = false"
              />
              <Button
                v-if="settings.oidc.has_client_secret && !clearOidcSecret"
                type="button"
                size="sm"
                variant="outline"
                class="shrink-0"
                @click="clearOidcSecret = true; oidcSecretInput = ''"
              >
                Clear
              </Button>
            </div>
          </div>
          <div class="space-y-1.5">
            <Label>Default Role</Label>
            <select
              v-model="settings.oidc.default_role"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
            </select>
          </div>
          <div class="flex items-end pb-1">
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="settings.oidc.auto_provision" type="checkbox" class="size-4 rounded" />
              Auto-provision new users on first login
            </label>
          </div>
        </div>

        <!-- Collapsible Advanced -->
        <div>
          <button
            type="button"
            class="inline-flex items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer"
            @click="showOidcAdvanced = !showOidcAdvanced"
          >
            <ChevronDown
              class="size-3.5 transition-transform"
              :class="{ 'rotate-180': showOidcAdvanced }"
            />
            Advanced OIDC options
          </button>
          <div v-if="showOidcAdvanced" class="mt-3 grid gap-4 rounded-md border bg-background/50 p-3 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Scopes</Label>
              <Input v-model="settings.oidc.scopes" />
            </div>
            <div class="space-y-1.5">
              <Label>Group Claim</Label>
              <Input v-model="settings.oidc.group_claim" placeholder="groups" />
            </div>
            <div class="space-y-2 border-t pt-3 sm:col-span-2">
              <div>
                <Label class="text-xs">Group → Role Mapping</Label>
                <p class="text-[11px] text-muted-foreground">
                  Map OIDC group claim values to Marquee roles (case-insensitive). Unmatched users fall back to the Default Role.
                </p>
              </div>
              <div
                v-if="Object.keys(settings.oidc.group_role_map || {}).length > 0"
                class="space-y-1.5"
              >
                <div
                  v-for="(roleName, groupName) in settings.oidc.group_role_map"
                  :key="groupName"
                  class="flex flex-wrap items-center gap-2 rounded-md border bg-background px-2.5 py-1.5 text-xs"
                >
                  <code class="min-w-0 flex-1 break-all font-mono">{{ groupName }}</code>
                  <select
                    :value="roleName"
                    aria-label="Mapped Marquee role"
                    class="h-9 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                    @change="updateGroupRoleMapping('oidc', String(groupName), ($event.target as HTMLSelectElement).value)"
                  >
                    <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                  </select>
                  <Button
                    type="button"
                    size="icon"
                    variant="ghost"
                    class="size-8 sm:size-7 shrink-0"
                    :aria-label="`Remove OIDC group mapping ${groupName}`"
                    @click="removeGroupRoleMapping('oidc', String(groupName))"
                  >
                    <X class="size-3.5 text-destructive" />
                  </Button>
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-2">
                <Input
                  v-model="newOidcGroup"
                  placeholder="Group name (e.g. marquee-admins)"
                  class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
                  @keyup.enter.prevent="addGroupRoleMapping('oidc')"
                />
                <select
                  v-model="newOidcRole"
                  aria-label="Role for new OIDC group mapping"
                  class="h-10 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                >
                  <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                </select>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-8 shrink-0"
                  :disabled="!newOidcGroup.trim()"
                  @click="addGroupRoleMapping('oidc')"
                >
                  <Plus class="size-3.5" />
                  Add
                </Button>
              </div>
            </div>
            <label class="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:col-span-2">
              <input v-model="settings.oidc.allow_insecure_tls" type="checkbox" class="size-4 rounded" />
              Allow self-signed / insecure TLS certificates for this provider
            </label>
          </div>
        </div>

        <div
          v-if="discoveryResult"
          class="rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-300"
        >
          {{ discoveryResult }}
        </div>

        <div class="flex flex-wrap gap-2">
          <Button size="sm" @click="saveOidc">Save OIDC</Button>
          <Button size="sm" variant="outline" @click="testOidcDiscovery">Test Discovery</Button>
        </div>
      </CardContent>

      <CardContent
        v-else-if="savedEnabled.oidc"
        class="flex items-center justify-between gap-3 border-t pt-4 text-xs text-muted-foreground"
      >
        <span>OIDC login will be disabled once saved.</span>
        <div class="flex gap-2">
          <Button size="sm" variant="ghost" @click="settings.oidc.enabled = true">Cancel</Button>
          <Button size="sm" variant="destructive" @click="saveOidc">Disable OIDC</Button>
        </div>
      </CardContent>
    </Card>

    <!-- Plex -->
    <Card>
      <CardHeader class="flex-row items-center justify-between gap-4 space-y-0">
        <div class="space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <Play class="size-4 text-muted-foreground" />
            Plex Login (PIN OAuth)
            <Badge
              :variant="savedEnabled.plex ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="savedEnabled.plex ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
            >
              {{ savedEnabled.plex ? 'Enabled' : 'Disabled' }}
            </Badge>
          </CardTitle>
          <CardDescription>
            Authenticate with plex.tv and optionally restrict access to your Plex Media Server.
          </CardDescription>
        </div>

        <label class="inline-flex shrink-0 cursor-pointer items-center gap-2 text-sm">
          <input
            v-model="settings.plex.enabled"
            type="checkbox"
            aria-label="Enable Plex login"
            class="size-4 rounded accent-primary cursor-pointer"
          />
        </label>
      </CardHeader>

      <CardContent v-if="settings.plex.enabled" class="space-y-4 border-t pt-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>PMS Machine Identifier <span class="text-muted-foreground">(optional)</span></Label>
            <Input v-model="settings.plex.server_machine_id" placeholder="Restrict to server owner/shared users" />
          </div>
          <div class="space-y-1.5">
            <Label>Default Role for Shared Users</Label>
            <select
              v-model="settings.plex.default_role"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
            </select>
          </div>
        </div>

        <div
          v-if="!(settings.plex.server_machine_id ?? '').trim()"
          class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-300"
        >
          <strong>Warning:</strong> Leaving <em>PMS Machine Identifier</em> blank disables server ownership and
          shared-user checks — <strong>any</strong> Plex.tv account will be able to sign in regardless of the
          "Allow shared Plex server users" toggle.
        </div>

        <div class="flex flex-wrap gap-x-6 gap-y-2">
          <label
            class="flex items-center gap-2 text-sm"
            :class="(settings.plex.server_machine_id ?? '').trim() ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'"
          >
            <input
              v-model="settings.plex.allow_shared_users"
              type="checkbox"
              class="size-4 rounded"
              :disabled="!(settings.plex.server_machine_id ?? '').trim()"
            />
            Allow shared Plex server users
          </label>
          <label class="flex cursor-pointer items-center gap-2 text-sm">
            <input v-model="settings.plex.auto_provision" type="checkbox" class="size-4 rounded" />
            Auto-provision new users on first login
          </label>
        </div>

        <Button size="sm" @click="savePlex">Save Plex</Button>
      </CardContent>

      <CardContent
        v-else-if="savedEnabled.plex"
        class="flex items-center justify-between gap-3 border-t pt-4 text-xs text-muted-foreground"
      >
        <span>Plex login will be disabled once saved.</span>
        <div class="flex gap-2">
          <Button size="sm" variant="ghost" @click="settings.plex.enabled = true">Cancel</Button>
          <Button size="sm" variant="destructive" @click="savePlex">Disable Plex</Button>
        </div>
      </CardContent>
    </Card>

    <!-- Jellyfin / Emby -->
    <Card>
      <CardHeader class="flex-row items-center justify-between gap-4 space-y-0">
        <div class="space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <Tv class="size-4 text-muted-foreground" />
            Jellyfin / Emby Login
            <Badge
              :variant="savedEnabled.jellyfin ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="savedEnabled.jellyfin ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
            >
              {{ savedEnabled.jellyfin ? 'Enabled' : 'Disabled' }}
            </Badge>
          </CardTitle>
          <CardDescription>
            Authenticate directly against your Jellyfin or Emby server.
          </CardDescription>
        </div>

        <label class="inline-flex shrink-0 cursor-pointer items-center gap-2 text-sm">
          <input
            v-model="settings.jellyfin.enabled"
            type="checkbox"
            aria-label="Enable Jellyfin or Emby login"
            class="size-4 rounded accent-primary cursor-pointer"
          />
        </label>
      </CardHeader>

      <CardContent v-if="settings.jellyfin.enabled" class="space-y-4 border-t pt-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Server Type</Label>
            <select
              v-model="settings.jellyfin.server_type"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option value="jellyfin">Jellyfin</option>
              <option value="emby">Emby</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label>Server URL</Label>
            <Input v-model="settings.jellyfin.server_url" placeholder="http://jellyfin:8096" />
          </div>
          <div class="space-y-1.5">
            <Label>Default Role (Non-Admin Users)</Label>
            <select
              v-model="settings.jellyfin.default_role"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
            </select>
            <p class="text-[11px] text-muted-foreground">
              Note: Jellyfin / Emby server administrators are automatically assigned the Marquee <strong>Admin</strong> role.
            </p>
          </div>
          <div class="flex items-end pb-1">
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="settings.jellyfin.auto_provision" type="checkbox" class="size-4 rounded" />
              Auto-provision new users on first login
            </label>
          </div>
        </div>

        <div>
          <button
            type="button"
            class="inline-flex items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer"
            @click="showJellyfinAdvanced = !showJellyfinAdvanced"
          >
            <ChevronDown
              class="size-3.5 transition-transform"
              :class="{ 'rotate-180': showJellyfinAdvanced }"
            />
            Advanced options
          </button>
          <div v-if="showJellyfinAdvanced" class="mt-3 rounded-md border bg-background/50 p-3">
            <label class="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground">
              <input v-model="settings.jellyfin.allow_insecure_tls" type="checkbox" class="size-4 rounded" />
              Allow self-signed / insecure TLS certificates
            </label>
          </div>
        </div>

        <div
          v-if="jellyfinResult"
          class="rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-300"
        >
          {{ jellyfinResult }}
        </div>

        <div class="flex gap-2">
          <Button size="sm" @click="saveJellyfin">Save Jellyfin/Emby</Button>
          <Button size="sm" variant="outline" @click="testJellyfin">Test Connection</Button>
        </div>
      </CardContent>

      <CardContent
        v-else-if="savedEnabled.jellyfin"
        class="flex items-center justify-between gap-3 border-t pt-4 text-xs text-muted-foreground"
      >
        <span>Jellyfin/Emby login will be disabled once saved.</span>
        <div class="flex gap-2">
          <Button size="sm" variant="ghost" @click="settings.jellyfin.enabled = true">Cancel</Button>
          <Button size="sm" variant="destructive" @click="saveJellyfin">Disable Jellyfin/Emby</Button>
        </div>
      </CardContent>
    </Card>

    <!-- Forward-Auth -->
    <Card>
      <CardHeader class="flex-row items-center justify-between gap-4 space-y-0">
        <div class="space-y-1">
          <CardTitle class="flex items-center gap-2 text-base">
            <ShieldAlert class="size-4 text-muted-foreground" />
            Trusted Header / Forward-Auth
            <Badge
              :variant="savedEnabled.forward_auth ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="savedEnabled.forward_auth ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
            >
              {{ savedEnabled.forward_auth ? 'Enabled' : 'Disabled' }}
            </Badge>
            <Badge
              v-if="!settings.trusted_proxies_configured"
              variant="outline"
              class="border-amber-500/40 text-[10px] text-amber-300"
            >
              Requires TRUSTED_PROXIES
            </Badge>
          </CardTitle>
          <CardDescription>
            Authelia, Authentik, Pangolin, Tailscale Serve, or Cloudflare Access (with JWKS verification).
          </CardDescription>
        </div>

        <label
          class="inline-flex shrink-0 items-center gap-2 text-sm"
          :class="settings.trusted_proxies_configured ? 'cursor-pointer' : 'cursor-not-allowed opacity-50'"
          :title="settings.trusted_proxies_configured ? '' : 'Configure TRUSTED_PROXIES in Settings → General first'"
        >
          <input
            v-model="settings.forward_auth.enabled"
            type="checkbox"
            aria-label="Enable Trusted Header / Forward-Auth"
            class="size-4 rounded accent-primary"
            :disabled="!settings.trusted_proxies_configured"
          />
        </label>
      </CardHeader>

      <CardContent v-if="settings.forward_auth.enabled" class="space-y-4 border-t pt-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Proxy / Identity Preset</Label>
            <select
              v-model="settings.forward_auth.preset"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option value="authelia">Authelia (Remote-User / Remote-Groups)</option>
              <option value="authentik">Authentik (X-authentik-*)</option>
              <option value="pangolin">Pangolin (Remote-User / Remote-Groups)</option>
              <option value="tailscale">Tailscale Serve (Tailscale-User-Login)</option>
              <option value="cloudflare">Cloudflare Access (JWKS Verified)</option>
              <option value="custom">Custom Headers</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label>Default Role</Label>
            <select
              v-model="settings.forward_auth.default_role"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
            </select>
          </div>
        </div>

        <div v-if="settings.forward_auth.preset === 'cloudflare'" class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Cloudflare Team Domain</Label>
            <Input v-model="settings.forward_auth.cf_team_domain" placeholder="https://myteam.cloudflareaccess.com" />
          </div>
          <div class="space-y-1.5">
            <Label>Application Audience (AUD) Tag</Label>
            <Input v-model="settings.forward_auth.cf_audience_tag" />
          </div>
          <div class="space-y-2 sm:col-span-2">
            <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
              <input v-model="settings.forward_auth.cf_verify_jwt" type="checkbox" class="size-4 rounded accent-primary" />
              <span>Verify <code class="font-mono text-xs">Cf-Access-Jwt-Assertion</code> signature against Cloudflare JWKS (recommended)</span>
            </label>
            <div
              v-if="!settings.forward_auth.cf_verify_jwt"
              class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-300"
            >
              Warning: Disabling JWKS verification trusts the raw Cloudflare email header from <code>TRUSTED_PROXIES</code> without cryptographic signature validation. Only disable if your proxy already verifies Cloudflare Access JWTs.
            </div>
          </div>
        </div>

        <div v-if="settings.forward_auth.preset === 'custom'" class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>User Header</Label>
            <Input v-model="settings.forward_auth.user_header" placeholder="Remote-User" />
          </div>
          <div class="space-y-1.5">
            <Label>Email Header</Label>
            <Input v-model="settings.forward_auth.email_header" placeholder="Remote-Email" />
          </div>
          <div class="space-y-1.5">
            <Label>Groups Header</Label>
            <Input v-model="settings.forward_auth.groups_header" placeholder="Remote-Groups" />
          </div>
          <div class="space-y-1.5">
            <Label>Group Delimiter</Label>
            <Input v-model="settings.forward_auth.group_delimiter" placeholder="," />
          </div>
        </div>

        <div class="space-y-2 rounded-md border bg-background/50 p-3">
          <div>
            <Label class="text-xs">Group → Role Mapping</Label>
            <p class="text-[11px] text-muted-foreground">
              Map incoming groups header values to Marquee roles (case-insensitive). Unmatched users fall back to the Default Role.
            </p>
          </div>
          <div
            v-if="Object.keys(settings.forward_auth.group_role_map || {}).length > 0"
            class="space-y-1.5"
          >
            <div
              v-for="(roleName, groupName) in settings.forward_auth.group_role_map"
              :key="groupName"
              class="flex flex-wrap items-center gap-2 rounded-md border bg-background px-2.5 py-1.5 text-xs"
            >
              <code class="min-w-0 flex-1 break-all font-mono">{{ groupName }}</code>
              <select
                :value="roleName"
                aria-label="Mapped Marquee role"
                class="h-9 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                @change="updateGroupRoleMapping('forward_auth', String(groupName), ($event.target as HTMLSelectElement).value)"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                class="size-8 sm:size-7 shrink-0"
                :aria-label="`Remove Forward-Auth group mapping ${groupName}`"
                @click="removeGroupRoleMapping('forward_auth', String(groupName))"
              >
                <X class="size-3.5 text-destructive" />
              </Button>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <Input
              v-model="newFaGroup"
              placeholder="Group name (e.g. admins)"
              class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
              @keyup.enter.prevent="addGroupRoleMapping('forward_auth')"
            />
            <select
              v-model="newFaRole"
              aria-label="Role for new Forward-Auth group mapping"
              class="h-10 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            >
              <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
            </select>
            <Button
              type="button"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8 shrink-0"
              :disabled="!newFaGroup.trim()"
              @click="addGroupRoleMapping('forward_auth')"
            >
              <Plus class="size-3.5" />
              Add
            </Button>
          </div>
        </div>

        <label class="flex cursor-pointer items-center gap-2 text-sm">
          <input v-model="settings.forward_auth.auto_provision" type="checkbox" class="size-4 rounded" />
          Auto-provision new users on first login
        </label>

        <Button size="sm" @click="saveForwardAuth">Save Forward-Auth</Button>
      </CardContent>

      <CardContent
        v-else-if="savedEnabled.forward_auth"
        class="flex items-center justify-between gap-3 border-t pt-4 text-xs text-muted-foreground"
      >
        <span>Forward-Auth will be disabled once saved.</span>
        <div class="flex gap-2">
          <Button size="sm" variant="ghost" @click="settings.forward_auth.enabled = true">Cancel</Button>
          <Button size="sm" variant="destructive" @click="saveForwardAuth">Disable Forward-Auth</Button>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
