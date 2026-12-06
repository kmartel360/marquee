<script setup lang="ts">
import {
  Clapperboard,
  ExternalLink,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  RefreshCw,
  ShieldCheck,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, getBasePath } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const route = useRoute()
const router = useRouter()

const mode = ref<'local' | 'jellyfin'>('local')
const username = ref('')
const password = ref('')
const showPassword = ref(false)
const error = ref<string | null>(null)
const submitting = ref(false)
const retryingForwardAuth = ref(false)
const plexPolling = ref(false)
const plexAuthUrl = ref<string | null>(null)
const plexPopupBlocked = ref(false)

let plexTimer: ReturnType<typeof setInterval> | null = null
let plexPollInFlight = false
let unmounted = false

const jellyfinLabel = computed(() =>
  auth.providers.jellyfin.server_type === 'emby' ? 'Emby' : 'Jellyfin',
)

const hasExternalProviders = computed(
  () =>
    auth.providers.oidc.enabled ||
    auth.providers.plex.enabled ||
    auth.providers.jellyfin.enabled ||
    auth.providers.forward_auth.enabled,
)

const showCredentialsForm = computed(
  () =>
    (mode.value === 'local' && auth.localLoginEnabled) ||
    (mode.value === 'jellyfin' && auth.providers.jellyfin.enabled),
)

// Auto-select Jellyfin/Emby credentials form when local login is disabled.
watch(
  () => [auth.localLoginEnabled, auth.providers.jellyfin.enabled] as const,
  ([localEnabled, jfEnabled]) => {
    if (!localEnabled && jfEnabled) {
      mode.value = 'jellyfin'
    } else if (localEnabled && !jfEnabled) {
      mode.value = 'local'
    }
  },
  { immediate: true },
)

onMounted(() => {
  const queryError = route.query.error
  if (typeof queryError === 'string' && queryError.trim()) {
    error.value = queryError.trim()
    // Strip the error query parameter so refreshing does not re-display a stale error.
    const nextQuery = { ...route.query }
    delete nextQuery.error
    void router.replace({ query: nextQuery }).catch(() => null)
  }
})

function stopPlexPolling() {
  if (plexTimer) {
    clearInterval(plexTimer)
    plexTimer = null
  }
  plexPolling.value = false
  plexPollInFlight = false
  plexAuthUrl.value = null
  plexPopupBlocked.value = false
}

onBeforeUnmount(() => {
  unmounted = true
  stopPlexPolling()
})

function switchMode(next: 'local' | 'jellyfin') {
  mode.value = next
  error.value = null
  username.value = ''
  password.value = ''
  showPassword.value = false
}

async function onSubmit() {
  error.value = null
  submitting.value = true
  try {
    if (mode.value === 'jellyfin') {
      await auth.loginJellyfin(username.value, password.value)
    } else {
      await auth.login(username.value, password.value)
    }
    await router.replace({ name: 'home' })
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Unable to sign in'
  } finally {
    submitting.value = false
  }
}

function startOidcLogin() {
  error.value = null
  window.location.href = `${getBasePath()}/api/v1/auth/oidc/login`
}

async function retryForwardAuth() {
  error.value = null
  retryingForwardAuth.value = true
  try {
    await auth.bootstrap()
    if (auth.user) {
      await router.replace({ name: 'home' })
      return
    }
    error.value =
      'Forward-Auth identity headers were not detected. Ensure you are accessing Marquee through your configured reverse proxy.'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Forward-Auth check failed'
  } finally {
    retryingForwardAuth.value = false
  }
}

async function startPlexLogin() {
  error.value = null
  stopPlexPolling()
  plexPolling.value = true
  try {
    const pin = await auth.createPlexPin()
    if (unmounted) return

    plexAuthUrl.value = pin.auth_url
    const popup = window.open(pin.auth_url, '_blank', 'noopener,noreferrer')
    plexPopupBlocked.value = !popup

    let attempts = 0
    plexTimer = setInterval(async () => {
      if (unmounted || plexPollInFlight) return
      attempts += 1
      if (attempts > 45) {
        stopPlexPolling()
        error.value = 'Plex sign-in timed out. Please try again.'
        return
      }
      plexPollInFlight = true
      try {
        const done = await auth.pollPlexPin(pin.pin_id, pin.code)
        if (unmounted) return
        if (done) {
          stopPlexPolling()
          await router.replace({ name: 'home' })
        }
      } catch (err) {
        if (unmounted) return
        // Back off quietly on transient rate-limit responses instead of aborting sign-in.
        if (err instanceof ApiError && err.status === 429) {
          return
        }
        stopPlexPolling()
        error.value = err instanceof ApiError ? err.displayMessage() : 'Plex sign-in failed'
      } finally {
        plexPollInFlight = false
      }
    }, 4000)
  } catch (err) {
    if (unmounted) return
    stopPlexPolling()
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to start Plex sign-in'
  }
}
</script>

<template>
  <div class="flex min-h-dvh flex-col items-center justify-center p-4 sm:p-6">
    <div class="w-full max-w-sm space-y-6">
      <div class="flex items-center justify-center gap-3">
        <div class="flex size-10 items-center justify-center rounded-lg border bg-card shadow-xs">
          <Clapperboard class="size-5 text-foreground" />
        </div>
        <div>
          <h1 class="text-xl font-semibold tracking-tight">Marquee</h1>
          <p class="text-xs text-muted-foreground">Sign in to continue</p>
        </div>
      </div>

      <Card>
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2">
            <Lock class="size-4" />
            {{ mode === 'jellyfin' ? `Sign in with ${jellyfinLabel}` : 'Sign In' }}
          </CardTitle>
          <CardDescription>
            {{
              mode === 'jellyfin'
                ? `Use your ${jellyfinLabel} server account credentials.`
                : showCredentialsForm
                  ? 'Enter your account credentials or choose a sign-in provider.'
                  : 'Choose a sign-in provider to continue.'
            }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-if="error"
            role="alert"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
          >
            {{ error }}
          </div>

          <!-- Local or Jellyfin credentials form -->
          <form v-if="showCredentialsForm" class="space-y-4" @submit.prevent="onSubmit">
            <div class="space-y-2">
              <Label for="login-username">
                {{ mode === 'jellyfin' ? `${jellyfinLabel} Username` : 'Username or Email' }}
              </Label>
              <Input
                id="login-username"
                v-model="username"
                type="text"
                autocomplete="username"
                class="text-base sm:text-sm"
                placeholder="admin"
                required
              />
            </div>

            <div class="space-y-2">
              <Label for="login-password">Password</Label>
              <div class="relative">
                <Input
                  id="login-password"
                  v-model="password"
                  :type="showPassword ? 'text' : 'password'"
                  autocomplete="current-password"
                  class="pr-10 text-base sm:text-sm"
                  required
                />
                <button
                  type="button"
                  class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                  :aria-label="showPassword ? 'Hide password' : 'Show password'"
                  @click="showPassword = !showPassword"
                >
                  <EyeOff v-if="showPassword" class="size-4" />
                  <Eye v-else class="size-4" />
                </button>
              </div>
            </div>

            <Button type="submit" class="h-10 w-full sm:h-9" :disabled="submitting">
              {{ submitting ? 'Signing in…' : 'Sign In' }}
            </Button>
          </form>

          <div
            v-else-if="!hasExternalProviders"
            class="rounded-md border border-border bg-muted/40 p-3 text-sm text-muted-foreground"
          >
            Local password login is disabled. Run
            <code class="font-mono text-xs text-foreground">marquee reset-auth</code> to recover.
          </div>

          <!-- External provider buttons -->
          <div v-if="hasExternalProviders" class="space-y-2.5 pt-1">
            <div v-if="showCredentialsForm" class="relative py-1">
              <div class="absolute inset-0 flex items-center">
                <span class="w-full border-t" />
              </div>
              <div class="relative flex justify-center text-xs uppercase">
                <span class="bg-card px-2 text-muted-foreground">Or continue with</span>
              </div>
            </div>

            <Button
              v-if="auth.providers.oidc.enabled"
              type="button"
              variant="outline"
              class="h-10 w-full sm:h-9"
              @click="startOidcLogin"
            >
              <KeyRound class="size-4" />
              {{ auth.providers.oidc.button_label }}
            </Button>

            <div v-if="auth.providers.plex.enabled" class="space-y-2">
              <div class="flex items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  class="h-10 min-w-0 flex-1 sm:h-9"
                  :disabled="plexPolling"
                  @click="startPlexLogin"
                >
                  <ExternalLink class="size-4 shrink-0" />
                  <span class="truncate">
                    {{ plexPolling ? 'Waiting for Plex…' : 'Sign in with Plex' }}
                  </span>
                </Button>
                <Button
                  v-if="plexPolling"
                  type="button"
                  variant="ghost"
                  size="icon"
                  class="size-10 shrink-0 sm:size-9"
                  aria-label="Cancel Plex sign-in"
                  @click="stopPlexPolling"
                >
                  <X class="size-4" />
                </Button>
              </div>
              <div
                v-if="plexPolling && plexAuthUrl"
                class="rounded-md border bg-muted/40 p-2.5 text-xs text-muted-foreground"
              >
                <span v-if="plexPopupBlocked">Popup blocked by your browser. </span>
                <span v-else>Didn't see the Plex window? </span>
                <a
                  :href="plexAuthUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="font-medium text-primary underline underline-offset-2"
                >
                  Open Plex authorization
                </a>
              </div>
            </div>

            <Button
              v-if="auth.providers.jellyfin.enabled && (mode !== 'jellyfin' || auth.localLoginEnabled)"
              type="button"
              variant="outline"
              class="h-10 w-full sm:h-9"
              @click="switchMode(mode === 'jellyfin' ? 'local' : 'jellyfin')"
            >
              <Tv class="size-4" />
              {{
                mode === 'jellyfin'
                  ? 'Use Local Account Instead'
                  : `Sign in with ${jellyfinLabel}`
              }}
            </Button>

            <div
              v-if="auth.providers.forward_auth.enabled"
              class="space-y-2 rounded-md border bg-muted/30 p-3 text-xs text-muted-foreground"
            >
              <div class="flex items-center gap-2 font-medium text-foreground">
                <ShieldCheck class="size-4 shrink-0 text-muted-foreground" />
                Forward-Auth Enabled
              </div>
              <p>
                Access Marquee through your reverse proxy to sign in automatically, or retry if your proxy session was just refreshed.
              </p>
              <Button
                type="button"
                variant="outline"
                size="sm"
                class="h-10 w-full sm:h-8"
                :disabled="retryingForwardAuth"
                @click="retryForwardAuth"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': retryingForwardAuth }" />
                {{ retryingForwardAuth ? 'Checking Proxy Session…' : 'Retry Forward-Auth' }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>
