<script setup lang="ts">
import { CircleCheck, ExternalLink, KeyRound, Link2, LoaderCircle, Palette, Save, ShieldCheck, Unlink, User, X } from 'lucide-vue-next'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch } from '@/lib/api'
import { type AuthUser, useAuthStore } from '@/stores/auth'
import AppearanceSettings from '@/views/settings/AppearanceSettings.vue'

const { t } = useI18n()
const auth = useAuthStore()
const route = useRoute()

const emailInput = ref(auth.user?.email ?? '')
const currentPassword = ref('')
const newPassword = ref('')
const confirmPassword = ref('')
const savingProfile = ref(false)
const profileNotice = ref<string | null>(null)
const profileError = ref<string | null>(null)

interface LinkedIdentity {
  id: string
  provider: string
  subject: string
  username: string | null
  email: string | null
  thumb: string | null
  created_at: string
}

const linkedIdentities = ref<LinkedIdentity[]>([])
const loadingIdentities = ref(false)
const linkNotice = ref<string | null>(null)
const linkError = ref<string | null>(null)
const plexLinking = ref(false)
const plexAuthUrl = ref<string | null>(null)
const plexPopupBlocked = ref(false)
const unlinkingPlex = ref(false)

let plexTimer: ReturnType<typeof setInterval> | null = null
let plexPollInFlight = false
let unmounted = false

const linkedPlex = computed(() => linkedIdentities.value.find((i) => i.provider === 'plex') ?? null)
const showConnectedAccounts = computed(
  () =>
    auth.user?.auth_method !== 'api_key' &&
    (auth.providers.plex.enabled || Boolean(linkedPlex.value)),
)

function stopPlexLinkPolling() {
  if (plexTimer) {
    clearInterval(plexTimer)
    plexTimer = null
  }
  plexLinking.value = false
  plexPollInFlight = false
  plexAuthUrl.value = null
  plexPopupBlocked.value = false
}

async function loadIdentities() {
  if (auth.user?.auth_method === 'api_key') return
  loadingIdentities.value = true
  try {
    linkedIdentities.value = await apiFetch<LinkedIdentity[]>('/api/v1/auth/identities')
  } catch {
    // Non-fatal: keep existing list
  } finally {
    loadingIdentities.value = false
  }
}

async function startPlexLink() {
  linkError.value = null
  linkNotice.value = null
  stopPlexLinkPolling()
  plexLinking.value = true
  try {
    const pin = await apiFetch<{ pin_id: number; code: string; auth_url: string }>(
      '/api/v1/auth/plex/link/pin',
      { method: 'POST' },
    )
    if (unmounted) return
    plexAuthUrl.value = pin.auth_url
    const popup = window.open(pin.auth_url, 'marquee_plex_link', 'width=720,height=780')
    plexPopupBlocked.value = !popup

    const startedAt = Date.now()
    plexTimer = setInterval(async () => {
      if (unmounted || plexPollInFlight) return
      if (Date.now() - startedAt > 180_000) {
        stopPlexLinkPolling()
        linkError.value = t('account.plexTimedOut')
        return
      }
      plexPollInFlight = true
      try {
        const res = await apiFetch<{ pending: boolean; identity?: LinkedIdentity }>(
          '/api/v1/auth/plex/link/callback',
          {
            method: 'POST',
            body: JSON.stringify({ pin_id: pin.pin_id, code: pin.code }),
          },
        )
        if (!res.pending && res.identity) {
          stopPlexLinkPolling()
          if (popup && !popup.closed) popup.close()
          linkedIdentities.value = [
            ...linkedIdentities.value.filter((i) => i.provider !== 'plex'),
            res.identity,
          ]
          linkNotice.value = t('account.plexLinkedNotice')
        }
      } catch (err) {
        stopPlexLinkPolling()
        linkError.value =
          err instanceof ApiError
            ? formatApiError(err, 'account.plexLinkFailed')
            : t('account.plexLinkFailed')
      } finally {
        plexPollInFlight = false
      }
    }, 2000)
  } catch (err) {
    stopPlexLinkPolling()
    linkError.value =
      err instanceof ApiError
        ? formatApiError(err, 'account.plexLinkFailed')
        : t('account.plexLinkFailed')
  }
}

async function unlinkPlex() {
  linkError.value = null
  linkNotice.value = null
  unlinkingPlex.value = true
  try {
    await apiFetch('/api/v1/auth/identities/plex', { method: 'DELETE' })
    linkedIdentities.value = linkedIdentities.value.filter((i) => i.provider !== 'plex')
    linkNotice.value = t('account.plexUnlinkedNotice')
  } catch (err) {
    linkError.value =
      err instanceof ApiError
        ? formatApiError(err, 'account.plexUnlinkFailed')
        : t('account.plexUnlinkFailed')
  } finally {
    unlinkingPlex.value = false
  }
}

onMounted(() => {
  void loadIdentities()
})

onUnmounted(() => {
  unmounted = true
  stopPlexLinkPolling()
})

watch(
  () => auth.user?.email,
  (next) => {
    emailInput.value = next ?? ''
  },
)

async function saveProfile() {
  profileError.value = null
  profileNotice.value = null
  if (newPassword.value && newPassword.value !== confirmPassword.value) {
    profileError.value = t('account.passwordsMismatch')
    return
  }
  savingProfile.value = true
  try {
    const updated = await apiFetch<AuthUser>('/api/v1/auth/me', {
      method: 'PATCH',
      body: JSON.stringify({
        email: emailInput.value.trim(),
        current_password: currentPassword.value || undefined,
        new_password: newPassword.value || undefined,
      }),
    })
    auth.user = updated
    currentPassword.value = ''
    newPassword.value = ''
    confirmPassword.value = ''
    profileNotice.value = t('account.profileUpdated')
  } catch (err) {
    profileError.value = err instanceof ApiError ? formatApiError(err, 'account.updateProfileFailed') : t('account.updateProfileFailed')
  } finally {
    savingProfile.value = false
  }
}

const activeTab = computed<'profile' | 'appearance'>(() =>
  route.path.endsWith('/appearance') ? 'appearance' : 'profile',
)

const userInitials = computed(() => {
  const name = auth.user?.username?.trim() || '?'
  return name.slice(0, 2).toUpperCase()
})

const authMethodLabel = computed(() => {
  switch (auth.user?.auth_method) {
    case 'session':
      return t('account.authMethods.session')
    case 'forward_auth':
      return t('account.authMethods.forwardAuth')
    case 'api_key':
      return t('account.authMethods.apiKey')
    default:
      return auth.user?.auth_method ?? '—'
  }
})
</script>

<template>
  <div class="mx-auto max-w-5xl space-y-6">
      <!-- Account Header -->
      <div class="flex flex-wrap items-center justify-between gap-4 border-b pb-5">
        <div class="flex min-w-0 items-center gap-3.5">
          <div
            class="flex size-12 shrink-0 items-center justify-center rounded-full border bg-primary/15 text-sm font-semibold text-primary"
          >
            {{ userInitials }}
          </div>
          <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="truncate text-xl font-semibold tracking-tight">
                {{ auth.user?.username ?? t('account.titleFallback') }}
              </h1>
              <Badge
                v-for="role in auth.user?.roles ?? []"
                :key="role"
                variant="secondary"
                class="text-[11px]"
              >
                {{ role }}
              </Badge>
            </div>
            <p class="mt-0.5 break-all text-sm text-muted-foreground">
              {{ auth.user?.email || t('account.subtitleFallback') }}
            </p>
          </div>
        </div>
      </div>

      <!-- Tabs -->
      <div class="border-b border-border pb-3">
        <div class="scrollbar-none min-w-0 max-w-full overflow-x-auto">
          <nav
            :aria-label="t('account.sectionsAria')"
            class="flex w-max items-center gap-1.5 whitespace-nowrap pr-1"
          >
            <Button
              as-child
              size="sm"
              :variant="activeTab === 'profile' ? 'default' : 'ghost'"
              class="h-10 sm:h-8 shrink-0"
            >
              <RouterLink
                to="/account/profile"
                :aria-current="activeTab === 'profile' ? 'page' : undefined"
              >
                <User class="size-4 shrink-0" />
                {{ t('account.tabProfile') }}
              </RouterLink>
            </Button>
            <Button
              as-child
              size="sm"
              :variant="activeTab === 'appearance' ? 'default' : 'ghost'"
              class="h-10 sm:h-8 shrink-0"
            >
              <RouterLink
                to="/account/appearance"
                :aria-current="activeTab === 'appearance' ? 'page' : undefined"
              >
                <Palette class="size-4 shrink-0" />
                {{ t('account.tabAppearance') }}
              </RouterLink>
            </Button>
          </nav>
        </div>
      </div>

      <!-- Profile Tab -->
      <div v-if="activeTab === 'profile'" class="space-y-6">
        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="text-base">{{ t('account.detailsTitle') }}</CardTitle>
            <CardDescription>
              {{ t('account.detailsDescription') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <dl class="grid gap-4 sm:grid-cols-2">
              <div class="min-w-0 rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">{{ t('account.username') }}</dt>
                <dd class="mt-1 break-all text-sm font-medium">{{ auth.user?.username ?? '—' }}</dd>
              </div>
              <div class="min-w-0 rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">{{ t('account.email') }}</dt>
                <dd class="mt-1 break-all text-sm font-medium">{{ auth.user?.email || t('common.notSet') }}</dd>
              </div>
              <div class="min-w-0 rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">{{ t('account.signInMethod') }}</dt>
                <dd class="mt-1 flex items-center gap-1.5 text-sm font-medium">
                  <ShieldCheck class="size-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                  {{ authMethodLabel }}
                </dd>
              </div>
              <div class="rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">{{ t('account.assignedRoles') }}</dt>
                <dd class="mt-1.5 flex flex-wrap gap-1.5">
                  <Badge
                    v-for="role in auth.user?.roles ?? []"
                    :key="role"
                    variant="secondary"
                    class="text-xs"
                  >
                    {{ role }}
                  </Badge>
                  <span v-if="!auth.user?.roles?.length" class="text-sm text-muted-foreground">{{ t('common.none') }}</span>
                </dd>
              </div>
            </dl>
          </CardContent>
        </Card>

        <Card v-if="auth.user?.auth_method !== 'api_key'">
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex items-center gap-2 text-base">
              <KeyRound class="size-4" />
              {{ t('account.editProfileTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('account.editProfileDescription') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div
              v-if="profileNotice"
              role="status"
              class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-700 dark:text-emerald-300"
            >
              <CircleCheck class="size-4 shrink-0" />
              <span>{{ profileNotice }}</span>
            </div>
            <div
              v-if="profileError"
              role="alert"
              class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
            >
              {{ profileError }}
            </div>
            <form class="space-y-4" @submit.prevent="saveProfile">
              <div class="space-y-1.5 sm:max-w-md">
                <Label for="acct-email">{{ t('account.email') }}</Label>
                <Input
                  id="acct-email"
                  v-model="emailInput"
                  type="email"
                  class="text-base sm:text-sm"
                  :placeholder="t('account.emailPlaceholder')"
                />
              </div>
              <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
                <div class="space-y-1.5">
                  <Label for="acct-cur-pw">{{ t('account.currentPassword') }}</Label>
                  <Input
                    id="acct-cur-pw"
                    v-model="currentPassword"
                    type="password"
                    autocomplete="current-password"
                    class="text-base sm:text-sm"
                    :placeholder="t('account.currentPasswordPlaceholder')"
                  />
                </div>
                <div class="space-y-1.5">
                  <Label for="acct-new-pw">{{ t('account.newPassword') }}</Label>
                  <Input
                    id="acct-new-pw"
                    v-model="newPassword"
                    type="password"
                    autocomplete="new-password"
                    class="text-base sm:text-sm"
                    :placeholder="t('account.newPasswordPlaceholder')"
                  />
                </div>
                <div class="space-y-1.5">
                  <Label for="acct-confirm-pw">{{ t('account.confirmNewPassword') }}</Label>
                  <Input
                    id="acct-confirm-pw"
                    v-model="confirmPassword"
                    type="password"
                    autocomplete="new-password"
                    class="text-base sm:text-sm"
                    :placeholder="t('account.confirmNewPasswordPlaceholder')"
                  />
                </div>
              </div>
              <Button type="submit" size="sm" class="h-10 sm:h-8" :disabled="savingProfile">
                <Save class="size-3.5" />
                {{ savingProfile ? t('common.saving') : t('common.saveChanges') }}
              </Button>
            </form>
          </CardContent>
        </Card>

        <Card v-if="showConnectedAccounts">
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex items-center gap-2 text-base">
              <Link2 class="size-4" />
              {{ t('account.connectedAccountsTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('account.connectedAccountsDescription') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div
              v-if="linkNotice"
              role="status"
              class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-700 dark:text-emerald-300"
            >
              <CircleCheck class="size-4 shrink-0" />
              <span>{{ linkNotice }}</span>
            </div>
            <div
              v-if="linkError"
              role="alert"
              class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
            >
              {{ linkError }}
            </div>

            <div class="rounded-lg border bg-background/50 p-4 space-y-3">
              <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                <div class="min-w-0 space-y-1">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-sm font-medium">{{ t('account.plexProviderName') }}</span>
                    <Badge
                      v-if="linkedPlex"
                      variant="secondary"
                      class="bg-emerald-500/15 text-emerald-700 dark:text-emerald-400 text-[11px]"
                    >
                      {{ t('account.linkedBadge') }}
                    </Badge>
                    <Badge v-else variant="outline" class="text-[11px]">
                      {{ t('account.notLinkedBadge') }}
                    </Badge>
                  </div>
                  <p v-if="linkedPlex" class="break-all text-xs text-muted-foreground">
                    {{ linkedPlex.username || linkedPlex.email || linkedPlex.subject }}
                    <span v-if="linkedPlex.username && linkedPlex.email"> · {{ linkedPlex.email }}</span>
                  </p>
                  <p v-else class="text-xs text-muted-foreground">
                    {{ t('account.plexNotLinkedDesc') }}
                  </p>
                </div>

                <div class="flex flex-wrap items-center gap-2 shrink-0">
                  <Button
                    v-if="linkedPlex"
                    type="button"
                    size="sm"
                    variant="outline"
                    class="h-10 sm:h-8"
                    :disabled="unlinkingPlex || loadingIdentities"
                    @click="unlinkPlex"
                  >
                    <Unlink class="size-3.5" />
                    {{ unlinkingPlex ? t('account.unlinking') : t('account.unlinkPlex') }}
                  </Button>
                  <template v-else-if="auth.providers.plex.enabled">
                    <Button
                      type="button"
                      size="sm"
                      class="h-10 sm:h-8"
                      :disabled="plexLinking || loadingIdentities"
                      @click="startPlexLink"
                    >
                      <LoaderCircle v-if="plexLinking" class="size-3.5 animate-spin" />
                      <Link2 v-else class="size-3.5" />
                      {{ plexLinking ? t('account.waitingForPlex') : t('account.linkPlex') }}
                    </Button>
                    <Button
                      v-if="plexLinking"
                      type="button"
                      size="sm"
                      variant="outline"
                      class="h-10 sm:h-8"
                      :aria-label="t('account.cancelPlexLink')"
                      @click="stopPlexLinkPolling"
                    >
                      <X class="size-3.5" />
                    </Button>
                  </template>
                </div>
              </div>

              <div
                v-if="plexLinking && plexAuthUrl"
                class="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300"
              >
                <span v-if="plexPopupBlocked">{{ t('account.plexPopupBlocked') }} </span>
                <span v-else>{{ t('account.plexWindowMissing') }} </span>
                <a
                  :href="plexAuthUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="inline-flex items-center gap-1 font-medium underline underline-offset-2"
                >
                  {{ t('account.openPlexAuth') }}
                  <ExternalLink class="size-3" />
                </a>
              </div>
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="text-base">{{ t('account.permissionsTitle') }}</CardTitle>
            <CardDescription>
              {{ t('account.permissionsDescription') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
            <div v-if="auth.user?.permissions?.length" class="flex flex-wrap gap-1.5">
              <Badge
                v-for="perm in auth.user.permissions"
                :key="perm"
                variant="outline"
                class="font-mono text-[11px]"
              >
                {{ perm }}
              </Badge>
            </div>
            <p v-else class="text-sm text-muted-foreground">{{ t('account.noPermissions') }}</p>
          </CardContent>
        </Card>
      </div>

      <!-- Appearance Tab -->
      <AppearanceSettings v-else />
  </div>
</template>
