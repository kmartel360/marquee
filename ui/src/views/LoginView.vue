<script setup lang="ts">
import { Clapperboard, ExternalLink, KeyRound, Lock, Tv } from 'lucide-vue-next'
import { computed, onBeforeUnmount, ref } from 'vue'
import { useRouter } from 'vue-router'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, getBasePath } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const router = useRouter()

const mode = ref<'local' | 'jellyfin'>('local')
const username = ref('')
const password = ref('')
const error = ref<string | null>(null)
const submitting = ref(false)
const plexPolling = ref(false)
let plexTimer: ReturnType<typeof setInterval> | null = null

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

onBeforeUnmount(() => {
  if (plexTimer) clearInterval(plexTimer)
})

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
  window.location.href = `${getBasePath()}/api/v1/auth/oidc/login`
}

async function startPlexLogin() {
  error.value = null
  plexPolling.value = true
  try {
    const pin = await auth.createPlexPin()
    window.open(pin.auth_url, '_blank', 'noopener,noreferrer')

    if (plexTimer) clearInterval(plexTimer)
    let attempts = 0
    plexTimer = setInterval(async () => {
      attempts += 1
      if (attempts > 45) {
        if (plexTimer) clearInterval(plexTimer)
        plexPolling.value = false
        error.value = 'Plex sign-in timed out. Please try again.'
        return
      }
      try {
        const done = await auth.pollPlexPin(pin.pin_id)
        if (done) {
          if (plexTimer) clearInterval(plexTimer)
          plexPolling.value = false
          await router.replace({ name: 'home' })
        }
      } catch (err) {
        // Back off quietly on transient rate-limit responses instead of aborting sign-in.
        if (err instanceof ApiError && err.status === 429) {
          return
        }
        if (plexTimer) clearInterval(plexTimer)
        plexPolling.value = false
        error.value = err instanceof ApiError ? err.displayMessage() : 'Plex sign-in failed'
      }
    }, 4000)
  } catch (err) {
    plexPolling.value = false
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to start Plex sign-in'
  }
}
</script>

<template>
  <div class="flex min-h-dvh flex-col items-center justify-center p-6">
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
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <Lock class="size-4" />
            {{ mode === 'jellyfin' ? `Sign in with ${jellyfinLabel}` : 'Sign In' }}
          </CardTitle>
          <CardDescription>
            {{
              mode === 'jellyfin'
                ? `Use your ${jellyfinLabel} server account credentials.`
                : 'Enter your account credentials or choose a sign-in provider.'
            }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div
            v-if="error"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
          >
            {{ error }}
          </div>

          <!-- Local or Jellyfin credentials form -->
          <form
            v-if="(mode === 'local' && auth.localLoginEnabled) || (mode === 'jellyfin' && auth.providers.jellyfin.enabled)"
            class="space-y-4"
            @submit.prevent="onSubmit"
          >
            <div class="space-y-2">
              <Label for="login-username">
                {{ mode === 'jellyfin' ? `${jellyfinLabel} Username` : 'Username or Email' }}
              </Label>
              <Input
                id="login-username"
                v-model="username"
                type="text"
                autocomplete="username"
                placeholder="admin"
                required
              />
            </div>

            <div class="space-y-2">
              <Label for="login-password">Password</Label>
              <Input
                id="login-password"
                v-model="password"
                type="password"
                autocomplete="current-password"
                required
              />
            </div>

            <Button type="submit" class="w-full" :disabled="submitting">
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
            <div v-if="auth.localLoginEnabled" class="relative py-1">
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
              class="w-full"
              @click="startOidcLogin"
            >
              <KeyRound class="size-4" />
              {{ auth.providers.oidc.button_label }}
            </Button>

            <Button
              v-if="auth.providers.plex.enabled"
              type="button"
              variant="outline"
              class="w-full"
              :disabled="plexPolling"
              @click="startPlexLogin"
            >
              <ExternalLink class="size-4" />
              {{ plexPolling ? 'Waiting for Plex authorization…' : 'Sign in with Plex' }}
            </Button>

            <Button
              v-if="auth.providers.jellyfin.enabled && (mode !== 'jellyfin' || auth.localLoginEnabled)"
              type="button"
              variant="outline"
              class="w-full"
              @click="mode = mode === 'jellyfin' ? 'local' : 'jellyfin'"
            >
              <Tv class="size-4" />
              {{
                mode === 'jellyfin'
                  ? 'Use Local Account Instead'
                  : `Sign in with ${jellyfinLabel}`
              }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>
