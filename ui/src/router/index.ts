import { createRouter, createWebHistory } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { getBasePath } from '@/lib/api'
import { recordLastSettingsPath, resolveSettingsEntryPath } from '@/lib/settingsNav'
import { useAuthStore } from '@/stores/auth'

const router = createRouter({
  history: createWebHistory(getBasePath() || '/'),
  routes: [
    {
      path: '/',
      component: AppShell,
      meta: { requiresAuth: true },
      children: [
        {
          path: '',
          name: 'home',
          component: () => import('@/views/DashboardView.vue'),
          meta: { title: 'Dashboard' },
        },
        {
          path: 'discover',
          name: 'discover',
          component: () => import('@/views/DiscoverView.vue'),
          meta: { title: 'Discover', requiredPermission: 'library.view' },
        },
        {
          path: 'queue',
          name: 'queue',
          component: () => import('@/views/QueueView.vue'),
          meta: { title: 'Downloads & Queue', requiredPermission: 'queue.view' },
        },
        {
          path: 'calendar',
          name: 'calendar',
          component: () => import('@/views/CalendarView.vue'),
          meta: { title: 'Calendar', requiredPermission: 'calendar.view' },
        },
        {
          path: 'wanted',
          name: 'wanted',
          component: () => import('@/views/WantedView.vue'),
          meta: { title: 'Wanted', requiredPermission: 'library.view' },
        },
        {
          path: 'collections',
          name: 'collections',
          component: () => import('@/views/CollectionsView.vue'),
          meta: { title: 'Collections', requiredPermission: 'library.view' },
        },
        {
          path: 'unmatched',
          name: 'unmatched',
          component: () => import('@/views/UnmatchedView.vue'),
          meta: { title: 'Unmatched', requiredPermission: 'library.view' },
        },
        {
          path: 'library/:libraryId',
          name: 'library',
          component: () => import('@/views/HomeView.vue'),
          meta: { title: 'Library' },
        },
        {
          path: 'virtual-library/:virtualLibraryId',
          name: 'virtual-library',
          component: () => import('@/views/HomeView.vue'),
          meta: { title: 'Library' },
        },
        {
          path: 'media/:id',
          name: 'media-detail',
          component: () => import('@/views/MediaDetailView.vue'),
          meta: { title: 'Media Details' },
        },
        {
          path: 'search',
          name: 'search',
          component: () => import('@/views/SearchView.vue'),
          meta: { title: 'Search' },
        },
        {
          path: 'account',
          redirect: '/account/profile',
        },
        {
          path: 'account/profile',
          name: 'account-profile',
          component: () => import('@/views/AccountView.vue'),
          meta: { title: 'Account · Profile' },
        },
        {
          path: 'account/appearance',
          name: 'account-appearance',
          component: () => import('@/views/AccountView.vue'),
          meta: { title: 'Account · Appearance' },
        },
        {
          path: 'settings',
          component: () => import('@/views/settings/SettingsLayout.vue'),
          redirect: () => {
            const auth = useAuthStore()
            return resolveSettingsEntryPath((p) => auth.hasPermission(p))
          },
          children: [
            { path: 'appearance', redirect: '/account/appearance' },
            {
              path: 'general',
              name: 'settings-general',
              component: () => import('@/views/settings/GeneralSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'libraries',
              name: 'settings-libraries',
              component: () => import('@/views/settings/LibrariesSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'media-management',
              name: 'settings-media-management',
              component: () => import('@/views/settings/MediaManagementSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'media-servers',
              name: 'settings-media-servers',
              component: () => import('@/views/settings/MediaServersSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'integrations',
              name: 'settings-integrations',
              component: () => import('@/views/settings/ExternalAppsSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'metadata',
              name: 'settings-metadata',
              component: () => import('@/views/settings/MetadataProvidersSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'notifications',
              name: 'settings-notifications',
              component: () => import('@/views/settings/NotificationsSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'quality',
              name: 'settings-quality',
              component: () => import('@/views/settings/QualitySettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'indexers',
              name: 'settings-indexers',
              component: () => import('@/views/settings/IndexersSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'downloads',
              name: 'settings-downloads',
              component: () => import('@/views/settings/DownloadClientsSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'auth',
              name: 'settings-auth',
              component: () => import('@/views/settings/AuthSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
            {
              path: 'iam',
              name: 'settings-iam',
              component: () => import('@/views/settings/IamSettings.vue'),
              meta: { requiredPermission: 'system.users' },
            },
            {
              path: 'security',
              name: 'settings-security',
              component: () => import('@/views/settings/SecuritySettings.vue'),
            },
            {
              path: 'system',
              name: 'settings-system',
              component: () => import('@/views/settings/SystemSettings.vue'),
              meta: { requiredPermission: 'system.settings' },
            },
          ],
        },
      ],
    },
    {
      path: '/setup',
      name: 'setup',
      component: () => import('@/views/SetupView.vue'),
    },
    {
      path: '/login',
      name: 'login',
      component: () => import('@/views/LoginView.vue'),
      meta: { guestOnly: true },
    },
    {
      path: '/:pathMatch(.*)*',
      redirect: '/',
    },
  ],
})

router.beforeEach(async (to) => {
  const auth = useAuthStore()
  if (!auth.initialized) {
    try {
      await auth.bootstrap()
    } catch {
      // Allow navigation if backend is temporarily unreachable
    }
  }

  if (auth.setupRequired) {
    if (to.name !== 'setup') {
      return { name: 'setup' }
    }
    return true
  }

  // Allow authenticated admins on /setup (either resuming onboarding or re-running the wizard),
  // but redirect unauthenticated guests to /login.
  if (to.name === 'setup' && !auth.user) {
    return { name: 'login' }
  }

  if (to.meta.requiresAuth && !auth.user) {
    return { name: 'login' }
  }

  // Resume incomplete first-run wizard for admins who refreshed mid-setup.
  if (
    auth.user &&
    !auth.onboardingCompleted &&
    auth.hasPermission('system.settings') &&
    to.name !== 'setup'
  ) {
    return { name: 'setup' }
  }

  if (
    typeof to.meta.requiredPermission === 'string' &&
    auth.user &&
    !auth.hasPermission(to.meta.requiredPermission)
  ) {
    return to.path.startsWith('/settings') ? { name: 'settings-security' } : { name: 'home' }
  }

  if (to.meta.guestOnly && auth.user) {
    return { name: 'home' }
  }

  return true
})

router.afterEach((to) => {
  if (to.path.startsWith('/settings/')) {
    recordLastSettingsPath(to.path)
  }
})

// Auto-reload once when a lazy-loaded JS/CSS chunk 404s after a container update.
const CHUNK_RELOAD_KEY = 'marquee_chunk_reload_path'

router.onError((error, to) => {
  const msg = error instanceof Error ? error.message : String(error ?? '')
  const isStaleChunk =
    msg.includes('Failed to fetch dynamically imported module') ||
    msg.includes('Importing a module script failed') ||
    msg.includes('error loading dynamically imported module') ||
    msg.includes('Unable to preload CSS')
  if (!isStaleChunk || typeof window === 'undefined') return

  const target = `${getBasePath()}${to.fullPath || '/'}`
  try {
    if (window.sessionStorage.getItem(CHUNK_RELOAD_KEY) === target) return
    window.sessionStorage.setItem(CHUNK_RELOAD_KEY, target)
  } catch {
    // Ignore storage restrictions; still attempt a single navigation reload.
  }
  window.location.assign(target)
})

export default router
