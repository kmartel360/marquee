<script setup lang="ts">
import {
  BookOpen,
  ChevronDown,
  Clapperboard,
  Download,
  Film,
  Headphones,
  Layers,
  LayoutDashboard,
  LogOut,
  Menu,
  Moon,
  Music,
  Palette,
  Settings,
  Sparkles,
  Sun,
  Tv,
  User,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import GlobalSearch from '@/components/GlobalSearch.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { apiFetch, getBasePath } from '@/lib/api'
import { useAppearanceStore } from '@/stores/appearance'
import { useAuthStore } from '@/stores/auth'

interface SidebarLibrary {
  id: string
  name: string
  media_type: string
}

interface SidebarVirtualLibrary {
  id: string
  name: string
  media_type: string
  enabled: boolean
}

interface SidebarQueueItem {
  status: string
  progress_pct: number
  download_speed_bps?: number
}

interface SidebarQueueResponse {
  items: SidebarQueueItem[]
}

function isCompletedQueueItem(item: SidebarQueueItem): boolean {
  const s = item.status.toLowerCase()
  return (
    s === 'completed' ||
    s === 'seeding' ||
    s === 'complete' ||
    (item.progress_pct >= 100 && s !== 'failed' && s !== 'error')
  )
}

defineProps<{
  title: string
}>()

const appearance = useAppearanceStore()
const auth = useAuthStore()
const route = useRoute()
const router = useRouter()
const libraries = ref<SidebarLibrary[]>([])
const virtualLibraries = ref<SidebarVirtualLibrary[]>([])
const activeQueueCount = ref(0)
const isActivelyDownloading = ref(false)
const hasFailedQueueItem = ref(false)
const mobileNavOpen = ref(false)
const userMenuOpen = ref(false)
const userMenuRef = ref<HTMLElement | null>(null)
let queueEventSource: EventSource | null = null
let queuePollTimer: ReturnType<typeof setInterval> | null = null

async function refreshQueueBadge() {
  try {
    const res = await apiFetch<SidebarQueueResponse>('/api/v1/downloads/queue')
    const active = (res?.items ?? []).filter((i) => !isCompletedQueueItem(i))
    activeQueueCount.value = active.length
    isActivelyDownloading.value = active.some((i) => {
      const s = i.status.toLowerCase()
      return s === 'downloading' || (i.download_speed_bps ?? 0) > 0
    })
    hasFailedQueueItem.value = active.some((i) => {
      const s = i.status.toLowerCase()
      return s === 'failed' || s === 'error'
    })
  } catch {
    // Gracefully degrade if user lacks download permission or endpoint is unavailable
  }
}

const userInitials = computed(() => {
  const name = auth.user?.username?.trim() || '?'
  return name.slice(0, 2).toUpperCase()
})

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (mobileNavOpen.value) mobileNavOpen.value = false
    if (userMenuOpen.value) userMenuOpen.value = false
  }
}

function onDocumentClick(e: MouseEvent) {
  if (!userMenuOpen.value) return
  if (userMenuRef.value && !userMenuRef.value.contains(e.target as Node)) {
    userMenuOpen.value = false
  }
}

watch(
  () => route.path,
  () => {
    mobileNavOpen.value = false
    userMenuOpen.value = false
  },
)

onMounted(async () => {
  window.addEventListener('keydown', onKeydown)
  document.addEventListener('click', onDocumentClick)
  try {
    const [libs, vlibs] = await Promise.all([
      apiFetch<SidebarLibrary[]>('/api/v1/libraries'),
      apiFetch<SidebarVirtualLibrary[]>('/api/v1/libraries/virtual').catch(() => []),
    ])
    libraries.value = libs
    virtualLibraries.value = vlibs.filter((v) => v.enabled)
  } catch {
    // Sidebar gracefully degrades if user lacks library.view
  }
  void refreshQueueBadge()
  if (typeof EventSource !== 'undefined') {
    queueEventSource = new EventSource(`${getBasePath()}/api/v1/events`)
    const onQueueChange = () => {
      void refreshQueueBadge()
    }
    queueEventSource.addEventListener('queue_updated', onQueueChange)
    queueEventSource.addEventListener('download_imported', onQueueChange)
    queueEventSource.addEventListener('download_failed', onQueueChange)
  }
  queuePollTimer = setInterval(() => {
    if (typeof document === 'undefined' || document.visibilityState === 'visible') {
      void refreshQueueBadge()
    }
  }, 15_000)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  document.removeEventListener('click', onDocumentClick)
  if (queueEventSource) {
    queueEventSource.close()
    queueEventSource = null
  }
  if (queuePollTimer) {
    clearInterval(queuePollTimer)
    queuePollTimer = null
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
    <!-- Mobile Backdrop -->
    <div
      v-if="mobileNavOpen"
      class="fixed inset-0 z-40 bg-black/60 backdrop-blur-xs md:hidden"
      @click="mobileNavOpen = false"
    />

    <!-- Responsive Sidebar (slide-over drawer on mobile, static rail on md+) -->
    <aside
      class="fixed inset-y-0 left-0 z-50 flex w-72 max-w-[85vw] shrink-0 flex-col border-r bg-card shadow-xl transition-transform duration-200 ease-out md:static md:z-auto md:w-60 md:translate-x-0 md:bg-card/50 md:shadow-none"
      :class="mobileNavOpen ? 'translate-x-0' : '-translate-x-full'"
    >
      <div class="flex h-14 items-center justify-between gap-2.5 border-b px-4">
        <div class="flex min-w-0 items-center gap-2.5">
          <slot name="sidebar-header">
            <div class="flex size-8 shrink-0 items-center justify-center rounded-md border bg-card">
              <Clapperboard class="size-4" />
            </div>
            <span class="truncate font-semibold tracking-tight">Marquee</span>
          </slot>
        </div>
        <Button
          variant="ghost"
          size="icon"
          class="size-8 shrink-0 md:hidden"
          aria-label="Close navigation menu"
          @click="mobileNavOpen = false"
        >
          <X class="size-4" />
        </Button>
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

          <div v-if="virtualLibraries.length > 0" class="pt-3">
            <p class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Virtual Libraries
            </p>
            <RouterLink
              v-for="vl in virtualLibraries"
              :key="vl.id"
              :to="`/virtual-library/${vl.id}`"
              class="flex items-center gap-2.5 rounded-md px-3 py-1.5 text-sm transition-colors"
              :class="
                route.path === `/virtual-library/${vl.id}`
                  ? 'bg-accent text-accent-foreground font-medium'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
              "
            >
              <Layers class="size-4 shrink-0" />
              <span class="truncate">{{ vl.name }}</span>
            </RouterLink>
          </div>

          <div class="pt-3">
            <p class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Activity
            </p>
            <RouterLink
              to="/queue"
              class="flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
              :class="
                route.path === '/queue'
                  ? 'bg-accent text-accent-foreground font-medium'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
              "
            >
              <span class="flex min-w-0 items-center gap-2.5">
                <Download class="size-4 shrink-0" />
                <span class="truncate">Downloads &amp; Queue</span>
              </span>
              <span
                v-if="activeQueueCount > 0"
                class="inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-semibold tabular-nums"
                :class="
                  isActivelyDownloading
                    ? 'bg-emerald-500/20 text-emerald-400'
                    : hasFailedQueueItem
                      ? 'bg-destructive/20 text-destructive'
                      : 'bg-primary/15 text-primary'
                "
                :aria-label="`${activeQueueCount} active download${activeQueueCount === 1 ? '' : 's'}`"
              >
                <span
                  v-if="isActivelyDownloading"
                  class="size-1.5 rounded-full bg-emerald-400 animate-pulse"
                />
                {{ activeQueueCount }}
              </span>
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
    </aside>

    <!-- Main shell -->
    <div class="flex min-w-0 flex-1 flex-col">
      <header class="sticky top-0 z-30 flex h-14 items-center justify-between gap-2 border-b bg-background/95 px-3 backdrop-blur-xs sm:gap-4 md:px-6">
        <div class="flex shrink-0 items-center gap-2">
          <Button
            variant="ghost"
            size="icon"
            class="relative size-8 md:hidden"
            aria-label="Open navigation menu"
            @click="mobileNavOpen = true"
          >
            <Menu class="size-4" />
            <span
              v-if="activeQueueCount > 0"
              class="absolute right-1 top-1 size-2 rounded-full"
              :class="
                isActivelyDownloading
                  ? 'bg-emerald-400 animate-pulse'
                  : hasFailedQueueItem
                    ? 'bg-destructive'
                    : 'bg-primary'
              "
            />
          </Button>
          <span class="hidden shrink-0 text-sm font-medium sm:inline">{{ title }}</span>
        </div>
        <div class="flex min-w-0 flex-1 justify-center">
          <GlobalSearch />
        </div>
        <div class="flex shrink-0 items-center gap-2">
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

          <!-- Unified User Menu -->
          <div ref="userMenuRef" class="relative">
            <button
              type="button"
              class="inline-flex h-8 cursor-pointer items-center gap-2 rounded-md border bg-card/60 px-2 text-xs font-medium text-foreground transition-colors hover:bg-accent"
              :aria-expanded="userMenuOpen"
              aria-haspopup="menu"
              aria-label="User menu"
              @click="userMenuOpen = !userMenuOpen"
            >
              <span
                class="flex size-5 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[10px] font-semibold text-primary"
              >
                {{ userInitials }}
              </span>
              <span class="hidden max-w-28 truncate sm:inline">{{ auth.user?.username }}</span>
              <ChevronDown
                class="size-3.5 text-muted-foreground transition-transform"
                :class="userMenuOpen ? 'rotate-180' : ''"
              />
            </button>

            <div
              v-if="userMenuOpen"
              role="menu"
              class="absolute right-0 mt-1.5 w-60 overflow-hidden rounded-lg border bg-popover text-popover-foreground shadow-lg"
            >
              <div class="border-b px-3 py-2.5">
                <p class="truncate text-sm font-medium">{{ auth.user?.username }}</p>
                <p v-if="auth.user?.email" class="truncate text-xs text-muted-foreground">
                  {{ auth.user.email }}
                </p>
                <div v-if="auth.user?.roles?.length" class="mt-1.5 flex flex-wrap gap-1">
                  <Badge
                    v-for="role in auth.user.roles"
                    :key="role"
                    variant="secondary"
                    class="text-[10px]"
                  >
                    {{ role }}
                  </Badge>
                </div>
              </div>

              <div class="p-1">
                <RouterLink
                  to="/account/profile"
                  role="menuitem"
                  class="flex items-center gap-2 rounded-md px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
                  @click="userMenuOpen = false"
                >
                  <User class="size-3.5 text-muted-foreground" />
                  Profile &amp; Account
                </RouterLink>
                <RouterLink
                  to="/account/appearance"
                  role="menuitem"
                  class="flex items-center gap-2 rounded-md px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
                  @click="userMenuOpen = false"
                >
                  <Palette class="size-3.5 text-muted-foreground" />
                  Appearance &amp; Theme
                </RouterLink>
              </div>

              <div class="border-t p-1">
                <button
                  type="button"
                  role="menuitem"
                  class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-xs font-medium text-destructive transition-colors hover:bg-destructive/10"
                  @click="handleLogout"
                >
                  <LogOut class="size-3.5" />
                  Sign Out
                </button>
              </div>
            </div>
          </div>
        </div>
      </header>

      <main class="flex-1 p-4 md:p-6">
        <slot />
      </main>
    </div>
  </div>
</template>
