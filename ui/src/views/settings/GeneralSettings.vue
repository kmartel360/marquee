<script setup lang="ts">
import { Database, Globe, Shield, TriangleAlert } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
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
const error = ref<string | null>(null)

onMounted(async () => {
  try {
    data.value = await apiFetch<GeneralSettings>('/api/v1/settings/general')
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load general settings'
  }
})
</script>

<template>
  <div class="space-y-4">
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
          Configured via environment variables. See System &amp; Diagnostics for live header inspection.
        </CardDescription>
      </CardHeader>
      <CardContent class="grid gap-4 sm:grid-cols-2">
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">PUBLIC_URL</div>
          <div class="mt-1 font-mono text-sm">{{ data.public_url || '(not set)' }}</div>
        </div>
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">Subpath Base</div>
          <div class="mt-1 font-mono text-sm">{{ data.base_path || '/' }}</div>
        </div>
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">TRUSTED_PROXIES</div>
          <div class="mt-1 flex flex-wrap gap-1">
            <Badge v-for="cidr in data.trusted_proxies" :key="cidr" variant="secondary" class="font-mono text-xs">
              {{ cidr }}
            </Badge>
            <span v-if="data.trusted_proxies.length === 0" class="text-xs text-muted-foreground">
              (none — forwarded headers ignored)
            </span>
          </div>
        </div>
        <div class="rounded-lg border bg-background/50 p-3">
          <div class="text-xs text-muted-foreground">CSP frame-ancestors</div>
          <div class="mt-1 font-mono text-sm">{{ data.frame_ancestors }}</div>
        </div>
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
