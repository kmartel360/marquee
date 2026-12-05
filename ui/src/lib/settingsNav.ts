import {
  Activity,
  Bell,
  Download,
  FileCode2,
  FolderKanban,
  KeyRound,
  Lock,
  Palette,
  Radio,
  Server,
  SlidersHorizontal,
  Tv,
  Users,
} from 'lucide-vue-next'
import type { Component } from 'vue'

export interface SettingsNavItem {
  to: string
  label: string
  description: string
  icon: Component
  keywords?: string[]
}

export interface SettingsNavGroup {
  id: string
  label: string
  items: SettingsNavItem[]
}

export const SETTINGS_NAV_GROUPS: SettingsNavGroup[] = [
  {
    id: 'media',
    label: 'Media & Libraries',
    items: [
      {
        to: '/settings/libraries',
        label: 'Libraries & Folders',
        description: 'Root folders, media types, TMDB API key, and default quality tiers.',
        icon: FolderKanban,
        keywords: ['tmdb', 'root', 'folders', 'movies', 'tv', 'anime', 'scan'],
      },
      {
        to: '/settings/media-management',
        label: 'Media Management',
        description: 'Naming templates, hardlinks, and file import behavior.',
        icon: FileCode2,
        keywords: ['naming', 'rename', 'hardlink', 'import', 'files'],
      },
      {
        to: '/settings/quality',
        label: 'Quality & Formats',
        description: 'Quality profiles, custom formats, and TRaSH scoring.',
        icon: SlidersHorizontal,
        keywords: ['trash', 'profiles', 'custom formats', '4k', '1080p', 'hdr', 'remux'],
      },
      {
        to: '/settings/media-servers',
        label: 'Media Servers',
        description: 'Connect Plex, Jellyfin, and Emby for automatic library refreshes on import and upgrade.',
        icon: Tv,
        keywords: ['plex', 'jellyfin', 'emby', 'refresh', 'sync', 'connections', 'library'],
      },
    ],
  },
  {
    id: 'acquisition',
    label: 'Acquisition',
    items: [
      {
        to: '/settings/indexers',
        label: 'Indexers',
        description: 'Torznab, Newznab, and indexer search configuration.',
        icon: Radio,
        keywords: ['torznab', 'newznab', 'prowlarr', 'jackett', 'rss', 'torrent', 'usenet'],
      },
      {
        to: '/settings/downloads',
        label: 'Download Clients',
        description: 'qBittorrent, Transmission, Deluge, SABnzbd, NZBGet, live queue, and remote path mappings.',
        icon: Download,
        keywords: ['qbittorrent', 'transmission', 'deluge', 'sabnzbd', 'nzbget', 'queue', 'blocklist', 'mappings'],
      },
    ],
  },
  {
    id: 'access',
    label: 'Access & Identity',
    items: [
      {
        to: '/settings/auth',
        label: 'Authentication',
        description: 'Local password login, OIDC, Plex PIN OAuth, Jellyfin/Emby, and Forward-Auth.',
        icon: KeyRound,
        keywords: ['login', 'oidc', 'sso', 'plex', 'jellyfin', 'emby', 'forward', 'authelia', 'authentik'],
      },
      {
        to: '/settings/iam',
        label: 'Users & Roles',
        description: 'User accounts, built-in and custom roles, and permission overrides.',
        icon: Users,
        keywords: ['permissions', 'rbac', 'admin', 'roles', 'accounts', 'quotas'],
      },
      {
        to: '/settings/security',
        label: 'Security & Audit',
        description: 'Active sessions, scoped API keys, and audit logs.',
        icon: Lock,
        keywords: ['sessions', 'api keys', 'audit', 'tokens'],
      },
    ],
  },
  {
    id: 'system',
    label: 'System',
    items: [
      {
        to: '/settings/appearance',
        label: 'Appearance',
        description: 'Color themes, dark and light mode, and corner radius preferences.',
        icon: Palette,
        keywords: ['theme', 'dark', 'light', 'color', 'radius', 'appearance', 'oled', 'amber'],
      },
      {
        to: '/settings/notifications',
        label: 'Notifications & Webhooks',
        description: 'Discord, ntfy, Gotify, Pushover, Telegram, and signed outbound webhooks.',
        icon: Bell,
        keywords: ['discord', 'ntfy', 'gotify', 'pushover', 'telegram', 'webhook', 'alerts', 'hmac'],
      },
      {
        to: '/settings/general',
        label: 'General & Proxy',
        description: 'Public URL, base path, trusted reverse proxies, and outbound CA certs.',
        icon: Server,
        keywords: ['proxy', 'url', 'trusted', 'tls', 'ca', 'headers'],
      },
      {
        to: '/settings/system',
        label: 'System & Diagnostics',
        description: 'Background tasks, backups, live logs, and server health.',
        icon: Activity,
        keywords: ['logs', 'backups', 'tasks', 'health', 'diagnostics'],
      },
    ],
  },
]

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
