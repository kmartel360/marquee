<script setup lang="ts">
import {
  ArrowLeft,
  BookOpen,
  Calendar,
  ChevronDown,
  Compass,
  Download,
  FileSearch,
  Film,
  Headphones,
  Layers,
  LayoutDashboard,
  ListChecks,
  LogOut,
  Menu,
  Moon,
  Music,
  Palette,
  PanelLeftClose,
  PanelLeftOpen,
  Search,
  Settings,
  ShieldAlert,
  Sparkles,
  Sun,
  Tv,
  User,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import GlobalSearch from '@/components/GlobalSearch.vue'
import MarqueeLogo from '@/components/MarqueeLogo.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { apiFetch, getBasePath } from '@/lib/api'
import { SETTINGS_NAV_GROUPS } from '@/lib/settingsNav'
import { useAppearanceStore } from '@/stores/appearance'
import { useAuthStore } from '@/stores/auth'
import { useShellStore } from '@/stores/shell'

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

const props = defineProps<{
  title?: string
}>()

const { t } = useI18n()
const appearance = useAppearanceStore()
const auth = useAuthStore()
const shell = useShellStore()
const route = useRoute()
const router = useRouter()

interface HealthIssueSummary {
  id: string
  severity: string
  message: string
  action_url?: string | null
}

const activeQueueCount = ref(0)
const isActivelyDownloading = ref(false)
const hasFailedQueueItem = ref(false)
const healthErrorCount = ref(0)
const healthWarningCount = ref(0)
const healthIssues = ref<HealthIssueSummary[]>([])
const healthTotalCount = computed(() => healthErrorCount.value + healthWarningCount.value)
const unmatchedCount = ref(0)

const knownSettingsPaths = new Set(
  SETTINGS_NAV_GROUPS.flatMap((g) => g.items.map((item) => item.to)),
)

const healthBySettingsPath = computed(() => {
  const map = new Map<string, { errors: number; warnings: number; total: number; messages: string[] }>()
  for (const issue of healthIssues.value) {
    let target = (issue.action_url || '').trim()
    if (target === '/settings/download-clients') target = '/settings/downloads'
    if (!knownSettingsPaths.has(target)) {
      target = '/settings/system'
    }
    const bucket = map.get(target) ?? { errors: 0, warnings: 0, total: 0, messages: [] }
    if (issue.severity === 'error') bucket.errors += 1
    else bucket.warnings += 1
    bucket.total += 1
    if (issue.message) bucket.messages.push(issue.message)
    map.set(target, bucket)
  }
  return map
})

function settingsItemHealth(to: string) {
  return healthBySettingsPath.value.get(to) ?? null
}

function settingsItemTitle(item: { to: string; label: string }): string {
  const h = settingsItemHealth(item.to)
  if (!h || h.messages.length === 0) return item.label
  return `${item.label} — ${h.messages.join(' · ')}`
}
const mobileNavOpen = ref(false)
const userMenuOpen = ref(false)
const userMenuRef = ref<HTMLElement | null>(null)
const settingsFilterQuery = ref('')

let queueEventSource: EventSource | null = null
let queuePollTimer: ReturnType<typeof setInterval> | null = null
let healthPollTimer: ReturnType<typeof setInterval> | null = null

const isSettingsRoute = computed(() => route.path.startsWith('/settings'))

const resolvedTitle = computed(() => {
  if (props.title) return props.title
  if (shell.pageTitle) return shell.pageTitle
  if (typeof route.meta.title === 'string') return route.meta.title
  return t('common.appName')
})

const filteredSettingsGroups = computed(() => {
  const q = settingsFilterQuery.value.trim().toLowerCase()

  return SETTINGS_NAV_GROUPS.map((group) => {
    const groupLabel = t(group.labelKey)
    const allowedItems = group.items
      .filter((item) => !item.permission || !auth.user || auth.hasPermission(item.permission))
      .map((item) => ({
        ...item,
        label: t(item.labelKey),
        description: t(item.descriptionKey),
      }))
    if (!q) return { ...group, label: groupLabel, items: allowedItems }
    const groupMatches = groupLabel.toLowerCase().includes(q)
    const items = groupMatches
      ? allowedItems
      : allowedItems.filter(
          (item) =>
            item.label.toLowerCase().includes(q) ||
            item.description.toLowerCase().includes(q) ||
            (item.keywords?.some((kw) => kw.includes(q)) ?? false),
        )
    return { ...group, label: groupLabel, items }
  }).filter((group) => group.items.length > 0)
})

const canViewQueue = computed(() => !auth.user || auth.hasPermission('queue.view'))
const canViewCalendar = computed(() => !auth.user || auth.hasPermission('calendar.view'))

async function refreshHealthBadge() {
  if (auth.user && !auth.hasPermission('library.view')) {
    healthErrorCount.value = 0
    healthWarningCount.value = 0
    healthIssues.value = []
    return
  }
  try {
    const res = await apiFetch<{
      issues?: HealthIssueSummary[]
      error_count: number
      warning_count: number
    }>('/api/v1/system/health')
    healthErrorCount.value = res?.error_count ?? 0
    healthWarningCount.value = res?.warning_count ?? 0
    healthIssues.value = Array.isArray(res?.issues) ? res.issues : []
  } catch {
    // Gracefully degrade if endpoint is unavailable
  }
}

async function refreshQueueBadge() {
  if (!auth.hasPermission('queue.view')) {
    activeQueueCount.value = 0
    isActivelyDownloading.value = false
    hasFailedQueueItem.value = false
    return
  }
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
  (nextPath, prevPath) => {
    mobileNavOpen.value = false
    userMenuOpen.value = false
    if (prevPath?.startsWith('/settings') && !nextPath.startsWith('/settings')) {
      settingsFilterQuery.value = ''
    }
    if (typeof route.meta.title === 'string') {
      shell.setTitle(route.meta.title)
    }
  },
  { immediate: true },
)

async function refreshUnmatchedBadge() {
  if (!auth.hasPermission('library.view')) return
  try {
    const res = await apiFetch<{ total_count: number }>('/api/v1/library/unmatched?count_only=true')
    unmatchedCount.value = res.total_count ?? 0
  } catch {
    // non-fatal
  }
}

function onUnmatchedChanged() {
  void refreshUnmatchedBadge()
}

onMounted(async () => {
  window.addEventListener('keydown', onKeydown)
  window.addEventListener('marquee:unmatched-changed', onUnmatchedChanged)
  document.addEventListener('click', onDocumentClick)
  void shell.refreshLibraries()
  void refreshQueueBadge()
  void refreshHealthBadge()
  void refreshUnmatchedBadge()
  if (typeof EventSource !== 'undefined') {
    queueEventSource = new EventSource(`${getBasePath()}/api/v1/events`)
    const onQueueChange = () => {
      void refreshQueueBadge()
    }
    const onLibraryChange = () => {
      void refreshUnmatchedBadge()
    }
    queueEventSource.addEventListener('queue_updated', onQueueChange)
    queueEventSource.addEventListener('download_imported', onQueueChange)
    queueEventSource.addEventListener('download_failed', onQueueChange)
    queueEventSource.addEventListener('scan_completed', onLibraryChange)
    queueEventSource.addEventListener('media_updated', onLibraryChange)
  }
  queuePollTimer = setInterval(() => {
    if (typeof document === 'undefined' || document.visibilityState === 'visible') {
      void refreshQueueBadge()
    }
  }, 15_000)
  healthPollTimer = setInterval(() => {
    if (typeof document === 'undefined' || document.visibilityState === 'visible') {
      void refreshHealthBadge()
    }
  }, 60_000)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('marquee:unmatched-changed', onUnmatchedChanged)
  document.removeEventListener('click', onDocumentClick)
  if (queueEventSource) {
    queueEventSource.close()
    queueEventSource = null
  }
  if (queuePollTimer) {
    clearInterval(queuePollTimer)
    queuePollTimer = null
  }
  if (healthPollTimer) {
    clearInterval(healthPollTimer)
    healthPollTimer = null
  }
})

function iconForType(mediaType: string) {
  switch (mediaType) {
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
  <div class="flex min-h-dvh bg-background text-foreground">
    <!-- Mobile Backdrop -->
    <div
      v-if="mobileNavOpen"
      class="fixed inset-0 z-40 bg-black/60 backdrop-blur-xs md:hidden"
      @click="mobileNavOpen = false"
    />

    <!-- Persistent Responsive Sidebar (slide-over drawer on mobile, collapsible rail on md+) -->
    <aside
      class="fixed inset-y-0 left-0 z-50 flex w-72 max-w-[85vw] shrink-0 flex-col border-r bg-card shadow-xl transition-[width,transform] duration-200 ease-out md:sticky md:top-0 md:z-auto md:h-dvh md:translate-x-0 md:bg-card/50 md:shadow-none"
      :class="[
        mobileNavOpen ? 'translate-x-0' : '-translate-x-full',
        shell.sidebarCollapsed ? 'md:w-16' : 'md:w-60',
      ]"
    >
      <div
        class="flex h-14 shrink-0 items-center justify-between gap-2.5 border-b px-4"
        :class="shell.sidebarCollapsed ? 'md:justify-center md:px-2' : ''"
      >
        <div
          class="flex min-w-0 items-center gap-2.5"
          :class="shell.sidebarCollapsed ? 'md:justify-center' : 'w-full'"
        >
          <slot name="sidebar-header">
            <RouterLink
              v-if="isSettingsRoute"
              to="/"
              :title="t('nav.backToMarquee')"
              :aria-label="t('nav.backToMarquee')"
              class="inline-flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              :class="shell.sidebarCollapsed ? 'md:w-10 md:justify-center md:px-0' : ''"
            >
              <ArrowLeft class="size-4 shrink-0" />
              <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                {{ t('nav.backToMarquee') }}
              </span>
            </RouterLink>
            <RouterLink
              v-else
              to="/"
              :title="t('common.appName')"
              :aria-label="t('nav.homeAria')"
              class="flex min-w-0 items-center gap-2.5"
            >
              <div class="flex size-8 shrink-0 items-center justify-center rounded-md border bg-card">
                <MarqueeLogo class="size-5 text-foreground" />
              </div>
              <span
                class="truncate font-semibold tracking-tight"
                :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
              >
                {{ t('common.appName') }}
              </span>
            </RouterLink>
          </slot>
        </div>
        <Button
          variant="ghost"
          size="icon"
          class="size-8 shrink-0 md:hidden"
          :aria-label="t('nav.closeNavMenu')"
          @click="mobileNavOpen = false"
        >
          <X class="size-4" />
        </Button>
      </div>

      <nav
        class="flex-1 space-y-1 overflow-y-auto p-3"
        :class="shell.sidebarCollapsed ? 'md:px-2' : ''"
      >
        <slot name="sidebar-nav">
          <!-- SETTINGS SIDEBAR NAV -->
          <div v-if="isSettingsRoute" class="space-y-4">
            <!-- Quick Filter (expanded only on desktop) -->
            <div class="relative" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
              <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2.5 size-3.5 text-muted-foreground" />
              <input
                v-model="settingsFilterQuery"
                type="search"
                :aria-label="t('nav.filterSettingsAria')"
                :placeholder="t('nav.filterSettingsPlaceholder')"
                class="h-10 sm:h-8 w-full rounded-md border border-input bg-background/80 pl-8 pr-8 text-base sm:text-xs text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring [&::-webkit-search-cancel-button]:hidden"
              />
              <button
                v-if="settingsFilterQuery.length > 0"
                type="button"
                :aria-label="t('nav.clearSettingsFilterAria')"
                class="absolute right-1.5 top-1.5 sm:top-1 flex size-7 sm:size-6 cursor-pointer items-center justify-center rounded text-muted-foreground hover:text-foreground"
                @click="settingsFilterQuery = ''"
              >
                <X class="size-3.5" />
              </button>
            </div>

            <!-- Two-Level Grouped Nav -->
            <div v-if="filteredSettingsGroups.length > 0" class="space-y-4">
              <div
                v-for="(group, groupIdx) in filteredSettingsGroups"
                :key="group.id"
                class="space-y-1"
              >
                <div
                  v-if="shell.sidebarCollapsed && groupIdx > 0"
                  class="mx-2 my-2 hidden h-px bg-border md:block"
                />
                <p
                  class="px-2.5 pb-0.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground"
                  :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
                >
                  {{ group.label }}
                </p>
                <RouterLink
                  v-for="item in group.items"
                  :key="item.to"
                  :to="item.to"
                  :title="settingsItemTitle(item)"
                  :aria-label="item.label"
                  class="relative flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-sm transition-colors"
                  :class="[
                    route.path === item.to
                      ? 'bg-primary font-medium text-primary-foreground'
                      : 'text-muted-foreground hover:bg-accent/60 hover:text-foreground',
                    shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                  ]"
                >
                  <component :is="item.icon" class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ item.label }}
                  </span>
                  <span
                    v-if="settingsItemHealth(item.to)"
                    class="ml-auto inline-flex min-w-5 shrink-0 items-center justify-center rounded-full px-1.5 py-0.5 text-[10px] font-semibold tabular-nums"
                    :class="[
                      route.path === item.to
                        ? settingsItemHealth(item.to)!.errors > 0
                          ? 'bg-destructive text-destructive-foreground'
                          : 'bg-amber-500 text-black'
                        : settingsItemHealth(item.to)!.errors > 0
                          ? 'bg-destructive/15 text-destructive'
                          : 'bg-amber-500/15 text-amber-700 dark:text-amber-300',
                      shell.sidebarCollapsed ? 'md:hidden' : '',
                    ]"
                    :aria-label="`${settingsItemHealth(item.to)!.total} health issue(s) in ${item.label}`"
                  >
                    {{ settingsItemHealth(item.to)!.total }}
                  </span>
                  <span
                    v-if="settingsItemHealth(item.to) && shell.sidebarCollapsed"
                    class="absolute right-1.5 top-1.5 hidden size-2 rounded-full md:block"
                    :class="settingsItemHealth(item.to)!.errors > 0 ? 'bg-destructive' : 'bg-amber-500'"
                  />
                </RouterLink>
              </div>
            </div>

            <p
              v-else
              class="px-2.5 py-4 text-center text-xs text-muted-foreground"
              :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
            >
              {{ t('nav.noSettingsMatch', { query: settingsFilterQuery }) }}
            </p>
          </div>

          <!-- MAIN APP SIDEBAR NAV -->
          <template v-else>
            <RouterLink
              to="/"
              :title="t('nav.dashboard')"
              :aria-label="t('nav.dashboard')"
              class="flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors"
              :class="[
                route.path === '/'
                  ? 'bg-accent text-accent-foreground'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
              ]"
            >
              <LayoutDashboard class="size-4 shrink-0" />
              <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                {{ t('nav.dashboard') }}
              </span>
            </RouterLink>

            <div v-if="shell.libraries.length > 0" class="pt-3" :class="shell.sidebarCollapsed ? 'md:pt-2' : ''">
              <div
                v-if="shell.sidebarCollapsed"
                class="mx-2 mb-2 hidden h-px bg-border md:block"
              />
              <p
                class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground"
                :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
              >
                {{ t('nav.libraries') }}
              </p>
              <div class="space-y-0.5">
                <RouterLink
                  v-for="lib in shell.libraries"
                  :key="lib.id"
                  :to="`/library/${lib.id}`"
                  :title="lib.name"
                  :aria-label="lib.name"
                  class="flex items-center gap-2.5 rounded-md px-3 py-1.5 text-sm transition-colors"
                  :class="[
                    route.path === `/library/${lib.id}`
                      ? 'bg-accent font-medium text-accent-foreground'
                      : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                    shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                  ]"
                >
                  <component :is="iconForType(lib.media_type)" class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ lib.name }}
                  </span>
                </RouterLink>
              </div>
            </div>

            <div
              v-if="shell.virtualLibraries.length > 0"
              class="pt-3"
              :class="shell.sidebarCollapsed ? 'md:pt-2' : ''"
            >
              <div
                v-if="shell.sidebarCollapsed"
                class="mx-2 mb-2 hidden h-px bg-border md:block"
              />
              <p
                class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground"
                :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
              >
                {{ t('nav.virtualLibraries') }}
              </p>
              <div class="space-y-0.5">
                <RouterLink
                  v-for="vl in shell.virtualLibraries"
                  :key="vl.id"
                  :to="`/virtual-library/${vl.id}`"
                  :title="vl.name"
                  :aria-label="vl.name"
                  class="flex items-center gap-2.5 rounded-md px-3 py-1.5 text-sm transition-colors"
                  :class="[
                    route.path === `/virtual-library/${vl.id}`
                      ? 'bg-accent font-medium text-accent-foreground'
                      : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                    shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                  ]"
                >
                  <Layers class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ vl.name }}
                  </span>
                </RouterLink>
              </div>
            </div>

            <div
              v-if="canViewQueue || canViewCalendar"
              class="pt-3"
              :class="shell.sidebarCollapsed ? 'md:pt-2' : ''"
            >
              <div
                v-if="shell.sidebarCollapsed"
                class="mx-2 mb-2 hidden h-px bg-border md:block"
              />
              <p
                class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground"
                :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
              >
                {{ t('nav.activity') }}
              </p>
              <RouterLink
                v-if="canViewCalendar"
                to="/calendar"
                :title="t('nav.calendar')"
                :aria-label="t('nav.calendar')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/calendar'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <Calendar class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.calendar') }}
                  </span>
                </span>
              </RouterLink>
              <RouterLink
                to="/discover"
                :title="t('nav.discover')"
                :aria-label="t('nav.discover')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/discover'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <Compass class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.discover') }}
                  </span>
                </span>
              </RouterLink>
              <RouterLink
                to="/wanted"
                :title="t('nav.wanted')"
                :aria-label="t('nav.wanted')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/wanted'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <ListChecks class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.wanted') }}
                  </span>
                </span>
              </RouterLink>
              <RouterLink
                to="/collections"
                :title="t('nav.collections')"
                :aria-label="t('nav.collections')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/collections'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <Layers class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.collections') }}
                  </span>
                </span>
              </RouterLink>
              <RouterLink
                to="/unmatched"
                :title="t('nav.unmatched')"
                :aria-label="t('nav.unmatched')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/unmatched'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <FileSearch class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.unmatched') }}
                  </span>
                </span>
                <span
                  v-if="unmatchedCount > 0"
                  class="shrink-0 rounded-full bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold tabular-nums text-amber-700 dark:text-amber-300"
                  :class="shell.sidebarCollapsed ? 'md:hidden' : ''"
                >
                  {{ unmatchedCount }}
                </span>
                <span
                  v-if="unmatchedCount > 0"
                  class="hidden md:block"
                  :class="shell.sidebarCollapsed ? 'absolute right-1.5 top-1.5 size-2 rounded-full bg-amber-500' : 'md:hidden'"
                />
              </RouterLink>
              <RouterLink
                v-if="canViewQueue"
                to="/queue"
                :title="t('nav.queue')"
                :aria-label="t('nav.queue')"
                class="relative flex items-center justify-between gap-2 rounded-md px-3 py-1.5 text-sm transition-colors"
                :class="[
                  route.path === '/queue'
                    ? 'bg-accent font-medium text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <span class="flex min-w-0 items-center gap-2.5">
                  <Download class="size-4 shrink-0" />
                  <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                    {{ t('nav.queue') }}
                  </span>
                </span>
                <span
                  v-if="activeQueueCount > 0"
                  class="inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-semibold tabular-nums"
                  :class="[
                    isActivelyDownloading
                      ? 'bg-emerald-500/20 text-emerald-700 dark:text-emerald-400'
                      : hasFailedQueueItem
                        ? 'bg-destructive/20 text-destructive'
                        : 'bg-primary/15 text-primary',
                    shell.sidebarCollapsed ? 'md:hidden' : '',
                  ]"
                  :aria-label="t('nav.activeDownloadsAria', activeQueueCount)"
                >
                  <span
                    v-if="isActivelyDownloading"
                    class="size-1.5 animate-pulse rounded-full bg-emerald-400"
                  />
                  {{ activeQueueCount }}
                </span>
                <!-- Compact dot when sidebar is collapsed on desktop -->
                <span
                  v-if="activeQueueCount > 0 && shell.sidebarCollapsed"
                  class="absolute right-1.5 top-1.5 hidden size-2 rounded-full md:block"
                  :class="
                    isActivelyDownloading
                      ? 'animate-pulse bg-emerald-400'
                      : hasFailedQueueItem
                        ? 'bg-destructive'
                        : 'bg-primary'
                  "
                />
              </RouterLink>
            </div>

            <div
              class="pt-3"
              :class="shell.sidebarCollapsed ? 'md:pt-2' : ''"
            >
              <div
                v-if="shell.sidebarCollapsed"
                class="mx-2 mb-2 hidden h-px bg-border md:block"
              />
              <RouterLink
                to="/settings"
                :title="t('nav.settings')"
                :aria-label="t('nav.settings')"
                class="relative flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors"
                :class="[
                  route.path.startsWith('/settings')
                    ? 'bg-accent text-accent-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground',
                  shell.sidebarCollapsed ? 'md:mx-auto md:size-10 md:justify-center md:p-0' : '',
                ]"
              >
                <Settings class="size-4 shrink-0" />
                <span class="truncate" :class="shell.sidebarCollapsed ? 'md:hidden' : ''">
                  {{ t('nav.settings') }}
                </span>
                <span
                  v-if="healthTotalCount > 0"
                  class="ml-auto inline-flex min-w-5 items-center justify-center rounded-full px-1.5 py-0.5 text-[10px] font-semibold"
                  :class="[
                    healthErrorCount > 0
                      ? 'bg-destructive/15 text-destructive'
                      : 'bg-amber-500/15 text-amber-700 dark:text-amber-300',
                    shell.sidebarCollapsed ? 'md:hidden' : '',
                  ]"
                  :aria-label="`${healthTotalCount} system health issue(s)`"
                >
                  {{ healthTotalCount }}
                </span>
                <span
                  v-if="healthTotalCount > 0 && shell.sidebarCollapsed"
                  class="absolute right-1.5 top-1.5 hidden size-2 rounded-full md:block"
                  :class="healthErrorCount > 0 ? 'bg-destructive' : 'bg-amber-500'"
                />
              </RouterLink>
            </div>
          </template>
        </slot>
      </nav>
    </aside>

    <!-- Main shell -->
    <div class="flex min-w-0 flex-1 flex-col">
      <header class="sticky top-0 z-30 flex h-14 items-center justify-between gap-2 border-b bg-background/95 px-3 backdrop-blur-xs sm:gap-4 md:px-6">
        <div class="flex shrink-0 items-center gap-2">
          <!-- Mobile Drawer Trigger -->
          <Button
            variant="ghost"
            size="icon"
            class="relative size-9 md:hidden"
            :aria-label="t('nav.openNavMenu')"
            @click="mobileNavOpen = true"
          >
            <Menu class="size-4" />
            <span
              v-if="activeQueueCount > 0"
              class="absolute right-1 top-1 size-2 rounded-full"
              :class="
                isActivelyDownloading
                  ? 'animate-pulse bg-emerald-400'
                  : hasFailedQueueItem
                    ? 'bg-destructive'
                    : 'bg-primary'
              "
            />
          </Button>

          <!-- Desktop Collapsible Rail Trigger -->
          <Button
            variant="ghost"
            size="icon"
            class="hidden size-8 md:inline-flex"
            :title="shell.sidebarCollapsed ? t('nav.expandSidebar') : t('nav.collapseSidebar')"
            :aria-label="shell.sidebarCollapsed ? t('nav.expandSidebar') : t('nav.collapseSidebar')"
            :aria-expanded="!shell.sidebarCollapsed"
            @click="shell.toggleSidebar()"
          >
            <PanelLeftOpen v-if="shell.sidebarCollapsed" class="size-4" />
            <PanelLeftClose v-else class="size-4" />
          </Button>

          <span class="hidden shrink-0 text-sm font-medium sm:inline">{{ resolvedTitle }}</span>
        </div>

        <div class="flex min-w-0 flex-1 justify-center">
          <GlobalSearch />
        </div>

        <div class="flex shrink-0 items-center gap-2">
          <Button
            variant="ghost"
            size="icon"
            class="size-8"
            :title="appearance.resolvedDark ? t('nav.switchToLight') : t('nav.switchToDark')"
            :aria-label="appearance.resolvedDark ? t('nav.switchToLight') : t('nav.switchToDark')"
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
              :aria-label="t('nav.userMenu')"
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
                  {{ t('nav.profileAndAccount') }}
                </RouterLink>
                <RouterLink
                  to="/account/appearance"
                  role="menuitem"
                  class="flex items-center gap-2 rounded-md px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
                  @click="userMenuOpen = false"
                >
                  <Palette class="size-3.5 text-muted-foreground" />
                  {{ t('nav.appearanceAndTheme') }}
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
                  {{ t('nav.signOut') }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </header>

      <!-- Global Read-Only Safe Mode Banner -->
      <div
        v-if="auth.readOnlyMode"
        role="status"
        class="flex flex-wrap items-center justify-between gap-2 border-b border-amber-500/40 bg-amber-500/15 px-3 py-2 text-xs text-amber-800 dark:text-amber-300 md:px-6"
      >
        <div class="flex min-w-0 items-center gap-2">
          <ShieldAlert class="size-4 shrink-0" />
          <span class="font-medium">
            {{ t('nav.readOnlyBannerPrefix') }}
            <template v-if="auth.readOnlyEnvLocked">
              {{ t('nav.readOnlyBannerEnvLocked', { envVar: 'MARQUEE_READ_ONLY' }) }}
            </template>
            {{ t('nav.readOnlyBannerSuffix') }}
          </span>
        </div>
        <RouterLink
          v-if="!auth.readOnlyEnvLocked && auth.hasPermission('system.settings')"
          to="/settings/media-management"
          class="shrink-0 font-medium underline underline-offset-2 hover:opacity-80"
        >
          {{ t('nav.manageSafeMode') }}
        </RouterLink>
      </div>

      <main class="flex-1 p-4 md:p-6">
        <slot>
          <RouterView />
        </slot>
      </main>
    </div>
  </div>
</template>
