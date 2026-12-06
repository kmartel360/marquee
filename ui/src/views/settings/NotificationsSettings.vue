<script setup lang="ts">
import { Bell, CircleCheck, CircleX, Pencil, Plus, Send, Trash2 } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

type ChannelType = 'discord' | 'ntfy' | 'gotify' | 'pushover' | 'telegram' | 'webhook'

interface ChannelPublicConfig {
  url?: string
  username?: string
  chat_id?: string
  priority?: number
}

interface NotificationChannel {
  id: string
  name: string
  channel_type: ChannelType
  enabled: boolean
  allow_insecure_tls: boolean
  on_grab: boolean
  on_import: boolean
  on_upgrade: boolean
  on_health_issue: boolean
  config: ChannelPublicConfig
  has_secret: boolean
  last_status: string | null
  last_error: string | null
  last_sent_at: string | null
}

const channels = ref<NotificationChannel[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const showForm = ref(false)
const editingId = ref<string | null>(null)
const editingHasSecret = ref(false)
const clearOptionalSecret = ref(false)
const saving = ref(false)
const testing = ref(false)
const testingId = ref<string | null>(null)

const form = ref({
  name: '',
  channel_type: 'discord' as ChannelType,
  enabled: true,
  allow_insecure_tls: false,
  on_grab: true,
  on_import: true,
  on_upgrade: true,
  on_health_issue: true,
  url: '',
  username: '',
  chat_id: '',
  priority: '',
  webhook_url: '',
  token: '',
  user_key: '',
  signing_secret: '',
})

async function load() {
  loading.value = true
  error.value = null
  try {
    channels.value = await apiFetch<NotificationChannel[]>('/api/v1/notifications')
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to load notification channels'
  } finally {
    loading.value = false
  }
}

function openCreate() {
  editingId.value = null
  editingHasSecret.value = false
  clearOptionalSecret.value = false
  form.value = {
    name: '',
    channel_type: 'discord',
    enabled: true,
    allow_insecure_tls: false,
    on_grab: true,
    on_import: true,
    on_upgrade: true,
    on_health_issue: true,
    url: '',
    username: '',
    chat_id: '',
    priority: '',
    webhook_url: '',
    token: '',
    user_key: '',
    signing_secret: '',
  }
  showForm.value = true
}

function openEdit(ch: NotificationChannel) {
  editingId.value = ch.id
  editingHasSecret.value = ch.has_secret
  clearOptionalSecret.value = false
  form.value = {
    name: ch.name,
    channel_type: ch.channel_type,
    enabled: ch.enabled,
    allow_insecure_tls: ch.allow_insecure_tls,
    on_grab: ch.on_grab,
    on_import: ch.on_import,
    on_upgrade: ch.on_upgrade,
    on_health_issue: ch.on_health_issue,
    url: ch.config.url ?? '',
    username: ch.config.username ?? '',
    chat_id: ch.config.chat_id ?? '',
    priority: ch.config.priority !== undefined ? String(ch.config.priority) : '',
    webhook_url: '',
    token: '',
    user_key: '',
    signing_secret: '',
  }
  showForm.value = true
}

function buildPayload() {
  const ct = form.value.channel_type
  const prioNum = form.value.priority.trim() === '' ? undefined : Number(form.value.priority)
  const config: NotificationChannel['config'] = {}
  const secrets: Record<string, string | undefined> = {}

  if (ct === 'discord') {
    config.username = form.value.username.trim() || undefined
    secrets.webhook_url = form.value.webhook_url.trim() || undefined
  } else if (ct === 'ntfy') {
    config.url = form.value.url.trim() || undefined
    config.priority = Number.isFinite(prioNum) ? prioNum : undefined
    secrets.token = clearOptionalSecret.value ? '' : form.value.token.trim() || undefined
  } else if (ct === 'gotify') {
    config.url = form.value.url.trim() || undefined
    config.priority = Number.isFinite(prioNum) ? prioNum : undefined
    secrets.token = form.value.token.trim() || undefined
  } else if (ct === 'pushover') {
    config.url = form.value.url.trim() || undefined
    config.priority = Number.isFinite(prioNum) ? prioNum : undefined
    secrets.token = form.value.token.trim() || undefined
    secrets.user_key = form.value.user_key.trim() || undefined
  } else if (ct === 'telegram') {
    config.chat_id = form.value.chat_id.trim() || undefined
    config.url = form.value.url.trim() || undefined
    secrets.token = form.value.token.trim() || undefined
  } else if (ct === 'webhook') {
    config.url = form.value.url.trim() || undefined
    secrets.signing_secret = clearOptionalSecret.value
      ? ''
      : form.value.signing_secret.trim() || undefined
  }

  return {
    name: form.value.name,
    channel_type: ct,
    enabled: form.value.enabled,
    allow_insecure_tls: form.value.allow_insecure_tls,
    on_grab: form.value.on_grab,
    on_import: form.value.on_import,
    on_upgrade: form.value.on_upgrade,
    on_health_issue: form.value.on_health_issue,
    config,
    secrets,
  }
}

async function testFormChannel() {
  testing.value = true
  error.value = null
  notice.value = null
  try {
    const payload = buildPayload()
    await apiFetch('/api/v1/notifications/test', {
      method: 'POST',
      body: JSON.stringify({
        id: editingId.value,
        channel_type: payload.channel_type,
        allow_insecure_tls: payload.allow_insecure_tls,
        config: payload.config,
        secrets: payload.secrets,
      }),
    })
    notice.value = 'Test notification sent successfully!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Test notification failed'
  } finally {
    testing.value = false
  }
}

async function testSavedChannel(ch: NotificationChannel) {
  testingId.value = ch.id
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/notifications/test', {
      method: 'POST',
      body: JSON.stringify({ id: ch.id }),
    })
    notice.value = `Sent test notification to "${ch.name}".`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : `Test failed for "${ch.name}"`
    await load()
  } finally {
    testingId.value = null
  }
}

async function saveChannel() {
  saving.value = true
  error.value = null
  notice.value = null
  try {
    const payload = buildPayload()
    if (editingId.value) {
      await apiFetch(`/api/v1/notifications/${editingId.value}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
      notice.value = `Updated "${form.value.name}".`
    } else {
      await apiFetch('/api/v1/notifications', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      notice.value = `Added "${form.value.name}".`
    }
    showForm.value = false
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to save notification channel'
  } finally {
    saving.value = false
  }
}

async function deleteChannel(ch: NotificationChannel) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/notifications/${ch.id}`, { method: 'DELETE' })
    notice.value = `Removed "${ch.name}".`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to delete notification channel'
  }
}

function typeLabel(t: ChannelType): string {
  const labels: Record<ChannelType, string> = {
    discord: 'Discord',
    ntfy: 'ntfy',
    gotify: 'Gotify',
    pushover: 'Pushover',
    telegram: 'Telegram',
    webhook: 'Webhook',
  }
  return labels[t] ?? t
}

onMounted(load)
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-semibold tracking-tight">Notifications &amp; Webhooks</h2>
        <p class="text-sm text-muted-foreground">
          Send alerts to Discord, ntfy, Gotify, Pushover, Telegram, or HMAC-signed webhooks on grabs, imports, and upgrades.
        </p>
      </div>
      <Button size="sm" @click="openCreate">
        <Plus class="size-4" />
        Add Channel
      </Button>
    </div>

    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-300"
    >
      {{ notice }}
    </div>

    <!-- Add / Edit Form -->
    <Card v-if="showForm">
      <CardHeader>
        <CardTitle class="text-base">
          {{ editingId ? 'Edit Notification Channel' : 'Add Notification Channel' }}
        </CardTitle>
        <CardDescription>
          Webhook URLs, tokens, and HMAC signing secrets are encrypted at rest with ChaCha20-Poly1305.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="nf-name">Channel Name</Label>
            <Input id="nf-name" v-model="form.name" placeholder="Homelab Discord" />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-type">Provider</Label>
            <select
              id="nf-type"
              v-model="form.channel_type"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
            >
              <option value="discord">Discord Webhook</option>
              <option value="ntfy">ntfy</option>
              <option value="gotify">Gotify</option>
              <option value="pushover">Pushover</option>
              <option value="telegram">Telegram Bot</option>
              <option value="webhook">Generic Outbound Webhook (HMAC-SHA256)</option>
            </select>
          </div>
        </div>

        <!-- Discord -->
        <div v-if="form.channel_type === 'discord'" class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="nf-discord-url">Discord Webhook URL</Label>
            <Input
              id="nf-discord-url"
              v-model="form.webhook_url"
              type="password"
              :placeholder="editingId ? 'Leave blank to keep stored URL' : 'https://discord.com/api/webhooks/...'"
            />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-discord-user">Bot Username (Optional)</Label>
            <Input id="nf-discord-user" v-model="form.username" placeholder="Marquee" />
          </div>
        </div>

        <!-- ntfy -->
        <div v-else-if="form.channel_type === 'ntfy'" class="grid gap-4 sm:grid-cols-3">
          <div class="space-y-1.5 sm:col-span-2">
            <Label for="nf-ntfy-url">Topic URL</Label>
            <Input id="nf-ntfy-url" v-model="form.url" placeholder="https://ntfy.sh/my-marquee-topic" />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-ntfy-prio">Priority (1-5)</Label>
            <Input id="nf-ntfy-prio" v-model="form.priority" type="number" min="1" max="5" placeholder="3" />
          </div>
          <div class="space-y-1.5 sm:col-span-3">
            <Label for="nf-ntfy-tok">Access Token (Optional)</Label>
            <div class="flex items-center gap-2">
              <Input
                id="nf-ntfy-tok"
                v-model="form.token"
                type="password"
                :placeholder="
                  clearOptionalSecret
                    ? 'Will be cleared on save'
                    : editingId && editingHasSecret
                      ? 'Leave blank to keep stored token'
                      : 'tk_...'
                "
                @input="clearOptionalSecret = false"
              />
              <Button
                v-if="editingId && editingHasSecret"
                type="button"
                size="sm"
                :variant="clearOptionalSecret ? 'destructive' : 'outline'"
                class="shrink-0"
                @click="
                  clearOptionalSecret = !clearOptionalSecret;
                  if (clearOptionalSecret) form.token = ''
                "
              >
                {{ clearOptionalSecret ? 'Undo Clear' : 'Clear' }}
              </Button>
            </div>
          </div>
        </div>

        <!-- Gotify -->
        <div v-else-if="form.channel_type === 'gotify'" class="grid gap-4 sm:grid-cols-3">
          <div class="space-y-1.5 sm:col-span-2">
            <Label for="nf-gotify-url">Gotify Server URL</Label>
            <Input id="nf-gotify-url" v-model="form.url" placeholder="https://gotify.example.com" />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-gotify-prio">Priority (0-10)</Label>
            <Input id="nf-gotify-prio" v-model="form.priority" type="number" min="0" max="10" placeholder="5" />
          </div>
          <div class="space-y-1.5 sm:col-span-3">
            <Label for="nf-gotify-tok">Application Token</Label>
            <Input
              id="nf-gotify-tok"
              v-model="form.token"
              type="password"
              :placeholder="editingId ? 'Leave blank to keep stored token' : 'App token'"
            />
          </div>
        </div>

        <!-- Pushover -->
        <div v-else-if="form.channel_type === 'pushover'" class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="nf-po-tok">API Token</Label>
            <Input
              id="nf-po-tok"
              v-model="form.token"
              type="password"
              :placeholder="editingId ? 'Leave blank to keep stored token' : 'Pushover app token'"
            />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-po-user">User / Group Key</Label>
            <Input
              id="nf-po-user"
              v-model="form.user_key"
              type="password"
              :placeholder="editingId ? 'Leave blank to keep stored user key' : 'Pushover user key'"
            />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-po-prio">Priority</Label>
            <select
              id="nf-po-prio"
              v-model="form.priority"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
            >
              <option value="">Normal (0 — Default)</option>
              <option value="-2">Lowest (-2 — No alert)</option>
              <option value="-1">Low (-1 — Quiet)</option>
              <option value="0">Normal (0)</option>
              <option value="1">High (1 — Bypass quiet hours)</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label for="nf-po-url">Custom API URL (Optional)</Label>
            <Input
              id="nf-po-url"
              v-model="form.url"
              class="text-base sm:text-sm"
              placeholder="https://api.pushover.net/1/messages.json"
            />
          </div>
        </div>

        <!-- Telegram -->
        <div v-else-if="form.channel_type === 'telegram'" class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="nf-tg-tok">Bot Token</Label>
            <Input
              id="nf-tg-tok"
              v-model="form.token"
              type="password"
              :placeholder="editingId ? 'Leave blank to keep stored token' : '123456:ABC-DEF...'"
            />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-tg-chat">Chat ID</Label>
            <Input id="nf-tg-chat" v-model="form.chat_id" placeholder="-1001234567890" />
          </div>
          <div class="space-y-1.5 sm:col-span-2">
            <Label for="nf-tg-url">Custom Bot API Base URL (Optional)</Label>
            <Input
              id="nf-tg-url"
              v-model="form.url"
              class="text-base sm:text-sm"
              placeholder="https://api.telegram.org"
            />
          </div>
        </div>

        <!-- Generic Webhook -->
        <div v-else class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="nf-wh-url">Target URL</Label>
            <Input id="nf-wh-url" v-model="form.url" placeholder="https://n8n.example.com/webhook/marquee" />
          </div>
          <div class="space-y-1.5">
            <Label for="nf-wh-sec">HMAC-SHA256 Signing Secret (Optional)</Label>
            <div class="flex items-center gap-2">
              <Input
                id="nf-wh-sec"
                v-model="form.signing_secret"
                type="password"
                :placeholder="
                  clearOptionalSecret
                    ? 'Will be cleared on save'
                    : editingId && editingHasSecret
                      ? 'Leave blank to keep stored secret'
                      : 'Sent as X-Marquee-Signature-256'
                "
                @input="clearOptionalSecret = false"
              />
              <Button
                v-if="editingId && editingHasSecret"
                type="button"
                size="sm"
                :variant="clearOptionalSecret ? 'destructive' : 'outline'"
                class="shrink-0"
                @click="
                  clearOptionalSecret = !clearOptionalSecret;
                  if (clearOptionalSecret) form.signing_secret = ''
                "
              >
                {{ clearOptionalSecret ? 'Undo Clear' : 'Clear' }}
              </Button>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap gap-5 pt-1 text-sm">
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.enabled" type="checkbox" class="rounded border-input" />
            <span>Enabled</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.on_grab" type="checkbox" class="rounded border-input" />
            <span>On Grab</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.on_import" type="checkbox" class="rounded border-input" />
            <span>On Import</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.on_upgrade" type="checkbox" class="rounded border-input" />
            <span>On Upgrade / Rename</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.on_health_issue" type="checkbox" class="rounded border-input" />
            <span>On Health Issue</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.allow_insecure_tls" type="checkbox" class="rounded border-input" />
            <span>Allow Self-Signed TLS</span>
          </label>
        </div>

        <div class="flex flex-wrap items-center justify-end gap-2 pt-2">
          <Button variant="outline" size="sm" :disabled="testing" @click="testFormChannel">
            <Send class="size-3.5" />
            {{ testing ? 'Sending…' : 'Send Test' }}
          </Button>
          <Button variant="ghost" size="sm" @click="showForm = false">Cancel</Button>
          <Button size="sm" :disabled="saving" @click="saveChannel">
            {{ saving ? 'Saving…' : editingId ? 'Save Changes' : 'Add Channel' }}
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Configured Channels List -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Configured Channels</CardTitle>
        <CardDescription>
          Events are delivered asynchronously so external outages never slow down grabs or imports.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <p v-if="loading" class="text-sm text-muted-foreground">Loading notification channels…</p>
        <div
          v-else-if="channels.length === 0"
          class="flex flex-col items-center justify-center gap-2 rounded-md border border-dashed py-10 text-center"
        >
          <Bell class="size-8 text-muted-foreground/60" />
          <p class="text-sm font-medium">No notification channels configured</p>
          <p class="max-w-md text-xs text-muted-foreground">
            Add Discord, ntfy, Gotify, Pushover, Telegram, or a custom webhook to stay notified of activity.
          </p>
        </div>
        <div v-else class="divide-y rounded-md border">
          <div
            v-for="ch in channels"
            :key="ch.id"
            class="flex flex-wrap items-center justify-between gap-3 p-3.5"
          >
            <div class="min-w-0 space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="font-medium text-sm">{{ ch.name }}</span>
                <Badge variant="outline">{{ typeLabel(ch.channel_type) }}</Badge>
                <Badge v-if="!ch.enabled" variant="secondary">Disabled</Badge>
                <Badge v-else-if="ch.last_status === 'ok'" variant="success">
                  <CircleCheck class="mr-1 size-3" />
                  Delivered
                </Badge>
                <Badge v-else-if="ch.last_status === 'error'" variant="destructive">
                  <CircleX class="mr-1 size-3" />
                  Error
                </Badge>
              </div>
              <div class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                <span v-if="ch.on_grab">Grab</span>
                <span v-if="ch.on_import">Import</span>
                <span v-if="ch.on_upgrade">Upgrade</span>
                <span v-if="ch.on_health_issue">Health</span>
              </div>
              <p v-if="ch.last_error" class="text-xs text-destructive">{{ ch.last_error }}</p>
            </div>
            <div class="flex items-center gap-1.5">
              <Button
                size="sm"
                variant="outline"
                :disabled="testingId === ch.id"
                @click="testSavedChannel(ch)"
              >
                <Send class="size-3.5" />
                {{ testingId === ch.id ? 'Sending…' : 'Test' }}
              </Button>
              <Button size="sm" variant="ghost" @click="openEdit(ch)">
                <Pencil class="size-3.5" />
              </Button>
              <Button size="sm" variant="ghost" @click="deleteChannel(ch)">
                <Trash2 class="size-3.5 text-destructive" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>
