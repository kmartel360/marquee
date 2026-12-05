<script setup lang="ts">
import {
  BookOpen,
  Clapperboard,
  Download,
  Film,
  Headphones,
  LayoutDashboard,
  LogOut,
  Moon,
  Music,
  Settings,
  ShieldCheck,
  Sparkles,
  Sun,
  Tv,
} from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import GlobalSearch from '@/components/GlobalSearch.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { apiFetch } from '@/lib/api'
import { useAppearanceStore } from '@/stores/appearance'
import { useAuthStore } from '@/stores/auth'

interface SidebarLibrary {
  id: string
  name: string
  media_type: string
}

defineProps<{
  title: string
}>()

const appearance = useAppearanceStore()
const auth = useAuthStore()
const route = useRoute()
const router = useRouter()
const libraries = ref<SidebarLibrary[]>([])

onMounted(async () => {
  try {
    libraries.value = await apiFetch<SidebarLibrary[]>('/api/v1/libraries')
  } catch {
    // Sidebar gracefully degrades if user lacks library.view
  }
})

function iconForType(t: string) {
  switch (t) {
    case 'movies':
      return Film
    case 'tv':
      return Tv
    case 'anime':
      return Sparkles
    case 'music':
      return Music
    case 'audiobooks':
      return Headphones
    case 'books':
      return BookOpen
    default:
      return Film
  }
}

async function handleLogout() {
  await auth.logout()
  await router.replace({ name: 'login' })
}
</script>

<template>
  <div class="flex min-h-screen bg-background text-foreground">
    <!-- Sidebar -->
    <aside class="hidden w-60 shrink-0 flex-col border-r bg-card/50 md:flex">
      <div class="flex h-14 items-center gap-2.5 border-b px-4">
        <slot name="sidebar-header">
          <div class="flex size-8 items-center justify-center rounded-md border bg-card">
            <Clapperboard class="size-4" />
          </div>
          <span class="font-semibold tracking-tight">Marquee</span>
        </slot>
      </div>

      <nav class="flex-1 space-y-1 overflow-y-auto p-3">
        <slot name="sidebar-nav">
          <RouterLink
            to="/"
            class="flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors"
            :class="
              route.path === '/'
                ? 'bg-accent text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            <LayoutDashboard class="size-4" />
            Dashboard
          </RouterLink>

          <div v-if="libraries.length > 0" class="pt-3">
            <p class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Libraries
            </p>
            <RouterLink
              v-for="lib in libraries"
              :key="lib.id"
              :to="`/library/${lib.id}`"
              class="flex items-center gap-2.5 rounded-md px-3 py-1.5 text-sm transition-colors"
              :class="
                route.path === `/library/${lib.id}`
                  ? 'bg-accent text-accent-foreground font-medium'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
              "
            >
              <component :is="iconForType(lib.media_type)" class="size-4 shrink-0" />
              <span class="truncate">{{ lib.name }}</span>
            </RouterLink>
          </div>

          <div class="pt-3">
            <p class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Activity
            </p>
            <RouterLink
              to="/queue"
              class="flex items-center gap-2.5 rounded-md px-3 py-1.5 text-sm transition-colors"
              :class="
                route.path === '/queue'
                  ? 'bg-accent text-accent-foreground font-medium'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
              "
            >
              <Download class="size-4 shrink-0" />
              <span>Downloads &amp; Queue</span>
            </RouterLink>
          </div>

          <div class="pt-3">
            <RouterLink
              to="/settings/general"
              class="flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors"
              :class="
                route.path.startsWith('/settings')
                  ? 'bg-accent text-accent-foreground'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
              "
            >
              <Settings class="size-4" />
              Settings
            </RouterLink>
          </div>
        </slot>
      </nav>

      <div class="border-t p-3">
        <div class="flex items-center justify-between gap-2 rounded-md bg-background/60 px-3 py-2">
          <div class="min-w-0">
            <p class="truncate text-sm font-medium">{{ auth.user?.username }}</p>
            <div class="mt-0.5 flex flex-wrap gap-1">
              <Badge
                v-for="role in auth.user?.roles ?? []"
                :key="role"
                variant="secondary"
                class="text-[10px]"
              >
                {{ role }}
              </Badge>
            </div>
          </div>
          <Button variant="ghost" size="icon" title="Sign out" @click="handleLogout">
            <LogOut class="size-4" />
          </Button>
        </div>
      </div>
    </aside>

    <!-- Main shell -->
    <div class="flex min-w-0 flex-1 flex-col">
      <header class="sticky top-0 z-30 flex h-14 items-center justify-between gap-4 border-b bg-background/95 px-4 backdrop-blur-xs md:px-6">
        <span class="hidden shrink-0 text-sm font-medium sm:inline">{{ title }}</span>
        <div class="flex min-w-0 flex-1 justify-center">
          <GlobalSearch />
        </div>
        <div class="flex shrink-0 items-center gap-2">
          <div class="hidden items-center gap-1.5 text-xs text-muted-foreground lg:flex">
            <ShieldCheck class="size-3.5 text-emerald-400" />
            <span>{{ auth.user?.username }}</span>
          </div>
          <Button
            variant="ghost"
            size="icon"
            class="size-8"
            :title="appearance.resolvedDark ? 'Switch to light mode' : 'Switch to dark mode'"
            :aria-label="appearance.resolvedDark ? 'Switch to light mode' : 'Switch to dark mode'"
            @click="appearance.toggleColorMode()"
          >
            <Sun v-if="appearance.resolvedDark" class="size-4" />
            <Moon v-else class="size-4" />
          </Button>
          <Button variant="outline" size="sm" @click="handleLogout">
            <LogOut class="size-3.5" />
            <span class="hidden sm:inline">Sign Out</span>
          </Button>
        </div>
      </header>

      <main class="flex-1 p-6">
        <slot />
      </main>
    </div>
  </div>
</template>
