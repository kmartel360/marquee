<script setup lang="ts">
import {
  CircleCheck,
  Clapperboard,
  FolderPlus,
  KeyRound,
  Play,
  Plus,
  ShieldPlus,
  Trash2,
} from 'lucide-vue-next'
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import FolderBrowser from '@/components/FolderBrowser.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

interface CreatedLibrary {
  id: string
  name: string
  media_type: string
  default_tier: string
  root_folders: { id: string; path: string }[]
}

const auth = useAuthStore()
const router = useRouter()

const step = ref<1 | 2 | 3 | 4>(1)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Step 1: Admin
const username = ref('')
const email = ref('')
const password = ref('')
const confirmPassword = ref('')
const submitting = ref(false)

// Step 2: TMDB
const tmdbKey = ref('')
const testingTmdb = ref(false)

// Step 3: Libraries & Root Folders
const libraries = ref<CreatedLibrary[]>([])
const libName = ref('Movies')
const libType = ref('movies')
const libTier = ref('1080p')
const libPath = ref('')
const showBrowser = ref(false)

// Step 4: Initial Scan
const scanning = ref(false)
const scanResult = ref<{ items_discovered: number; files_indexed: number; tmdb_enriched: number } | null>(null)

const mediaTypePresets = [
  { value: 'movies', label: 'Movies', defaultName: 'Movies', defaultTier: '1080p' },
  { value: 'tv', label: 'TV Shows', defaultName: 'TV Shows', defaultTier: '1080p' },
  { value: 'anime', label: 'Anime', defaultName: 'Anime', defaultTier: '1080p' },
  { value: 'music', label: 'Music', defaultName: 'Music', defaultTier: 'Lossless' },
  { value: 'audiobooks', label: 'Audiobooks', defaultName: 'Audiobooks', defaultTier: 'Standard' },
  { value: 'books', label: 'Books', defaultName: 'Books', defaultTier: 'EPUB' },
]

function onTypeChange() {
  const preset = mediaTypePresets.find((p) => p.value === libType.value)
  if (preset) {
    libName.value = preset.defaultName
    libTier.value = preset.defaultTier
  }
}

async function submitAdmin() {
  error.value = null
  if (password.value !== confirmPassword.value) {
    error.value = 'Passwords do not match'
    return
  }
  submitting.value = true
  try {
    await auth.setup(username.value, email.value, password.value)
    step.value = 2
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create admin account'
  } finally {
    submitting.value = false
  }
}

async function testTmdb() {
  error.value = null
  notice.value = null
  testingTmdb.value = true
  try {
    await apiFetch('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({ api_key: tmdbKey.value }),
    })
    notice.value = 'TMDB API key verified!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
  } finally {
    testingTmdb.value = false
  }
}

async function saveTmdbAndContinue() {
  error.value = null
  notice.value = null
  if (tmdbKey.value.trim()) {
    try {
      await apiFetch('/api/v1/settings/metadata', {
        method: 'PUT',
        body: JSON.stringify({ tmdb_api_key: tmdbKey.value.trim() }),
      })
    } catch (err) {
      error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB key'
      return
    }
  }
  step.value = 3
}

async function addLibrary() {
  error.value = null
  if (!libName.value.trim()) return
  try {
    const created = await apiFetch<CreatedLibrary>('/api/v1/libraries', {
      method: 'POST',
      body: JSON.stringify({
        name: libName.value.trim(),
        media_type: libType.value,
        default_tier: libTier.value.trim() || '1080p',
        root_paths: libPath.value.trim() ? [libPath.value.trim()] : [],
      }),
    })
    libraries.value.push(created)
    libPath.value = ''
    showBrowser.value = false
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add library'
  }
}

async function removeLibrary(id: string) {
  await apiFetch(`/api/v1/libraries/${id}`, { method: 'DELETE' })
  libraries.value = libraries.value.filter((l) => l.id !== id)
}

async function runInitialScan() {
  error.value = null
  scanning.value = true
  try {
    scanResult.value = await apiFetch('/api/v1/libraries/scan-all', { method: 'POST' })
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Scan failed'
  } finally {
    scanning.value = false
  }
}

async function finishWizard() {
  await router.replace({ name: 'home' })
}
</script>

<template>
  <div class="flex min-h-screen flex-col items-center justify-center p-6">
    <div class="w-full max-w-xl space-y-6">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-3">
          <div class="flex size-10 items-center justify-center rounded-lg border bg-card shadow-xs">
            <Clapperboard class="size-5 text-foreground" />
          </div>
          <div>
            <h1 class="text-xl font-semibold tracking-tight">Marquee Setup</h1>
            <p class="text-xs text-muted-foreground">Step {{ step }} of 4</p>
          </div>
        </div>
        <div class="flex gap-1.5">
          <span
            v-for="n in 4"
            :key="n"
            class="h-2 w-8 rounded-full transition-colors"
            :class="n <= step ? 'bg-primary' : 'bg-muted'"
          />
        </div>
      </div>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-300"
      >
        <CircleCheck class="size-4" />
        {{ notice }}
      </div>

      <!-- STEP 1: Admin Account -->
      <Card v-if="step === 1">
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <ShieldPlus class="size-4" />
            Create Administrator Account
          </CardTitle>
          <CardDescription>
            Create your local admin account to secure Marquee. You can add OIDC, Plex, Jellyfin, or
            Forward-Auth afterwards in Settings.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form class="space-y-4" @submit.prevent="submitAdmin">
            <div class="space-y-1.5">
              <Label for="setup-username">Username</Label>
              <Input id="setup-username" v-model="username" placeholder="admin" required />
            </div>
            <div class="space-y-1.5">
              <Label for="setup-email">Email <span class="text-muted-foreground">(optional)</span></Label>
              <Input id="setup-email" v-model="email" type="email" placeholder="admin@example.com" />
            </div>
            <div class="grid gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="setup-password">Password</Label>
                <Input
                  id="setup-password"
                  v-model="password"
                  type="password"
                  placeholder="Min 8 characters"
                  minlength="8"
                  required
                />
              </div>
              <div class="space-y-1.5">
                <Label for="setup-confirm">Confirm Password</Label>
                <Input
                  id="setup-confirm"
                  v-model="confirmPassword"
                  type="password"
                  minlength="8"
                  required
                />
              </div>
            </div>
            <Button type="submit" class="w-full" :disabled="submitting">
              {{ submitting ? 'Creating Admin…' : 'Create Admin & Continue' }}
            </Button>
          </form>
        </CardContent>
      </Card>

      <!-- STEP 2: TMDB Metadata -->
      <Card v-else-if="step === 2">
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <KeyRound class="size-4" />
            Metadata Provider (TMDB)
          </CardTitle>
          <CardDescription>
            Optional: add a free TMDB API key (v3 key or v4 Read Access Token) to fetch posters,
            overviews, and unify 1080p/4K versions automatically. Encrypted at rest.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="space-y-1.5">
            <Label for="tmdb-key">TMDB API Key / Read Access Token</Label>
            <Input
              id="tmdb-key"
              v-model="tmdbKey"
              type="password"
              placeholder="Paste your TMDB key or skip for now"
            />
          </div>
          <div class="flex flex-wrap justify-between gap-2">
            <Button variant="ghost" @click="step = 3">Skip for now</Button>
            <div class="flex gap-2">
              <Button variant="outline" :disabled="!tmdbKey.trim() || testingTmdb" @click="testTmdb">
                {{ testingTmdb ? 'Testing…' : 'Test Key' }}
              </Button>
              <Button @click="saveTmdbAndContinue">Continue</Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- STEP 3: Libraries & Root Folders -->
      <Card v-else-if="step === 3">
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <FolderPlus class="size-4" />
            Define Your Libraries &amp; Root Folders
          </CardTitle>
          <CardDescription>
            Add your media libraries (Movies, 4K Movies, TV Shows, Anime, Music, etc.) and pick
            their mounted folders. Scanning is strictly read-only.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div v-if="libraries.length > 0" class="divide-y rounded-md border text-sm">
            <div
              v-for="lib in libraries"
              :key="lib.id"
              class="flex items-center justify-between px-3 py-2"
            >
              <div>
                <div class="flex items-center gap-2 font-medium">
                  {{ lib.name }}
                  <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                  <Badge variant="outline" class="text-[10px]">{{ lib.default_tier }}</Badge>
                </div>
                <div class="font-mono text-xs text-muted-foreground">
                  {{ lib.root_folders.map((r) => r.path).join(', ') || 'No folder attached yet' }}
                </div>
              </div>
              <Button size="icon" variant="ghost" @click="removeLibrary(lib.id)">
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>

          <div class="grid gap-3 sm:grid-cols-3">
            <div class="space-y-1">
              <Label>Type</Label>
              <select
                v-model="libType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
                @change="onTypeChange"
              >
                <option v-for="p in mediaTypePresets" :key="p.value" :value="p.value">
                  {{ p.label }}
                </option>
              </select>
            </div>
            <div class="space-y-1">
              <Label>Library Name</Label>
              <Input v-model="libName" placeholder="e.g. 4K Movies" />
            </div>
            <div class="space-y-1">
              <Label>Default Tier</Label>
              <Input v-model="libTier" placeholder="1080p / 4K / Lossless" />
            </div>
          </div>

          <div class="space-y-1.5">
            <Label>Root Folder Path</Label>
            <div class="flex gap-2">
              <Input
                v-model="libPath"
                placeholder="/data/media/movies"
                class="font-mono text-xs"
              />
              <Button type="button" variant="outline" size="sm" @click="showBrowser = !showBrowser">
                Browse
              </Button>
              <Button type="button" size="sm" @click="addLibrary">
                <Plus class="size-3.5" />
                Add
              </Button>
            </div>
          </div>

          <FolderBrowser
            v-if="showBrowser"
            :initial-path="libPath || '/'"
            @select="(p) => { libPath = p; showBrowser = false }"
            @cancel="showBrowser = false"
          />

          <div class="flex justify-between pt-2">
            <Button variant="ghost" @click="finishWizard">Skip &amp; Go to Home</Button>
            <Button @click="step = 4">Continue</Button>
          </div>
        </CardContent>
      </Card>

      <!-- STEP 4: Read-Only Scan & Finish -->
      <Card v-else>
        <CardHeader>
          <CardTitle>Ready to Scan Your Libraries</CardTitle>
          <CardDescription>
            Kick off an initial read-only scan of your {{ libraries.length }} configured
            {{ libraries.length === 1 ? 'library' : 'libraries' }}, or jump straight to Home.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div
            v-if="scanResult"
            class="rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
          >
            Discovered <strong>{{ scanResult.items_discovered }}</strong> title(s) and indexed
            <strong>{{ scanResult.files_indexed }}</strong> video file(s)
            <span v-if="scanResult.tmdb_enriched > 0">
              ({{ scanResult.tmdb_enriched }} matched with TMDB)
            </span>.
          </div>

          <div class="flex justify-between gap-2">
            <Button
              v-if="libraries.length > 0"
              variant="outline"
              :disabled="scanning"
              @click="runInitialScan"
            >
              <Play class="size-3.5" />
              {{ scanning ? 'Scanning (Read-Only)…' : 'Run Read-Only Scan' }}
            </Button>
            <Button class="ml-auto" @click="finishWizard">Enter Marquee</Button>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>
