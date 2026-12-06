<script setup lang="ts">
import { CircleCheck, Database, Globe, Info, Plus, Save, Shield, TriangleAlert } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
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
  observed_peer_ip: string
  matched_trusted_proxy: boolean
}

interface ProxyPreset {
  id: string
  label: string
  cidrs: string
  tip: string
  snippet?: string
}

const PROXY_PRESETS: ProxyPreset[] = [
  {
    id: 'direct',
    label: 'Direct LAN Only (No Reverse Proxy)',
    cidrs: '',
    tip: 'Leave Public URL and Trusted Proxies blank when accessing Marquee directly via http://<server-ip>:9898.',
  },
  {
    id: 'pangolin',
    label: 'Pangolin (Newt Tunnel)',
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: 'Enter your Pangolin domain as Public URL (e.g. https://marquee.yourdomain.com). If you enable Pangolin SSO on this resource, select the Pangolin preset in Settings → Authentication.',
  },
  {
    id: 'npm',
    label: 'Nginx / Nginx Proxy Manager (NPM) / SWAG',
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: 'In NPM, enable WebSockets Support. Marquee automatically sends X-Accel-Buffering: no so SSE live events work without extra Nginx config.',
    snippet: 'proxy_set_header X-Forwarded-Proto $scheme;\nproxy_set_header X-Forwarded-Host $host;\nproxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;',
  },
  {
    id: 'caddy',
    label: 'Caddy',
    cidrs: '127.0.0.1/32,172.16.0.0/12',
    tip: 'Caddy forwards all X-Forwarded-* headers and streams SSE automatically with zero extra directives.',
    snippet: 'marquee.yourdomain.com {\n    reverse_proxy marquee:9898\n}',
  },
  {
    id: 'traefik',
    label: 'Traefik',
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8',
    tip: 'Traefik forwards X-Forwarded-* headers automatically. If using Authelia or Authentik Forward-Auth middleware, select that preset in Settings → Authentication.',
  },
  {
    id: 'cloudflare',
    label: 'Cloudflare Tunnel (cloudflared) / Access',
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: 'Marquee automatically honors CF-Connecting-IP when cloudflared is trusted. For Cloudflare Zero Trust Access, select Cloudflare Access (JWKS) in Settings → Authentication.',
  },
  {
    id: 'tailscale',
    label: 'Tailscale Serve',
    cidrs: '127.0.0.1/32,::1/128,172.16.0.0/12',
    tip: 'Point tailscale serve to http://127.0.0.1:9898 and enter your https://<host>.<tailnet>.ts.net URL above. Select Tailscale Serve in Settings → Authentication for passwordless tailnet login.',
  },
  {
    id: 'custom',
    label: 'Custom',
    cidrs: '',
    tip: 'Enter the exact IP address or CIDR subnet(s) of your reverse proxy separated by commas.',
  },
]

const data = ref<GeneralSettings | null>(null)
const selectedPreset = ref<string>('custom')
const publicUrlInput = ref('')
const trustedProxiesInput = ref('')
const frameAncestorsInput = ref("'none'")
const saving = ref(false)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

const activePreset = computed(
  () => PROXY_PRESETS.find((p) => p.id === selectedPreset.value) ?? PROXY_PRESETS[PROXY_PRESETS.length - 1],
)

const PROXY_PRESET_STORAGE_KEY = 'marquee.proxy_preset'

async function load() {
  error.value = null
  try {
    const res = await apiFetch<GeneralSettings>('/api/v1/settings/general')
    data.value = res
    publicUrlInput.value = res.public_url ?? ''
    trustedProxiesInput.value = res.trusted_proxies.join(',')
    frameAncestorsInput.value = res.frame_ancestors

    if (!res.public_url && res.trusted_proxies.length === 0) {
      selectedPreset.value = 'direct'
    } else {
      let savedPresetId: string | null = null
      try {
        savedPresetId = localStorage.getItem(PROXY_PRESET_STORAGE_KEY)
      } catch {
        // ignore storage errors
      }
      const savedPreset = savedPresetId
        ? PROXY_PRESETS.find((p) => p.id === savedPresetId && p.cidrs === trustedProxiesInput.value)
        : undefined
      const matched =
        savedPreset ??
        PROXY_PRESETS.find((p) => p.cidrs && p.cidrs === trustedProxiesInput.value)
      selectedPreset.value = matched ? matched.id : 'custom'
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load general settings'
  }
}

onMounted(load)

function onPresetChange() {
  const preset = activePreset.value
  try {
    localStorage.setItem(PROXY_PRESET_STORAGE_KEY, preset.id)
  } catch {
    // ignore storage errors
  }
  if (preset.id === 'direct') {
    publicUrlInput.value = ''
    trustedProxiesInput.value = ''
  } else if (preset.id !== 'custom') {
    trustedProxiesInput.value = preset.cidrs
  }
}

function addCurrentPeerIp() {
  if (!data.value?.observed_peer_ip) return
  const ip = data.value.observed_peer_ip
  const cidr = ip.includes(':') ? `${ip}/128` : `${ip}/32`
  const existing = trustedProxiesInput.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
  if (!existing.includes(cidr) && !existing.includes(ip)) {
    existing.push(cidr)
    trustedProxiesInput.value = existing.join(',')
    selectedPreset.value = 'custom'
  }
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
    const prevBase = data.value?.base_path ?? ''
    data.value = res
    publicUrlInput.value = res.public_url ?? ''
    trustedProxiesInput.value = res.trusted_proxies.join(',')
    frameAncestorsInput.value = res.frame_ancestors
        notice.value =
          res.base_path !== prevBase
            ? 'Proxy & URL settings saved. Restart Marquee so the server mounts the new URL subpath (cookies and OAuth callbacks already use the new path).'
            : 'Proxy & URL settings saved and applied immediately (no restart needed).'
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
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <CardTitle class="flex items-center gap-2">
              <Globe class="size-4" />
              Reverse Proxy &amp; URL Configuration
            </CardTitle>
            <CardDescription>
              Pick how you access Marquee to auto-fill recommended proxy settings. Origin, trusted proxies, and framing rules apply immediately; changing the URL subpath requires a restart.
            </CardDescription>
          </div>
          <div class="flex items-center gap-2 rounded-md border bg-background/60 px-2.5 py-1.5 text-xs">
            <span class="text-muted-foreground">Current Peer IP:</span>
            <code class="font-mono">{{ data.observed_peer_ip }}</code>
            <Badge :variant="data.matched_trusted_proxy ? 'success' : 'secondary'" class="text-[10px]">
              {{ data.matched_trusted_proxy ? 'Trusted' : 'Direct / Untrusted' }}
            </Badge>
            <Button
              v-if="!data.matched_trusted_proxy"
              type="button"
              size="sm"
              variant="outline"
              class="h-6 px-2 text-[11px]"
              @click="addCurrentPeerIp"
            >
              <Plus class="size-3" />
              Trust IP
            </Button>
          </div>
        </div>
      </CardHeader>
      <CardContent>
        <form class="space-y-4" @submit.prevent="saveGeneral">
          <div class="space-y-1.5">
            <Label for="proxy-preset">How are you accessing Marquee?</Label>
            <select
              id="proxy-preset"
              v-model="selectedPreset"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              @change="onPresetChange"
            >
              <option v-for="p in PROXY_PRESETS" :key="p.id" :value="p.id">
                {{ p.label }}
              </option>
            </select>
          </div>

          <div class="flex items-start gap-2.5 rounded-lg border bg-muted/30 p-3 text-xs text-muted-foreground">
            <Info class="mt-0.5 size-4 shrink-0 text-foreground" />
            <div class="space-y-2">
              <p>{{ activePreset.tip }}</p>
              <pre
                v-if="activePreset.snippet"
                class="overflow-x-auto rounded border bg-background p-2 font-mono text-[11px] text-foreground"
              >{{ activePreset.snippet }}</pre>
            </div>
          </div>

          <div class="space-y-1.5">
            <Label for="public-url">Public URL</Label>
            <Input
              id="public-url"
              v-model="publicUrlInput"
              placeholder="https://marquee.example.com"
              class="font-mono text-base sm:text-xs"
            />
            <p class="text-xs text-muted-foreground">
              The exact URL you open in your browser. Used for CSRF origin validation, OIDC/Plex callbacks, and subpath routing. HTTPS <code>Secure</code> cookies require <code>X-Forwarded-Proto: https</code> from a trusted proxy.
            </p>
          </div>

          <div class="space-y-1.5">
            <Label for="trusted-proxies">Trusted Proxies (CIDRs or IPs, comma-separated)</Label>
            <Input
              id="trusted-proxies"
              v-model="trustedProxiesInput"
              placeholder="127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16"
              class="font-mono text-base sm:text-xs"
            />
            <p class="text-xs text-muted-foreground">
              Only connections from these IPs/subnets are allowed to set <code class="font-mono">X-Forwarded-*</code> and Forward-Auth headers.
            </p>
          </div>

          <div class="space-y-1.5">
            <Label for="frame-ancestors">CSP frame-ancestors</Label>
            <Input
              id="frame-ancestors"
              v-model="frameAncestorsInput"
              placeholder="'none'"
              class="font-mono text-base sm:text-xs"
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
          <p class="mt-1 text-[11px] text-muted-foreground">
            Loaded from <code class="font-mono">certs/</code> at startup (restart required after changes).
          </p>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
