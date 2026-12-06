<script setup lang="ts">
import { CircleCheck, Database, KeyRound } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

const tmdbConfigured = ref(false)
const tmdbKey = ref('')
const loading = ref(true)
const testing = ref(false)
const saving = ref(false)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

async function load() {
  loading.value = true
  error.value = null
  try {
    const meta = await apiFetch<{ tmdb_configured: boolean }>('/api/v1/settings/metadata')
    tmdbConfigured.value = meta.tmdb_configured
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load metadata settings'
  } finally {
    loading.value = false
  }
}

async function testTmdb() {
  testing.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({ api_key: tmdbKey.value }),
    })
    notice.value = 'TMDB API key verified!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
  } finally {
    testing.value = false
  }
}

async function saveTmdb() {
  saving.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdb_api_key: tmdbKey.value }),
    })
    tmdbKey.value = ''
    notice.value = 'TMDB API key saved (encrypted at rest).'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB key'
  } finally {
    saving.value = false
  }
}

async function clearTmdb() {
  saving.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdb_api_key: '' }),
    })
    tmdbKey.value = ''
    notice.value = 'TMDB API key cleared.'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to clear TMDB key'
  } finally {
    saving.value = false
  }
}

onMounted(load)
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4 shrink-0" />
      <span>{{ notice }}</span>
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- TMDB Provider -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="flex flex-wrap items-center gap-2 text-base">
          <Database class="size-4" />
          The Movie Database (TMDB)
          <Badge v-if="tmdbConfigured" variant="success">Configured</Badge>
          <Badge v-else-if="!loading" variant="secondary">Not Configured</Badge>
        </CardTitle>
        <CardDescription>
          Used to search titles, fetch posters and backdrops, enrich episode metadata, and unify multi-version movies and shows across libraries.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
        <div class="space-y-1.5">
          <Label for="tmdb-api-key" class="flex items-center gap-1.5">
            <KeyRound class="size-3.5 text-muted-foreground" />
            TMDB API Key or Read Access Token
          </Label>
          <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
            <Input
              id="tmdb-api-key"
              v-model="tmdbKey"
              type="password"
              class="text-base sm:max-w-md sm:text-sm"
              :placeholder="
                tmdbConfigured
                  ? 'Saved (paste new key to replace)'
                  : 'Paste TMDB v3 API key or v4 Read Access Token'
              "
            />
            <div class="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="outline"
                :disabled="testing || (!tmdbConfigured && !tmdbKey.trim())"
                @click="testTmdb"
              >
                {{ testing ? 'Testing…' : 'Test Key' }}
              </Button>
              <Button size="sm" :disabled="saving || !tmdbKey.trim()" @click="saveTmdb">
                {{ saving ? 'Saving…' : 'Save Key' }}
              </Button>
              <Button
                v-if="tmdbConfigured"
                size="sm"
                variant="outline"
                class="text-destructive hover:text-destructive"
                :disabled="saving || testing"
                @click="clearTmdb"
              >
                Clear Key
              </Button>
            </div>
          </div>
          <p class="text-xs text-muted-foreground">
            Stored encrypted at rest with ChaCha20-Poly1305. Supports both TMDB v3 API keys and v4 Bearer tokens.
          </p>
        </div>
      </CardContent>
    </Card>

    <!-- TVMaze Provider (Built-in) -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="flex flex-wrap items-center gap-2 text-base">
          <Database class="size-4" />
          TVMaze (Broadcast Airtimes)
          <Badge variant="success">Built-In · No Key Required</Badge>
        </CardTitle>
        <CardDescription>
          Marquee queries <code class="font-mono">api.tvmaze.com</code> automatically for exact TV episode broadcast airstamps used by the Broadcast Pre-Air Guard in Download Clients → Delay Profiles.
        </CardDescription>
      </CardHeader>
    </Card>
  </div>
</template>
