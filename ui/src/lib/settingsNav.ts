import {
  Activity,
  Bell,
  Database,
  Download,
  FileCode2,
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
        description: 'Root folders, virtual libraries, media types, and default quality tiers.',
        icon: FolderKanban,
        keywords: ['root', 'folders', 'movies', 'tv', 'anime', 'scan', 'virtual'],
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
    ],
  },
  {
    id: 'acquisition',
    label: 'Acquisition',
    items: [
      {
        to: '/settings/indexers',
        label: 'Indexers',
        description: 'Torznab, Newznab, tracker rules, and interactive test search.',
        icon: Radio,
        keywords: ['torznab', 'newznab', 'jackett', 'rss', 'torrent', 'usenet', 'tracker'],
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
    id: 'integrations',
    label: 'Integrations',
    items: [
      {
        to: '/settings/media-servers',
        label: 'Media Servers',
        description: 'Connect Plex, Jellyfin, and Emby for automatic library refreshes on import and upgrade.',
        icon: Tv,
        keywords: ['plex', 'jellyfin', 'emby', 'refresh', 'sync', 'connections', 'library'],
      },
      {
        to: '/settings/integrations',
        label: 'Prowlarr & External Apps',
        description: 'Prowlarr indexer/client sync and Radarr/Sonarr v3 compatibility for Recyclarr, Profilarr, and Seerr.',
        icon: Plug,
        keywords: ['prowlarr', 'recyclarr', 'profilarr', 'seerr', 'overseerr', 'radarr', 'sonarr', 'sync', 'apps'],
      },
      {
        to: '/settings/metadata',
        label: 'Metadata Providers',
        description: 'Configure TMDB API keys and external metadata enrichment providers.',
        icon: Database,
        keywords: ['tmdb', 'metadata', 'posters', 'artwork', 'enrichment', 'providers'],
      },
      {
        to: '/settings/notifications',
        label: 'Notifications & Webhooks',
        description: 'Discord, ntfy, Gotify, Pushover, Telegram, and signed outbound webhooks.',
        icon: Bell,
        keywords: ['discord', 'ntfy', 'gotify', 'pushover', 'telegram', 'webhook', 'alerts', 'hmac'],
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
      {
        to: '/settings/general',
        label: 'Network & URLs',
        description: 'Public URL, base path, reverse proxy / tunnel trust, iframe embedding, and CA certs.',
        icon: Globe,
        keywords: ['general', 'network', 'proxy', 'url', 'domain', 'tunnel', 'tailscale', 'cloudflare', 'trusted', 'tls', 'ca', 'headers'],
      },
    ],
  },
  {
    id: 'system',
    label: 'System',
    items: [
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
