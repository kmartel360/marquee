<script setup lang="ts">
import {
  Activity,
  FileCode2,
  FolderKanban,
  KeyRound,
  Lock,
  Radio,
  Server,
  SlidersHorizontal,
  Users,
} from 'lucide-vue-next'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'

const route = useRoute()

const tabs = [
  { to: '/settings/general', label: 'General & Proxy', icon: Server },
  { to: '/settings/libraries', label: 'Libraries', icon: FolderKanban },
  { to: '/settings/media-management', label: 'Media Management', icon: FileCode2 },
  { to: '/settings/quality', label: 'Quality & Formats', icon: SlidersHorizontal },
  { to: '/settings/indexers', label: 'Indexers', icon: Radio },
  { to: '/settings/auth', label: 'Authentication', icon: KeyRound },
  { to: '/settings/iam', label: 'Users & Roles', icon: Users },
  { to: '/settings/security', label: 'Security & Audit', icon: Lock },
  { to: '/settings/system', label: 'System & Diagnostics', icon: Activity },
]
</script>

<template>
  <AppShell title="Settings">
    <div class="mx-auto max-w-5xl space-y-6">
      <div class="flex flex-wrap gap-1.5 border-b pb-3">
        <RouterLink
          v-for="tab in tabs"
          :key="tab.to"
          :to="tab.to"
          class="inline-flex items-center gap-2 rounded-md px-3 py-1.5 text-sm font-medium transition-colors"
          :class="
            route.path === tab.to
              ? 'bg-primary text-primary-foreground'
              : 'text-muted-foreground hover:bg-accent hover:text-foreground'
          "
        >
          <component :is="tab.icon" class="size-4" />
          {{ tab.label }}
        </RouterLink>
      </div>

      <RouterView />
    </div>
  </AppShell>
</template>
