<script setup lang="ts">
import { CircleCheck, KeyRound, Palette, Save, ShieldCheck, User } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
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
