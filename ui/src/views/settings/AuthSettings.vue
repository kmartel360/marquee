<script setup lang="ts">
import {
  Check,
  ChevronDown,
  CircleCheck,
  Copy,
  Eye,
  EyeOff,
  Info,
  KeyRound,
  Lock,
  Play,
  Plus,
  RefreshCw,
  ShieldAlert,
  Tv,
  Undo2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { useAuthStore } from '@/stores/auth'

const authStore = useAuthStore()

type AuthTabId = 'local' | 'oidc' | 'plex' | 'jellyfin' | 'forward_auth'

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

const activeTab = ref<AuthTabId>('local')
const loading = ref(true)
const settings = ref<AuthSettingsPayload | null>(null)
const savedSnapshot = ref<{
  local_login_enabled: boolean
  oidc: string
  plex: string
  jellyfin: string
  forward_auth: string
} | null>(null)
const savedEnabled = ref({
  oidc: false,
  plex: false,
  jellyfin: false,
  forward_auth: false,
})

const pendingLocalDisable = ref(false)
const savingLocal = ref(false)
const savingOidc = ref(false)
const testingOidc = ref(false)
const savingPlex = ref(false)
const savingJellyfin = ref(false)
const testingJellyfin = ref(false)
const savingForwardAuth = ref(false)

const oidcSecretInput = ref('')
const showOidcSecret = ref(false)
const clearOidcSecret = ref(false)
const copiedCallback = ref(false)

const availableRoles = ref<string[]>(['Admin', 'Moderator', 'User', 'Viewer'])
const showOidcAdvanced = ref(false)
const showJellyfinAdvanced = ref(false)
const newOidcGroup = ref('')
const newOidcRole = ref('User')
const newFaGroup = ref('')
const newFaRole = ref('User')
const statusMessage = ref<string | null>(null)
const error = ref<string | null>(null)
const discoveryResult = ref<string | null>(null)
const jellyfinResult = ref<string | null>(null)

const oidcCallbackUrl = computed(() => {
  const origin = typeof window !== 'undefined' ? window.location.origin : ''
  return `${origin}${getBasePath()}/api/v1/auth/oidc/callback`
})

const tabs = computed<PageTabItem<AuthTabId>[]>(() => [
  {
    id: 'local',
    label: 'Local & General',
    icon: Lock,
    count: settings.value?.local_login_enabled ? 'On' : undefined,
  },
  {
    id: 'oidc',
    label: 'OIDC',
    icon: KeyRound,
    count: savedEnabled.value.oidc ? 'On' : undefined,
  },
  {
    id: 'plex',
    label: 'Plex',
    icon: Play,
    count: savedEnabled.value.plex ? 'On' : undefined,
  },
  {
    id: 'jellyfin',
    label: 'Jellyfin / Emby',
    icon: Tv,
    count: savedEnabled.value.jellyfin ? 'On' : undefined,
  },
  {
    id: 'forward_auth',
    label: 'Forward-Auth',
    icon: ShieldAlert,
    count: savedEnabled.value.forward_auth ? 'On' : undefined,
  },
])

const anyExternalProviderSaved = computed(
  () =>
    savedEnabled.value.oidc ||
    savedEnabled.value.plex ||
    savedEnabled.value.jellyfin ||
    savedEnabled.value.forward_auth,
)

const oidcDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return (
    JSON.stringify(settings.value.oidc) !== savedSnapshot.value.oidc ||
    oidcSecretInput.value.trim().length > 0 ||
    clearOidcSecret.value
  )
})

const plexDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.plex) !== savedSnapshot.value.plex
})

const jellyfinDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.jellyfin) !== savedSnapshot.value.jellyfin
})

const forwardAuthDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.forward_auth) !== savedSnapshot.value.forward_auth
})

const plexMissingMachineId = computed(
  () => Boolean(settings.value?.plex.enabled) && !(settings.value?.plex.server_machine_id ?? '').trim(),
)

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

async function copyOidcCallback() {
  const ok = await copyToClipboard(oidcCallbackUrl.value)
  if (ok) {
    copiedCallback.value = true
    setTimeout(() => {
      copiedCallback.value = false
    }, 2000)
  } else {
    error.value = 'Could not copy to clipboard — please select and copy the URL manually.'
  }
}

async function load() {
  loading.value = true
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
    savedSnapshot.value = {
      local_login_enabled: data.local_login_enabled,
      oidc: JSON.stringify(data.oidc),
      plex: JSON.stringify(data.plex),
      jellyfin: JSON.stringify(data.jellyfin),
      forward_auth: JSON.stringify(data.forward_auth),
    }
    pendingLocalDisable.value = false
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load auth settings'
  } finally {
    loading.value = false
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

function onLocalCheckboxChange(next: boolean) {
  if (!settings.value) return
  if (!next) {
    // Require explicit confirmation before disabling local password login.
    pendingLocalDisable.value = true
    return
  }
  pendingLocalDisable.value = false
  void toggleLocal(true)
}

async function toggleLocal(next: boolean) {
  if (!settings.value) return
  savingLocal.value = true
  error.value = null
  settings.value.local_login_enabled = next
  try {
    await apiFetch('/api/v1/settings/auth/local', {
      method: 'PUT',
      body: JSON.stringify({ enabled: next }),
    })
    pendingLocalDisable.value = false
    if (savedSnapshot.value) {
      savedSnapshot.value.local_login_enabled = next
    }
    flash(next ? 'Local password login enabled' : 'Local password login disabled')
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update local auth'
    await load()
  } finally {
    savingLocal.value = false
  }
}

async function saveOidc() {
  if (!settings.value) return
  savingOidc.value = true
  error.value = null
  try {
    const trimmedSecret = oidcSecretInput.value.trim()
    await apiFetch('/api/v1/settings/auth/oidc', {
      method: 'PUT',
      body: JSON.stringify({
        ...settings.value.oidc,
        client_secret: clearOidcSecret.value ? '' : trimmedSecret || null,
      }),
    })
    oidcSecretInput.value = ''
    clearOidcSecret.value = false
    showOidcSecret.value = false
    flash('OIDC settings saved')
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save OIDC settings'
  } finally {
    savingOidc.value = false
  }
}

async function testOidcDiscovery() {
  if (!settings.value) return
  testingOidc.value = true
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
  } finally {
    testingOidc.value = false
  }
}

async function savePlex() {
  if (!settings.value) return
  savingPlex.value = true
  error.value = null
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
  } finally {
    savingPlex.value = false
  }
}

async function saveJellyfin() {
  if (!settings.value) return
  savingJellyfin.value = true
  error.value = null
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
  } finally {
    savingJellyfin.value = false
  }
}

async function testJellyfin() {
  if (!settings.value) return
  testingJellyfin.value = true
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
  } finally {
    testingJellyfin.value = false
  }
}

async function saveForwardAuth() {
  if (!settings.value) return
  savingForwardAuth.value = true
  error.value = null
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
  } finally {
    savingForwardAuth.value = false
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !settings"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      Loading authentication settings…
    </div>

    <div
      v-else-if="!settings && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0" @click="load">
        <RefreshCw class="size-3.5" />
        Retry
      </Button>
    </div>

    <template v-if="settings">
      <PageTabs v-model="activeTab" :tabs="tabs" aria-label="Authentication providers" />

      <div
        v-if="statusMessage"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-700 dark:text-emerald-300"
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

      <!-- TAB 1: Local & General -->
      <div v-if="activeTab === 'local'" class="space-y-4">
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex flex-wrap items-center gap-2 text-base">
                <Lock class="size-4 shrink-0 text-muted-foreground" />
                Local Password Login
                <Badge
                  :variant="settings.local_login_enabled ? 'secondary' : 'outline'"
                  class="text-[10px]"
                  :class="
                    settings.local_login_enabled
                      ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                      : 'text-muted-foreground'
                  "
                >
                  {{ settings.local_login_enabled ? 'Enabled' : 'Disabled' }}
                </Badge>
              </CardTitle>
              <CardDescription>
                Built-in username or email + password login. Cannot be disabled until at least one external provider is enabled.
              </CardDescription>
            </div>

            <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
              <input
                :checked="settings.local_login_enabled && !pendingLocalDisable"
                type="checkbox"
                aria-label="Enable local password login"
                class="size-4 cursor-pointer rounded accent-primary"
                :disabled="savingLocal"
                @change="onLocalCheckboxChange(($event.target as HTMLInputElement).checked)"
              />
              <span class="text-xs text-muted-foreground sm:hidden">Enabled</span>
            </label>
          </CardHeader>

          <CardContent
            v-if="pendingLocalDisable"
            class="flex flex-col gap-3 border-t p-4 text-xs sm:flex-row sm:items-center sm:justify-between sm:p-6"
          >
            <div class="space-y-1 text-muted-foreground">
              <p class="font-medium text-foreground">Confirm disabling local password login?</p>
              <p v-if="!anyExternalProviderSaved" class="text-amber-800 dark:text-amber-300">
                Enable and save at least one external provider (OIDC, Plex, Jellyfin/Emby, or Forward-Auth) first so you are not locked out.
              </p>
              <p v-else>
                Existing users will only be able to sign in through your enabled external provider(s). You can always recover with
                <code class="rounded bg-muted px-1 py-0.5 font-mono text-foreground">marquee reset-auth</code>.
              </p>
            </div>
            <div class="flex flex-wrap gap-2 shrink-0">
              <Button
                size="sm"
                variant="ghost"
                class="h-10 sm:h-8"
                :disabled="savingLocal"
                @click="pendingLocalDisable = false"
              >
                Cancel
              </Button>
              <Button
                size="sm"
                variant="destructive"
                class="h-10 sm:h-8"
                :disabled="savingLocal || !anyExternalProviderSaved"
                @click="toggleLocal(false)"
              >
                {{ savingLocal ? 'Disabling…' : 'Disable Local Login' }}
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- Account Linking Security Policy Banner -->
        <div class="flex items-start gap-2.5 rounded-lg border bg-card/60 p-4 text-xs text-muted-foreground">
          <Info class="mt-0.5 size-4 shrink-0 text-foreground/70" />
          <div class="space-y-1">
            <p>
              <strong class="font-medium text-foreground">Account linking policy:</strong>
              Signing in with OIDC (when the IdP asserts <code class="rounded bg-muted px-1 py-0.5">email_verified</code>)
              or Forward-Auth using an email that matches an existing non-Admin Marquee account automatically links to that account.
            </p>
            <p>
              For security, <strong class="font-medium text-foreground">Admin accounts are never auto-linked by email</strong>,
              and Plex accounts link strictly by their Plex account ID.
            </p>
          </div>
        </div>

        <!-- External Providers Overview -->
        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="text-base">External Sign-In Providers</CardTitle>
            <CardDescription>
              Quick status overview of external authentication methods. Select a provider to configure it.
            </CardDescription>
          </CardHeader>
          <CardContent class="grid grid-cols-1 gap-3 p-4 pt-0 sm:grid-cols-2 sm:p-6 sm:pt-0">
            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'oidc'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <KeyRound class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">OpenID Connect (OIDC)</div>
                  <div class="truncate text-xs text-muted-foreground">Authentik, Authelia, Pocket ID, Keycloak</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.oidc ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.oidc ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.oidc ? 'Enabled' : 'Disabled' }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'plex'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <Play class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">Plex (PIN OAuth)</div>
                  <div class="truncate text-xs text-muted-foreground">Plex.tv with PMS ownership checks</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.plex ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.plex ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.plex ? 'Enabled' : 'Disabled' }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'jellyfin'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <Tv class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">Jellyfin / Emby</div>
                  <div class="truncate text-xs text-muted-foreground">Direct media server authentication</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.jellyfin ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.jellyfin ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.jellyfin ? 'Enabled' : 'Disabled' }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'forward_auth'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <ShieldAlert class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">Forward-Auth</div>
                  <div class="truncate text-xs text-muted-foreground">Reverse proxy headers &amp; Cloudflare Access</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.forward_auth ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.forward_auth ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.forward_auth ? 'Enabled' : 'Disabled' }}
              </Badge>
            </button>
          </CardContent>
        </Card>
      </div>

      <!-- TAB 2: OIDC -->
      <Card v-else-if="activeTab === 'oidc'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <KeyRound class="size-4 shrink-0 text-muted-foreground" />
              OpenID Connect (OIDC / PKCE)
              <Badge
                :variant="savedEnabled.oidc ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.oidc ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.oidc ? 'Enabled' : 'Disabled' }}
              </Badge>
              <Badge v-if="oidcDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                Unsaved changes
              </Badge>
            </CardTitle>
            <CardDescription>
              Authentik, Authelia, Pocket ID, Keycloak, Zitadel, Google, or Entra ID.
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.oidc.enabled"
              type="checkbox"
              aria-label="Enable OIDC login"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">Enabled</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.oidc.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <!-- Redirect / Callback URI helper -->
          <div class="rounded-md border bg-muted/40 p-3">
            <div class="mb-1 text-xs font-medium text-foreground">Redirect / Callback URI</div>
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0 flex-1">
                <code class="block break-all font-mono text-xs text-muted-foreground">{{ oidcCallbackUrl }}</code>
              </div>
              <Button
                type="button"
                size="sm"
                variant="outline"
                class="h-9 sm:h-7 shrink-0"
                @click="copyOidcCallback"
              >
                <Check v-if="copiedCallback" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
                {{ copiedCallback ? 'Copied' : 'Copy' }}
              </Button>
            </div>
          </div>

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="oidc-issuer">Issuer URL</Label>
              <Input
                id="oidc-issuer"
                v-model="settings.oidc.issuer_url"
                class="text-base sm:text-sm"
                placeholder="https://auth.example.com/application/o/marquee/"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-button-label">Button Label</Label>
              <Input
                id="oidc-button-label"
                v-model="settings.oidc.button_label"
                class="text-base sm:text-sm"
                placeholder="Sign in with Authentik"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-client-id">Client ID</Label>
              <Input
                id="oidc-client-id"
                v-model="settings.oidc.client_id"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-client-secret">
                Client Secret
                <Badge v-if="settings.oidc.has_client_secret && !clearOidcSecret" variant="secondary" class="ml-1 text-[10px]">
                  Saved (Encrypted)
                </Badge>
                <Badge v-else-if="clearOidcSecret" variant="outline" class="ml-1 border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                  Will clear on save
                </Badge>
              </Label>
              <div class="flex items-center gap-2">
                <div class="relative min-w-0 flex-1">
                  <Input
                    id="oidc-client-secret"
                    v-model="oidcSecretInput"
                    :type="showOidcSecret ? 'text' : 'password'"
                    class="pr-10 text-base sm:text-sm"
                    :placeholder="
                      clearOidcSecret
                        ? 'Will be cleared on save (public PKCE client)'
                        : 'Leave blank to keep existing secret'
                    "
                    @input="clearOidcSecret = false"
                  />
                  <button
                    type="button"
                    class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                    :aria-label="showOidcSecret ? 'Hide client secret' : 'Show client secret'"
                    @click="showOidcSecret = !showOidcSecret"
                  >
                    <EyeOff v-if="showOidcSecret" class="size-4" />
                    <Eye v-else class="size-4" />
                  </button>
                </div>
                <Button
                  v-if="settings.oidc.has_client_secret && !clearOidcSecret"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-9 shrink-0"
                  @click="clearOidcSecret = true; oidcSecretInput = ''"
                >
                  Clear
                </Button>
                <Button
                  v-else-if="clearOidcSecret"
                  type="button"
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-9 shrink-0"
                  @click="clearOidcSecret = false"
                >
                  <Undo2 class="size-3.5" />
                  Undo
                </Button>
              </div>
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-default-role">Default Role</Label>
              <select
                id="oidc-default-role"
                v-model="settings.oidc.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
            <div class="flex items-end pb-1">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.oidc.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
                Auto-provision new users on first login
              </label>
            </div>
          </div>

          <!-- Collapsible Advanced -->
          <div>
            <button
              type="button"
              class="inline-flex min-h-10 items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer sm:min-h-0"
              @click="showOidcAdvanced = !showOidcAdvanced"
            >
              <ChevronDown
                class="size-3.5 transition-transform"
                :class="{ 'rotate-180': showOidcAdvanced }"
              />
              Advanced OIDC options
            </button>
            <div v-if="showOidcAdvanced" class="mt-3 grid grid-cols-1 gap-4 rounded-md border bg-background/50 p-3 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="oidc-scopes">Scopes</Label>
                <Input id="oidc-scopes" v-model="settings.oidc.scopes" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5">
                <Label for="oidc-group-claim">Group Claim</Label>
                <Input
                  id="oidc-group-claim"
                  v-model="settings.oidc.group_claim"
                  class="text-base sm:text-sm"
                  placeholder="groups"
                />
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
                      class="h-10 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                      @change="updateGroupRoleMapping('oidc', String(groupName), ($event.target as HTMLSelectElement).value)"
                    >
                      <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                    </select>
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      class="size-10 sm:size-7 shrink-0"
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
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:col-span-2 sm:min-h-0">
                <input v-model="settings.oidc.allow_insecure_tls" type="checkbox" class="size-4 rounded accent-primary" />
                Allow self-signed / insecure TLS certificates for this provider
              </label>
            </div>
          </div>

          <div
            v-if="discoveryResult"
            class="break-all rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-700 dark:text-emerald-300"
          >
            {{ discoveryResult }}
          </div>

          <div class="flex flex-wrap gap-2">
            <Button size="sm" class="h-10 sm:h-8" :disabled="savingOidc" @click="saveOidc">
              {{ savingOidc ? 'Saving…' : 'Save OIDC' }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingOidc || !settings.oidc.issuer_url.trim()"
              @click="testOidcDiscovery"
            >
              {{ testingOidc ? 'Testing…' : 'Test Discovery' }}
            </Button>
          </div>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.oidc"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>OIDC login will be disabled once saved.</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.oidc.enabled = true">Cancel</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingOidc" @click="saveOidc">
              {{ savingOidc ? 'Disabling…' : 'Disable OIDC' }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 3: Plex -->
      <Card v-else-if="activeTab === 'plex'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Play class="size-4 shrink-0 text-muted-foreground" />
              Plex Login (PIN OAuth)
              <Badge
                :variant="savedEnabled.plex ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.plex ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.plex ? 'Enabled' : 'Disabled' }}
              </Badge>
              <Badge v-if="plexDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                Unsaved changes
              </Badge>
            </CardTitle>
            <CardDescription>
              Authenticate with plex.tv and restrict access to owners and shared users of your Plex Media Server.
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.plex.enabled"
              type="checkbox"
              aria-label="Enable Plex login"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">Enabled</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.plex.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="plex-machine-id">
                PMS Machine Identifier <span class="text-destructive">*</span>
              </Label>
              <Input
                id="plex-machine-id"
                v-model="settings.plex.server_machine_id"
                class="text-base sm:text-sm"
                placeholder="Required to restrict access to your server"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="plex-default-role">Default Role for Shared Users</Label>
              <select
                id="plex-default-role"
                v-model="settings.plex.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
          </div>

          <div
            v-if="plexMissingMachineId"
            class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300"
          >
            <strong>Required:</strong> Enter your <em>PMS Machine Identifier</em> before enabling Plex login so only
            your server's owner and (optionally) shared users can sign in. You can find it in Plex Web under
            <strong>Settings → General</strong> or in any server URL (<code class="font-mono">machineIdentifier</code>).
          </div>

          <div class="flex flex-wrap gap-x-6 gap-y-2">
            <label
              class="flex min-h-10 items-center gap-2 text-sm sm:min-h-0"
              :class="!plexMissingMachineId ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'"
            >
              <input
                v-model="settings.plex.allow_shared_users"
                type="checkbox"
                class="size-4 rounded accent-primary"
                :disabled="plexMissingMachineId"
              />
              Allow shared Plex server users
            </label>
            <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
              <input v-model="settings.plex.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
              Auto-provision new users on first login
            </label>
          </div>

          <Button size="sm" class="h-10 sm:h-8" :disabled="savingPlex || plexMissingMachineId" @click="savePlex">
            {{ savingPlex ? 'Saving…' : 'Save Plex' }}
          </Button>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.plex"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>Plex login will be disabled once saved.</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.plex.enabled = true">Cancel</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingPlex" @click="savePlex">
              {{ savingPlex ? 'Disabling…' : 'Disable Plex' }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 4: Jellyfin / Emby -->
      <Card v-else-if="activeTab === 'jellyfin'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Tv class="size-4 shrink-0 text-muted-foreground" />
              Jellyfin / Emby Login
              <Badge
                :variant="savedEnabled.jellyfin ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.jellyfin ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.jellyfin ? 'Enabled' : 'Disabled' }}
              </Badge>
              <Badge v-if="jellyfinDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                Unsaved changes
              </Badge>
            </CardTitle>
            <CardDescription>
              Authenticate directly against your Jellyfin or Emby server.
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.jellyfin.enabled"
              type="checkbox"
              aria-label="Enable Jellyfin or Emby login"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">Enabled</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.jellyfin.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="jf-server-type">Server Type</Label>
              <select
                id="jf-server-type"
                v-model="settings.jellyfin.server_type"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option value="jellyfin">Jellyfin</option>
                <option value="emby">Emby</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label for="jf-server-url">Server URL</Label>
              <Input
                id="jf-server-url"
                v-model="settings.jellyfin.server_url"
                class="text-base sm:text-sm"
                placeholder="http://jellyfin:8096"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="jf-default-role">Default Role (Non-Admin Users)</Label>
              <select
                id="jf-default-role"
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
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.jellyfin.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
                Auto-provision new users on first login
              </label>
            </div>
          </div>

          <div>
            <button
              type="button"
              class="inline-flex min-h-10 items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer sm:min-h-0"
              @click="showJellyfinAdvanced = !showJellyfinAdvanced"
            >
              <ChevronDown
                class="size-3.5 transition-transform"
                :class="{ 'rotate-180': showJellyfinAdvanced }"
              />
              Advanced options
            </button>
            <div v-if="showJellyfinAdvanced" class="mt-3 rounded-md border bg-background/50 p-3">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:min-h-0">
                <input v-model="settings.jellyfin.allow_insecure_tls" type="checkbox" class="size-4 rounded accent-primary" />
                Allow self-signed / insecure TLS certificates
              </label>
            </div>
          </div>

          <div
            v-if="jellyfinResult"
            class="rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-700 dark:text-emerald-300"
          >
            {{ jellyfinResult }}
          </div>

          <div class="flex flex-wrap gap-2">
            <Button size="sm" class="h-10 sm:h-8" :disabled="savingJellyfin" @click="saveJellyfin">
              {{ savingJellyfin ? 'Saving…' : 'Save Jellyfin/Emby' }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingJellyfin || !settings.jellyfin.server_url.trim()"
              @click="testJellyfin"
            >
              {{ testingJellyfin ? 'Testing…' : 'Test Connection' }}
            </Button>
          </div>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.jellyfin"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>Jellyfin/Emby login will be disabled once saved.</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.jellyfin.enabled = true">Cancel</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingJellyfin" @click="saveJellyfin">
              {{ savingJellyfin ? 'Disabling…' : 'Disable Jellyfin/Emby' }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 5: Forward-Auth -->
      <Card v-else-if="activeTab === 'forward_auth'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <ShieldAlert class="size-4 shrink-0 text-muted-foreground" />
              Trusted Header / Forward-Auth
              <Badge
                :variant="savedEnabled.forward_auth ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.forward_auth ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.forward_auth ? 'Enabled' : 'Disabled' }}
              </Badge>
              <Badge
                v-if="!settings.trusted_proxies_configured"
                variant="outline"
                class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300"
              >
                Requires TRUSTED_PROXIES
              </Badge>
              <Badge v-if="forwardAuthDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                Unsaved changes
              </Badge>
            </CardTitle>
            <CardDescription>
              Authelia, Authentik, Pangolin, Tailscale Serve, or Cloudflare Access (with JWKS verification).
            </CardDescription>
          </div>

          <label
            class="inline-flex min-h-10 shrink-0 items-center gap-2 text-sm sm:min-h-0"
            :class="settings.trusted_proxies_configured ? 'cursor-pointer' : 'cursor-not-allowed opacity-50'"
          >
            <input
              v-model="settings.forward_auth.enabled"
              type="checkbox"
              aria-label="Enable Trusted Header / Forward-Auth"
              class="size-4 rounded accent-primary"
              :disabled="!settings.trusted_proxies_configured"
            />
            <span class="text-xs text-muted-foreground sm:hidden">Enabled</span>
          </label>
        </CardHeader>

        <CardContent
          v-if="!settings.trusted_proxies_configured && !settings.forward_auth.enabled"
          class="border-t p-4 sm:p-6"
        >
          <div class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300">
            <strong>Action required:</strong> Configure <code class="font-mono">TRUSTED_PROXIES</code> in
            <strong>Settings → General</strong> (with your reverse proxy's IP or CIDR) before enabling Forward-Auth.
            Wildcard ranges like <code class="font-mono">0.0.0.0/0</code> are rejected for security.
          </div>
        </CardContent>

        <CardContent v-if="settings.forward_auth.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-preset">Proxy / Identity Preset</Label>
              <select
                id="fa-preset"
                v-model="settings.forward_auth.preset"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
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
              <Label for="fa-default-role">Default Role</Label>
              <select
                id="fa-default-role"
                v-model="settings.forward_auth.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
          </div>

          <div v-if="settings.forward_auth.preset === 'cloudflare'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-cf-domain">Cloudflare Team Domain</Label>
              <Input
                id="fa-cf-domain"
                v-model="settings.forward_auth.cf_team_domain"
                class="text-base sm:text-sm"
                placeholder="https://myteam.cloudflareaccess.com"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-cf-aud">Application Audience (AUD) Tag</Label>
              <Input
                id="fa-cf-aud"
                v-model="settings.forward_auth.cf_audience_tag"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-2 sm:col-span-2">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.forward_auth.cf_verify_jwt" type="checkbox" class="size-4 rounded accent-primary" />
                <span>Verify <code class="font-mono text-xs">Cf-Access-Jwt-Assertion</code> signature against Cloudflare JWKS (recommended)</span>
              </label>
              <div
                v-if="!settings.forward_auth.cf_verify_jwt"
                class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-800 dark:text-amber-300"
              >
                Warning: Disabling JWKS verification trusts the raw Cloudflare email header from <code>TRUSTED_PROXIES</code> without cryptographic signature validation. Only disable if your proxy already verifies Cloudflare Access JWTs.
              </div>
            </div>
          </div>

          <div v-if="settings.forward_auth.preset === 'custom'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-user-header">User Header</Label>
              <Input
                id="fa-user-header"
                v-model="settings.forward_auth.user_header"
                class="text-base sm:text-sm"
                placeholder="Remote-User"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-email-header">Email Header</Label>
              <Input
                id="fa-email-header"
                v-model="settings.forward_auth.email_header"
                class="text-base sm:text-sm"
                placeholder="Remote-Email"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-groups-header">Groups Header</Label>
              <Input
                id="fa-groups-header"
                v-model="settings.forward_auth.groups_header"
                class="text-base sm:text-sm"
                placeholder="Remote-Groups"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-group-delim">Group Delimiter</Label>
              <Input
                id="fa-group-delim"
                v-model="settings.forward_auth.group_delimiter"
                class="text-base sm:text-sm"
                placeholder=","
              />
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
                  class="h-10 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  @change="updateGroupRoleMapping('forward_auth', String(groupName), ($event.target as HTMLSelectElement).value)"
                >
                  <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                </select>
                <Button
                  type="button"
                  size="icon"
                  variant="ghost"
                  class="size-10 sm:size-7 shrink-0"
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

          <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input v-model="settings.forward_auth.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
            Auto-provision new users on first login
          </label>

          <Button size="sm" class="h-10 sm:h-8" :disabled="savingForwardAuth" @click="saveForwardAuth">
            {{ savingForwardAuth ? 'Saving…' : 'Save Forward-Auth' }}
          </Button>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.forward_auth"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>Forward-Auth will be disabled once saved.</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.forward_auth.enabled = true">Cancel</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingForwardAuth" @click="saveForwardAuth">
              {{ savingForwardAuth ? 'Disabling…' : 'Disable Forward-Auth' }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </template>
  </div>
</template>
