import { createRouter, createWebHistory } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { getBasePath } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'
import AccountView from '@/views/AccountView.vue'
import CalendarView from '@/views/CalendarView.vue'
import DashboardView from '@/views/DashboardView.vue'
import HomeView from '@/views/HomeView.vue'
import LoginView from '@/views/LoginView.vue'
import MediaDetailView from '@/views/MediaDetailView.vue'
import QueueView from '@/views/QueueView.vue'
import SearchView from '@/views/SearchView.vue'
import SetupView from '@/views/SetupView.vue'
import AuthSettings from '@/views/settings/AuthSettings.vue'
import DownloadClientsSettings from '@/views/settings/DownloadClientsSettings.vue'
import ExternalAppsSettings from '@/views/settings/ExternalAppsSettings.vue'
import GeneralSettings from '@/views/settings/GeneralSettings.vue'
import IamSettings from '@/views/settings/IamSettings.vue'
import IndexersSettings from '@/views/settings/IndexersSettings.vue'
import LibrariesSettings from '@/views/settings/LibrariesSettings.vue'
import MediaManagementSettings from '@/views/settings/MediaManagementSettings.vue'
import MediaServersSettings from '@/views/settings/MediaServersSettings.vue'
import MetadataProvidersSettings from '@/views/settings/MetadataProvidersSettings.vue'
import NotificationsSettings from '@/views/settings/NotificationsSettings.vue'
import QualitySettings from '@/views/settings/QualitySettings.vue'
import SecuritySettings from '@/views/settings/SecuritySettings.vue'
import SettingsLayout from '@/views/settings/SettingsLayout.vue'
import SystemSettings from '@/views/settings/SystemSettings.vue'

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
          component: DashboardView,
          meta: { title: 'Dashboard' },
        },
        {
          path: 'queue',
          name: 'queue',
          component: QueueView,
          meta: { title: 'Downloads & Queue', requiredPermission: 'queue.view' },
        },
        {
          path: 'calendar',
          name: 'calendar',
          component: CalendarView,
          meta: { title: 'Calendar', requiredPermission: 'calendar.view' },
        },
        {
          path: 'library/:libraryId',
          name: 'library',
          component: HomeView,
          meta: { title: 'Library' },
        },
        {
          path: 'virtual-library/:virtualLibraryId',
          name: 'virtual-library',
          component: HomeView,
          meta: { title: 'Library' },
        },
        {
          path: 'media/:id',
          name: 'media-detail',
          component: MediaDetailView,
          meta: { title: 'Media Details' },
        },
        {
          path: 'search',
          name: 'search',
          component: SearchView,
          meta: { title: 'Search' },
        },
        {
          path: 'account',
          redirect: '/account/profile',
        },
        {
          path: 'account/profile',
          name: 'account-profile',
          component: AccountView,
          meta: { title: 'Account · Profile' },
        },
        {
          path: 'account/appearance',
          name: 'account-appearance',
          component: AccountView,
          meta: { title: 'Account · Appearance' },
        },
        {
          path: 'settings',
          component: SettingsLayout,
          redirect: () => {
            const auth = useAuthStore()
            if (auth.hasPermission('system.settings')) return '/settings/general'
            if (auth.hasPermission('system.users')) return '/settings/iam'
            return '/settings/security'
          },
          children: [
            { path: 'appearance', redirect: '/account/appearance' },
            { path: 'general', name: 'settings-general', component: GeneralSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'libraries', name: 'settings-libraries', component: LibrariesSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'media-management', name: 'settings-media-management', component: MediaManagementSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'media-servers', name: 'settings-media-servers', component: MediaServersSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'integrations', name: 'settings-integrations', component: ExternalAppsSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'metadata', name: 'settings-metadata', component: MetadataProvidersSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'notifications', name: 'settings-notifications', component: NotificationsSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'quality', name: 'settings-quality', component: QualitySettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'indexers', name: 'settings-indexers', component: IndexersSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'downloads', name: 'settings-downloads', component: DownloadClientsSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'auth', name: 'settings-auth', component: AuthSettings, meta: { requiredPermission: 'system.settings' } },
            { path: 'iam', name: 'settings-iam', component: IamSettings, meta: { requiredPermission: 'system.users' } },
            { path: 'security', name: 'settings-security', component: SecuritySettings },
            { path: 'system', name: 'settings-system', component: SystemSettings, meta: { requiredPermission: 'system.settings' } },
          ],
        },
      ],
    },
    {
      path: '/setup',
      name: 'setup',
      component: SetupView,
    },
    {
      path: '/login',
      name: 'login',
      component: LoginView,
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

export default router
