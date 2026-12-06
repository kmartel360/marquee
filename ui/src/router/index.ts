import { createRouter, createWebHistory } from 'vue-router'
import { getBasePath } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'
import AccountView from '@/views/AccountView.vue'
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
      name: 'home',
      component: DashboardView,
      meta: { requiresAuth: true },
    },
    {
      path: '/queue',
      name: 'queue',
      component: QueueView,
      meta: { requiresAuth: true },
    },
    {
      path: '/library/:libraryId',
      name: 'library',
      component: HomeView,
      meta: { requiresAuth: true },
    },
    {
      path: '/virtual-library/:virtualLibraryId',
      name: 'virtual-library',
      component: HomeView,
      meta: { requiresAuth: true },
    },
    {
      path: '/media/:id',
      name: 'media-detail',
      component: MediaDetailView,
      meta: { requiresAuth: true },
    },
    {
      path: '/search',
      name: 'search',
      component: SearchView,
      meta: { requiresAuth: true },
    },
    {
      path: '/account',
      redirect: '/account/profile',
      meta: { requiresAuth: true },
    },
    {
      path: '/account/profile',
      name: 'account-profile',
      component: AccountView,
      meta: { requiresAuth: true },
    },
    {
      path: '/account/appearance',
      name: 'account-appearance',
      component: AccountView,
      meta: { requiresAuth: true },
    },
    {
      path: '/settings',
      component: SettingsLayout,
      meta: { requiresAuth: true },
      redirect: '/settings/general',
      children: [
        { path: 'appearance', redirect: '/account/appearance' },
        { path: 'general', name: 'settings-general', component: GeneralSettings },
        { path: 'libraries', name: 'settings-libraries', component: LibrariesSettings },
        { path: 'media-management', name: 'settings-media-management', component: MediaManagementSettings },
        { path: 'media-servers', name: 'settings-media-servers', component: MediaServersSettings },
        { path: 'integrations', name: 'settings-integrations', component: ExternalAppsSettings },
        { path: 'metadata', name: 'settings-metadata', component: MetadataProvidersSettings },
        { path: 'notifications', name: 'settings-notifications', component: NotificationsSettings },
        { path: 'quality', name: 'settings-quality', component: QualitySettings },
        { path: 'indexers', name: 'settings-indexers', component: IndexersSettings },
        { path: 'downloads', name: 'settings-downloads', component: DownloadClientsSettings },
        { path: 'auth', name: 'settings-auth', component: AuthSettings },
        { path: 'iam', name: 'settings-iam', component: IamSettings },
        { path: 'security', name: 'settings-security', component: SecuritySettings },
        { path: 'system', name: 'settings-system', component: SystemSettings },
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

  // Allow authenticated admins finishing Steps 2-4 of the First-Run Wizard on /setup,
  // but redirect unauthenticated guests to /login.
  if (to.name === 'setup' && !auth.user) {
    return { name: 'login' }
  }

  if (to.meta.requiresAuth && !auth.user) {
    return { name: 'login' }
  }

  if (to.meta.guestOnly && auth.user) {
    return { name: 'home' }
  }

  return true
})

export default router
