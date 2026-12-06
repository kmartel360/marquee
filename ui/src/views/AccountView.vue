<script setup lang="ts">
import { Palette, ShieldCheck, User } from 'lucide-vue-next'
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { useAuthStore } from '@/stores/auth'
import AppearanceSettings from '@/views/settings/AppearanceSettings.vue'

const auth = useAuthStore()
const route = useRoute()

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
      return 'Session Cookie'
    case 'forward_auth':
      return 'Reverse Proxy Forward-Auth'
    case 'api_key':
      return 'API Key'
    default:
      return auth.user?.auth_method ?? '—'
  }
})
</script>

<template>
  <AppShell :title="activeTab === 'appearance' ? 'Account · Appearance' : 'Account · Profile'">
    <div class="mx-auto max-w-5xl space-y-6">
      <!-- Account Header -->
      <div class="flex flex-wrap items-center justify-between gap-4 border-b pb-5">
        <div class="flex items-center gap-3.5">
          <div
            class="flex size-12 shrink-0 items-center justify-center rounded-full border bg-primary/15 text-sm font-semibold text-primary"
          >
            {{ userInitials }}
          </div>
          <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="truncate text-xl font-semibold tracking-tight">
                {{ auth.user?.username ?? 'Account' }}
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
            <p class="mt-0.5 text-sm text-muted-foreground">
              {{ auth.user?.email || 'Manage your personal profile and display preferences.' }}
            </p>
          </div>
        </div>
      </div>

      <!-- Tabs -->
      <div class="flex items-center gap-1 border-b">
        <RouterLink
          to="/account/profile"
          class="inline-flex items-center gap-2 border-b-2 px-3.5 py-2 text-sm font-medium transition-colors"
          :class="
            activeTab === 'profile'
              ? 'border-primary text-foreground'
              : 'border-transparent text-muted-foreground hover:text-foreground'
          "
        >
          <User class="size-4" />
          Profile
        </RouterLink>
        <RouterLink
          to="/account/appearance"
          class="inline-flex items-center gap-2 border-b-2 px-3.5 py-2 text-sm font-medium transition-colors"
          :class="
            activeTab === 'appearance'
              ? 'border-primary text-foreground'
              : 'border-transparent text-muted-foreground hover:text-foreground'
          "
        >
          <Palette class="size-4" />
          Appearance
        </RouterLink>
      </div>

      <!-- Profile Tab -->
      <div v-if="activeTab === 'profile'" class="space-y-6">
        <Card>
          <CardHeader>
            <CardTitle class="text-base">Account Details</CardTitle>
            <CardDescription>
              Your identity and access summary in Marquee. Personal preferences are saved to your account and follow you across devices.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <dl class="grid gap-4 sm:grid-cols-2">
              <div class="rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">Username</dt>
                <dd class="mt-1 text-sm font-medium">{{ auth.user?.username ?? '—' }}</dd>
              </div>
              <div class="rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">Email</dt>
                <dd class="mt-1 text-sm font-medium">{{ auth.user?.email || 'Not set' }}</dd>
              </div>
              <div class="rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">Sign-in Method</dt>
                <dd class="mt-1 flex items-center gap-1.5 text-sm font-medium">
                  <ShieldCheck class="size-4 text-emerald-400" />
                  {{ authMethodLabel }}
                </dd>
              </div>
              <div class="rounded-lg border bg-background/50 p-3.5">
                <dt class="text-xs font-medium text-muted-foreground">Assigned Roles</dt>
                <dd class="mt-1.5 flex flex-wrap gap-1.5">
                  <Badge
                    v-for="role in auth.user?.roles ?? []"
                    :key="role"
                    variant="secondary"
                    class="text-xs"
                  >
                    {{ role }}
                  </Badge>
                  <span v-if="!auth.user?.roles?.length" class="text-sm text-muted-foreground">None</span>
                </dd>
              </div>
            </dl>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle class="text-base">Permissions</CardTitle>
            <CardDescription>
              Effective permissions granted by your assigned roles and any per-user overrides.
            </CardDescription>
          </CardHeader>
          <CardContent>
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
            <p v-else class="text-sm text-muted-foreground">No permissions assigned.</p>
          </CardContent>
        </Card>
      </div>

      <!-- Appearance Tab -->
      <AppearanceSettings v-else />
    </div>
  </AppShell>
</template>
