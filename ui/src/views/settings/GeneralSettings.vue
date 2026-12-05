<script setup lang="ts">
import { CircleCheck, Database, Globe, Save, Shield, TriangleAlert } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface GeneralSettings {
  public_url: string | null
  base_path: string
  trusted_proxies: string[]
  frame_ancestors: string
  config_dir: string
  database_engine: string
  secret_key_source: string
  postgres_key_warning: boolean
  loaded_ca_certs: string[]
}

const data = ref<GeneralSettings | null>(null)
const publicUrlInput = ref('')
const trustedProxiesInput = ref('')
const frameAncestorsInput = ref("'none'")
const saving = ref(false)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

const PRIVATE_CIDR_PRESET = '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16'

async function load() {
  error.value = null
  try {
    const res = await apiFetch<GeneralSettings>('/api/v1/settings/general')
    data.value = res
    publicUrlInput.value = res.public_url ?? ''
    trustedProxiesInput.value = res.trusted_proxies.join(',')
    frameAncestorsInput.value = res.frame_ancestors
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load general settings'
  }
}

onMounted(load)

function fillPrivateCidrs() {
  trustedProxiesInput.value = PRIVATE_CIDR_PRESET
}

async function saveGeneral() {
  error.value = null
  notice.value = null
  saving.value = true
  try {
    const res = await apiFetch<GeneralSettings>('/api/v1/settings/general', {
      method: 'PUT',
      body: JSON.stringify({
        public_url: publicUrlInput.value.trim() || null,
        trusted_proxies: trustedProxiesInput.value.trim(),
        frame_ancestors: frameAncestorsInput.value.trim() || "'none'",
      }),
    })
    data.value = res
    publicUrlInput.value = res.public_url ?? ''
    trustedProxiesInput.value = res.trusted_proxies.join(',')
    frameAncestorsInput.value = res.frame_ancestors
    notice.value = 'Proxy & URL settings saved and applied immediately (no restart needed).'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save settings'
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="space-y-4">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4" />
      {{ notice }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <div
      v-if="data?.postgres_key_warning"
      class="flex items-start gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 p-4 text-sm text-amber-300"
    >
      <TriangleAlert class="mt-0.5 size-5 shrink-0" />
      <div>
        <p class="font-medium">Back up your encryption key for PostgreSQL</p>
        <p class="mt-1 text-xs text-amber-200/80">
          Marquee is connected to PostgreSQL while using an auto-generated local
          <code class="font-mono">secret.key</code> in <code class="font-mono">{{ data.config_dir }}</code>.
          Set <code class="font-mono">MARQUEE_SECRET_KEY</code> in your environment or back up
          <code class="font-mono">secret.key</code> so encrypted provider secrets remain readable across container rebuilds.
        </p>
      </div>
    </div>

    <Card v-if="data">
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Globe class="size-4" />
          Reverse Proxy &amp; URL Configuration
        </CardTitle>
        <CardDescription>
          Changes save to your database and apply immediately—no container restart required (except when changing a URL subpath like <code class="font-mono">/marquee</code>).
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form class="space-y-4" @submit.prevent="saveGeneral">
          <div class="space-y-1.5">
            <Label for="public-url">Public URL</Label>
            <Input
              id="public-url"
              v-model="publicUrlInput"
              placeholder="https://marquee.example.com"
              class="font-mono text-xs"
            />
            <p class="text-xs text-muted-foreground">
              Canonical external URL used for CSRF origin validation, OIDC/Plex callbacks, and HTTPS detection.
            </p>
          </div>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between">
              <Label for="trusted-proxies">Trusted Proxies (CIDRs or IPs, comma-separated)</Label>
              <Button type="button" size="sm" variant="ghost" class="h-7 text-xs" @click="fillPrivateCidrs">
                Fill Docker / LAN Private CIDRs
              </Button>
            </div>
            <Input
              id="trusted-proxies"
              v-model="trustedProxiesInput"
              placeholder="127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16"
              class="font-mono text-xs"
            />
            <p class="text-xs text-muted-foreground">
              Required for reverse proxies (Pangolin, Nginx, Caddy, Traefik, Cloudflare Tunnel, Tailscale) so Marquee trusts <code class="font-mono">X-Forwarded-*</code> headers and enables Forward-Auth.
            </p>
          </div>

          <div class="space-y-1.5">
            <Label for="frame-ancestors">CSP frame-ancestors</Label>
            <Input
              id="frame-ancestors"
              v-model="frameAncestorsInput"
              placeholder="'none'"
              class="font-mono text-xs"
            />
            <p class="text-xs text-muted-foreground">
              Default <code class="font-mono">'none'</code> blocks iframe embedding. Set to e.g. <code class="font-mono">'self' https://home.example.com</code> for Homarr/Homepage iframes.
            </p>
          </div>

          <Button type="submit" size="sm" :disabled="saving">
            <Save class="size-3.5" />
            {{ saving ? 'Saving…' : 'Save Proxy Settings' }}
          </Button>
        </form>
      </CardContent>
    </Card>

    <Card v-if="data">
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Database class="size-4" />
          Storage, Encryption &amp; Custom CA Certificates
        </CardTitle>
      </CardHeader>
      <CardContent class="grid gap-4 sm:grid-cols-3">
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">Database Engine</div>
          <div class="mt-1 font-mono text-sm uppercase">{{ data.database_engine }}</div>
        </div>
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">Secret Key Source</div>
          <div class="mt-1 font-mono text-sm uppercase">{{ data.secret_key_source }}</div>
        </div>
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="flex items-center gap-1.5 text-xs text-muted-foreground">
            <Shield class="size-3.5" />
            Custom CA Certs
          </div>
          <div class="mt-1 text-sm">
            {{ data.loaded_ca_certs.length > 0 ? data.loaded_ca_certs.join(', ') : 'System defaults' }}
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
