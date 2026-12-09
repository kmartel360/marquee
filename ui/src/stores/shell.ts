import { defineStore } from 'pinia'
import { ref } from 'vue'
import { apiFetch } from '@/lib/api'

export interface SidebarLibrary {
  id: string
  name: string
  media_type: string
  enabled?: boolean
}

export interface SidebarVirtualLibrary {
  id: string
  name: string
  media_type: string
  enabled: boolean
}

const SIDEBAR_COLLAPSED_KEY = 'marquee.sidebar.collapsed.v1'

function loadCollapsedPref(): boolean {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === '1'
  } catch {
    return false
  }
}

function saveCollapsedPref(collapsed: boolean) {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(SIDEBAR_COLLAPSED_KEY, collapsed ? '1' : '0')
    }
  } catch {
    // ignore storage errors
  }
}

export const useShellStore = defineStore('shell', () => {
  const pageTitle = ref('Marquee')
  const sidebarCollapsed = ref(loadCollapsedPref())
  const libraries = ref<SidebarLibrary[]>([])
  const virtualLibraries = ref<SidebarVirtualLibrary[]>([])
  const librariesLoaded = ref(false)

  function setTitle(title: string) {
    pageTitle.value = title || 'Marquee'
  }

  function setSidebarCollapsed(collapsed: boolean) {
    sidebarCollapsed.value = collapsed
    saveCollapsedPref(collapsed)
  }

  function toggleSidebar() {
    setSidebarCollapsed(!sidebarCollapsed.value)
  }

  let pendingRefresh: Promise<void> | null = null

  async function refreshLibraries() {
    if (pendingRefresh) return pendingRefresh
    pendingRefresh = (async () => {
      try {
        const [libs, vlibs] = await Promise.all([
          apiFetch<SidebarLibrary[]>('/api/v1/libraries'),
          apiFetch<SidebarVirtualLibrary[]>('/api/v1/libraries/virtual?enabled_only=true').catch(() => []),
        ])
        libraries.value = libs.filter((l) => l.enabled !== false)
        virtualLibraries.value = vlibs.filter((v) => v.enabled)
        librariesLoaded.value = true
      } catch {
        // Sidebar gracefully degrades if user lacks library.view
      } finally {
        pendingRefresh = null
      }
    })()
    return pendingRefresh
  }

  return {
    pageTitle,
    sidebarCollapsed,
    libraries,
    virtualLibraries,
    librariesLoaded,
    setTitle,
    setSidebarCollapsed,
    toggleSidebar,
    refreshLibraries,
  }
})
