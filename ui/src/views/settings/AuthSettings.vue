<script setup lang="ts">
import { CircleCheck, KeyRound, ShieldAlert, Tv } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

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
const oidcSecretInput = ref('')
const statusMessage = ref<string | null>(null)
const error = ref<string | null>(null)
const discoveryResult = ref<string | null>(null)
const jellyfinResult = ref<string | null>(null)

async function load() {
  error.value = null
  try {
    settings.value = await apiFetch<AuthSettingsPayload>('/api/v1/settings/auth')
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

async function saveLocal() {
  if (!settings.value) return
  try {
    await apiFetch('/api/v1/settings/auth/local', {
      method: 'PUT',
      body: JSON.stringify({ enabled: settings.value.local_login_enabled }),
    })
    flash('Local auth settings saved')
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
        client_secret: oidcSecretInput.value || null,
      }),
    })
    oidcSecretInput.value = ''
    flash('OIDC settings saved')
    await load()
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
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save Forward-Auth'
  }
}
</script>

<template>
  <div v-if="settings" class="space-y-6">
    <div
      v-if="statusMessage"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4" />
      {{ statusMessage }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- Local Auth -->
    <Card>
      <CardHeader>
        <CardTitle>Local Password Login</CardTitle>
        <CardDescription>
          Built-in Argon2id username/password login. Cannot be disabled until an external provider is enabled.
        </CardDescription>
      </CardHeader>
      <CardContent class="flex items-center justify-between">
        <label class="flex items-center gap-2 text-sm">
          <input v-model="settings.local_login_enabled" type="checkbox" class="size-4 rounded" />
          Enable local username &amp; password login
        </label>
        <Button size="sm" @click="saveLocal">Save</Button>
      </CardContent>
    </Card>

    <!-- OIDC -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <KeyRound class="size-4" />
          OpenID Connect (OIDC / PKCE)
        </CardTitle>
        <CardDescription>
          Works with Authentik, Authelia, Pocket ID, Keycloak, Zitadel, Google, and Entra ID.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <label class="flex items-center gap-2 text-sm">
          <input v-model="settings.oidc.enabled" type="checkbox" class="size-4 rounded" />
          Enable OIDC login
        </label>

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
            <Input
              v-model="oidcSecretInput"
              type="password"
              placeholder="Leave blank to keep existing secret"
            />
          </div>
          <div class="space-y-1.5">
            <Label>Scopes</Label>
            <Input v-model="settings.oidc.scopes" />
          </div>
          <div class="space-y-1.5">
            <Label>Group Claim</Label>
            <Input v-model="settings.oidc.group_claim" placeholder="groups" />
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
    </Card>

    <!-- Plex -->
    <Card>
      <CardHeader>
        <CardTitle>Plex Login (PIN OAuth)</CardTitle>
        <CardDescription>
          Authenticate users with plex.tv and optionally restrict access to your Plex Media Server.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <label class="flex items-center gap-2 text-sm">
          <input v-model="settings.plex.enabled" type="checkbox" class="size-4 rounded" />
          Enable Plex login
        </label>
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>PMS Machine Identifier <span class="text-muted-foreground">(optional)</span></Label>
            <Input v-model="settings.plex.server_machine_id" placeholder="Restrict to server owner/shared users" />
          </div>
          <div class="space-y-1.5">
            <Label>Default Role for Shared Users</Label>
            <Input v-model="settings.plex.default_role" placeholder="User" />
          </div>
        </div>
        <Button size="sm" @click="savePlex">Save Plex</Button>
      </CardContent>
    </Card>

    <!-- Jellyfin / Emby -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Tv class="size-4" />
          Jellyfin / Emby Login
        </CardTitle>
      </CardHeader>
      <CardContent class="space-y-4">
        <label class="flex items-center gap-2 text-sm">
          <input v-model="settings.jellyfin.enabled" type="checkbox" class="size-4 rounded" />
          Enable Jellyfin / Emby login
        </label>
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Server Type</Label>
            <select
              v-model="settings.jellyfin.server_type"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
            >
              <option value="jellyfin">Jellyfin</option>
              <option value="emby">Emby</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label>Server URL</Label>
            <Input v-model="settings.jellyfin.server_url" placeholder="http://jellyfin:8096" />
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
    </Card>

    <!-- Forward-Auth -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <ShieldAlert class="size-4" />
          Trusted Header / Forward-Auth
        </CardTitle>
        <CardDescription>
          Authelia, Authentik, Pangolin, Tailscale Serve, or Cloudflare Access (with JWKS verification).
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div
          v-if="!settings.trusted_proxies_configured"
          class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-300"
        >
          <strong>Guardrail active:</strong> <code>TRUSTED_PROXIES</code> is empty. Configure
          <code>TRUSTED_PROXIES</code> in your environment before enabling Forward-Auth.
        </div>

        <label class="flex items-center gap-2 text-sm">
          <input
            v-model="settings.forward_auth.enabled"
            type="checkbox"
            class="size-4 rounded"
            :disabled="!settings.trusted_proxies_configured"
          />
          Enable Trusted Header / Forward-Auth
        </label>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>Proxy / Identity Preset</Label>
            <select
              v-model="settings.forward_auth.preset"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm"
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
            <Input v-model="settings.forward_auth.default_role" placeholder="User" />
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
        </div>

        <Button size="sm" @click="saveForwardAuth">Save Forward-Auth</Button>
      </CardContent>
    </Card>
  </div>
</template>
