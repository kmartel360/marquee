import {
  Activity,
  Bell,
  Database,
  Download,
  FileCodeCorner,
  FolderKanban,
  Globe,
  KeyRound,
  Lock,
  Plug,
  Radio,
  SlidersHorizontal,
  Tv,
  Users,
} from 'lucide-vue-next'
import type { Component } from 'vue'

export interface SettingsNavItem {
  to: string
  labelKey: string
  descriptionKey: string
  icon: Component
  keywords?: string[]
  /** RBAC permission required to view this settings page; omitted if available to all authenticated users. */
  permission?: string
}

export interface SettingsNavGroup {
  id: string
  labelKey: string
  items: SettingsNavItem[]
}

export const SETTINGS_NAV_GROUPS: SettingsNavGroup[] = [
  {
    id: 'media',
    labelKey: 'nav.settingsGroups.media',
    items: [
      {
        to: '/settings/libraries',
        labelKey: 'nav.settingsItems.libraries.label',
        descriptionKey: 'nav.settingsItems.libraries.description',
        icon: FolderKanban,
        keywords: ['root', 'folders', 'movies', 'tv', 'anime', 'scan', 'virtual'],
        permission: 'system.settings',
      },
      {
        to: '/settings/media-management',
        labelKey: 'nav.settingsItems.mediaManagement.label',
        descriptionKey: 'nav.settingsItems.mediaManagement.description',
        icon: FileCodeCorner,
        keywords: ['naming', 'rename', 'hardlink', 'import', 'files'],
        permission: 'system.settings',
      },
      {
        to: '/settings/quality',
        labelKey: 'nav.settingsItems.quality.label',
        descriptionKey: 'nav.settingsItems.quality.description',
        icon: SlidersHorizontal,
        keywords: ['trash', 'profiles', 'custom formats', '4k', '1080p', 'hdr', 'remux'],
        permission: 'system.settings',
      },
    ],
  },
  {
    id: 'acquisition',
    labelKey: 'nav.settingsGroups.acquisition',
    items: [
      {
        to: '/settings/indexers',
        labelKey: 'nav.settingsItems.indexers.label',
        descriptionKey: 'nav.settingsItems.indexers.description',
        icon: Radio,
        keywords: ['torznab', 'newznab', 'jackett', 'rss', 'torrent', 'usenet', 'tracker'],
        permission: 'system.settings',
      },
      {
        to: '/settings/downloads',
        labelKey: 'nav.settingsItems.downloads.label',
        descriptionKey: 'nav.settingsItems.downloads.description',
        icon: Download,
        keywords: ['qbittorrent', 'transmission', 'deluge', 'sabnzbd', 'nzbget', 'blocklist', 'mappings', 'delay', 'seeding'],
        permission: 'system.settings',
      },
    ],
  },
  {
    id: 'integrations',
    labelKey: 'nav.settingsGroups.integrations',
    items: [
      {
        to: '/settings/media-servers',
        labelKey: 'nav.settingsItems.mediaServers.label',
        descriptionKey: 'nav.settingsItems.mediaServers.description',
        icon: Tv,
        keywords: ['plex', 'jellyfin', 'emby', 'refresh', 'sync', 'connections', 'library'],
        permission: 'system.settings',
      },
      {
        to: '/settings/integrations',
        labelKey: 'nav.settingsItems.integrations.label',
        descriptionKey: 'nav.settingsItems.integrations.description',
        icon: Plug,
        keywords: ['prowlarr', 'recyclarr', 'profilarr', 'radarr', 'sonarr', 'sync', 'apps', 'cross-seed', 'webhook'],
        permission: 'system.settings',
      },
      {
        to: '/settings/metadata',
        labelKey: 'nav.settingsItems.metadata.label',
        descriptionKey: 'nav.settingsItems.metadata.description',
        icon: Database,
        keywords: ['tmdb', 'metadata', 'posters', 'artwork', 'enrichment', 'providers'],
        permission: 'system.settings',
      },
      {
        to: '/settings/notifications',
        labelKey: 'nav.settingsItems.notifications.label',
        descriptionKey: 'nav.settingsItems.notifications.description',
        icon: Bell,
        keywords: ['discord', 'ntfy', 'gotify', 'pushover', 'telegram', 'webhook', 'alerts', 'hmac'],
        permission: 'system.settings',
      },
    ],
  },
  {
    id: 'access',
    labelKey: 'nav.settingsGroups.access',
    items: [
      {
        to: '/settings/auth',
        labelKey: 'nav.settingsItems.auth.label',
        descriptionKey: 'nav.settingsItems.auth.description',
        icon: KeyRound,
        keywords: ['login', 'oidc', 'sso', 'plex', 'jellyfin', 'emby', 'forward', 'authelia', 'authentik'],
        permission: 'system.settings',
      },
      {
        to: '/settings/iam',
        labelKey: 'nav.settingsItems.iam.label',
        descriptionKey: 'nav.settingsItems.iam.description',
        icon: Users,
        keywords: ['permissions', 'rbac', 'admin', 'roles', 'accounts'],
        permission: 'system.users',
      },
      {
        to: '/settings/security',
        labelKey: 'nav.settingsItems.security.label',
        descriptionKey: 'nav.settingsItems.security.description',
        icon: Lock,
        keywords: ['sessions', 'api keys', 'audit', 'tokens'],
      },
    ],
  },
  {
    id: 'system',
    labelKey: 'nav.settingsGroups.system',
    items: [
      {
        to: '/settings/general',
        labelKey: 'nav.settingsItems.general.label',
        descriptionKey: 'nav.settingsItems.general.description',
        icon: Globe,
        keywords: ['general', 'network', 'proxy', 'url', 'domain', 'tunnel', 'tailscale', 'cloudflare', 'trusted', 'headers', 'iframe'],
        permission: 'system.settings',
      },
      {
        to: '/settings/system',
        labelKey: 'nav.settingsItems.system.label',
        descriptionKey: 'nav.settingsItems.system.description',
        icon: Activity,
        keywords: ['logs', 'backups', 'tasks', 'health', 'diagnostics', 'disk', 'storage', 'tls', 'ca', 'database'],
        permission: 'system.settings',
      },
    ],
  },
]

export const LAST_SETTINGS_PATH_KEY = 'marquee.settings.lastPath.v1'

export function findSettingsItem(path: string): {
  group: SettingsNavGroup
  item: SettingsNavItem
} | null {
  for (const group of SETTINGS_NAV_GROUPS) {
    const item = group.items.find((i) => i.to === path)
    if (item) return { group, item }
  }
  return null
}

export function recordLastSettingsPath(path: string): void {
  if (!findSettingsItem(path)) return
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(LAST_SETTINGS_PATH_KEY, path)
    }
  } catch {
    // ignore storage errors
  }
}

export function resolveSettingsEntryPath(hasPermission: (permission: string) => boolean): string {
  try {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem(LAST_SETTINGS_PATH_KEY)
      if (saved) {
        const match = findSettingsItem(saved)
        if (match && (!match.item.permission || hasPermission(match.item.permission))) {
          return match.item.to
        }
      }
    }
  } catch {
    // ignore storage errors
  }

  if (hasPermission('system.settings')) return '/settings/libraries'
  if (hasPermission('system.users')) return '/settings/iam'
  return '/settings/security'
}
