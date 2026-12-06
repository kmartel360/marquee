import { describe, expect, it } from 'vitest'
import {
  buildScrubberModel,
  filterLibraryItems,
  formatBytes,
  getCutoffUnmetVersions,
  getGroupKey,
  getMissingMonitoredVersions,
  groupLibraryItems,
  hasMissingMonitoredVersion,
  isItemCutoffUnmet,
  isItemMissing,
  sortLibraryItems,
  summarizeRootFolderSpace,
  type LibraryFilterState,
  type LibraryMediaItem,
  type LibraryRootFolder,
} from './libraryView'

const emptyFilters: LibraryFilterState = {
  genre: '',
  status: '',
  quality: '',
  contentRating: '',
  multiVersion: false,
  seriesStatus: '',
}

const nowMs = Date.parse('2026-12-05T12:00:00Z')

const sampleItems: LibraryMediaItem[] = [
  {
    id: '1',
    media_type: 'movies',
    title: 'The Dark Knight',
    sort_title: 'Dark Knight',
    year: 2008,
    overview: 'Batman faces the Joker.',
    poster_url: null,
    runtime_mins: 152,
    genres: ['Action', 'Crime'],
    content_rating: 'PG-13',
    status: 'released',
    created_at: '2026-12-04T10:00:00Z',
    versions: [
      {
        id: 'v1',
        library_id: 'lib1',
        label: '4K Remux',
        monitored: true,
        cutoff_met: true,
        total_size_bytes: 68 * 1024 ** 3,
        files: [{ id: 'f1', size_bytes: 68 * 1024 ** 3, resolution: '2160p', hdr_format: 'HDR10' }],
      },
      {
        id: 'v2',
        library_id: 'lib2',
        label: '1080p',
        monitored: true,
        cutoff_met: true,
        total_size_bytes: 12 * 1024 ** 3,
        files: [{ id: 'f2', size_bytes: 12 * 1024 ** 3, resolution: '1080p', hdr_format: null }],
      },
    ],
  },
  {
    id: '2',
    media_type: 'movies',
    title: 'Alien',
    sort_title: 'Alien',
    year: 1979,
    overview: 'In space no one can hear you scream.',
    poster_url: null,
    runtime_mins: 117,
    genres: ['Sci-Fi', 'Thriller'],
    content_rating: 'R',
    status: 'released',
    created_at: '2026-01-10T10:00:00Z',
    versions: [
      {
        id: 'v3',
        library_id: 'lib1',
        label: '1080p',
        monitored: false,
        cutoff_met: true,
        total_size_bytes: 14 * 1024 ** 3,
        files: [{ id: 'f3', size_bytes: 14 * 1024 ** 3, resolution: '1080p', hdr_format: null }],
      },
    ],
  },
  {
    id: '3',
    media_type: 'movies',
    title: 'Dune: Part Two',
    sort_title: 'Dune: Part Two',
    year: 2024,
    overview: 'Paul unites with the Fremen.',
    poster_url: null,
    runtime_mins: 166,
    genres: ['Sci-Fi', 'Action'],
    content_rating: 'PG-13',
    status: 'released',
    created_at: '2026-11-28T10:00:00Z',
    versions: [
      {
        id: 'v4',
        library_id: 'lib1',
        label: '4K Target',
        monitored: true,
        cutoff_met: false,
        total_size_bytes: 0,
        files: [],
      },
    ],
  },
]

describe('libraryView helpers', () => {
  it('groups by A-Z ignoring leading articles and builds full A-Z scrubber', () => {
    const sorted = sortLibraryItems(sampleItems, 'title', 'asc')
    expect(sorted.map((i) => i.title)).toEqual(['Alien', 'The Dark Knight', 'Dune: Part Two'])

    const groups = groupLibraryItems(sorted, 'title', nowMs)
    expect(groups.map((g) => g.key)).toEqual(['A', 'D'])
    expect(groups[1].items).toHaveLength(2)

    const scrubber = buildScrubberModel('title', 'asc', groups)
    expect(scrubber.label).toBe('A–Z')
    expect(scrubber.ticks).toHaveLength(27)
    expect(scrubber.ticks.find((t) => t.key === 'D')?.active).toBe(true)
    expect(scrubber.ticks.find((t) => t.key === 'Z')?.active).toBe(false)
  })

  it('groups recent years individually and older years by decade', () => {
    expect(getGroupKey(sampleItems[2], 'year', nowMs)).toBe('2024')
    expect(getGroupKey(sampleItems[0], 'year', nowMs)).toBe('2000s')
    expect(getGroupKey(sampleItems[1], 'year', nowMs)).toBe('1970s')
  })

  it('filters by multi-version, missing, and 4K/HDR', () => {
    expect(filterLibraryItems(sampleItems, '', { ...emptyFilters, multiVersion: true })).toHaveLength(1)
    expect(filterLibraryItems(sampleItems, '', { ...emptyFilters, status: 'missing' }).map((i) => i.id)).toEqual(['3'])
    expect(filterLibraryItems(sampleItems, '', { ...emptyFilters, quality: '4K' }).map((i) => i.id)).toEqual(['1'])
    expect(filterLibraryItems(sampleItems, '', { ...emptyFilters, quality: 'HDR' }).map((i) => i.id)).toEqual(['1'])
  })

  it('formats byte sizes cleanly', () => {
    expect(formatBytes(0)).toBe('0 B')
    expect(formatBytes(68 * 1024 ** 3)).toBe('68.0 GB')
    expect(formatBytes(1.5 * 1024 ** 4)).toBe('1.5 TB')
  })

  it('does not flag missing 4K or edition versions as upgrades', () => {
    const withEmpty4k: LibraryMediaItem = {
      id: '4',
      media_type: 'movies',
      title: 'Blade Runner 2049',
      year: 2017,
      overview: null,
      poster_url: null,
      runtime_mins: 164,
      genres: ['Sci-Fi'],
      content_rating: 'R',
      status: 'released',
      versions: [
        {
          id: 'v-1080',
          library_id: 'lib1',
          label: '1080p',
          monitored: true,
          cutoff_met: true,
          total_size_bytes: 15 * 1024 ** 3,
          files: [{ id: 'f-1080', size_bytes: 15 * 1024 ** 3, resolution: '1080p', hdr_format: null }],
        },
        {
          id: 'v-4k',
          library_id: 'lib1',
          label: '4K',
          monitored: true,
          cutoff_met: false,
          total_size_bytes: 0,
          files: [],
        },
      ],
    }

    const withEmptyEdition: LibraryMediaItem = {
      ...withEmpty4k,
      id: '5',
      title: 'The Lord of the Rings',
      versions: [
        withEmpty4k.versions[0],
        {
          id: 'v-ext',
          library_id: 'lib1',
          label: '1080p',
          edition: 'Extended Cut',
          monitored: true,
          cutoff_met: false,
          total_size_bytes: 0,
          files: [],
        },
      ],
    }

    const withRealUpgrade: LibraryMediaItem = {
      ...withEmpty4k,
      id: '6',
      title: 'Interstellar',
      versions: [
        {
          id: 'v-1080-low',
          library_id: 'lib1',
          label: '1080p',
          monitored: true,
          cutoff_met: false,
          total_size_bytes: 4 * 1024 ** 3,
          files: [{ id: 'f-low', size_bytes: 4 * 1024 ** 3, resolution: '720p', hdr_format: null }],
        },
        {
          id: 'v-4k-met',
          library_id: 'lib1',
          label: '4K',
          monitored: true,
          cutoff_met: true,
          total_size_bytes: 60 * 1024 ** 3,
          files: [{ id: 'f-4k', size_bytes: 60 * 1024 ** 3, resolution: '2160p', hdr_format: 'HDR10' }],
        },
      ],
    }

    // Empty 4K version: missing, NOT upgrade
    expect(isItemCutoffUnmet(withEmpty4k)).toBe(false)
    expect(isItemMissing(withEmpty4k)).toBe(false)
    expect(hasMissingMonitoredVersion(withEmpty4k)).toBe(true)
    expect(getMissingMonitoredVersions(withEmpty4k).map((v) => v.id)).toEqual(['v-4k'])

    // Empty Extended Cut version: missing, NOT upgrade
    expect(isItemCutoffUnmet(withEmptyEdition)).toBe(false)
    expect(hasMissingMonitoredVersion(withEmptyEdition)).toBe(true)
    expect(getMissingMonitoredVersions(withEmptyEdition).map((v) => v.id)).toEqual(['v-ext'])

    // Single-version missing item (sampleItems[2]) is also NOT an upgrade
    expect(isItemCutoffUnmet(sampleItems[2])).toBe(false)

    // Real upgrade on disk IS flagged, and only the cutoff-unmet version is returned
    expect(isItemCutoffUnmet(withRealUpgrade)).toBe(true)
    expect(getCutoffUnmetVersions(withRealUpgrade).map((v) => v.id)).toEqual(['v-1080-low'])

    const all = [withEmpty4k, withEmptyEdition, withRealUpgrade]
    expect(filterLibraryItems(all, '', { ...emptyFilters, status: 'cutoff_unmet' }).map((i) => i.id)).toEqual(['6'])
    expect(filterLibraryItems(all, '', { ...emptyFilters, status: 'missing' }).map((i) => i.id)).toEqual(['4', '5'])
  })

  it('deduplicates shared volumes when summarizing root folder disk space', () => {
    const tb = 1024 ** 4
    const folders: LibraryRootFolder[] = [
      {
        id: 'rf1',
        path: '/data/media/movies',
        is_default: true,
        health: {
          path: '/data/media/movies',
          exists: true,
          is_dir: true,
          readable: true,
          writable: true,
          free_bytes: 4 * tb,
          total_bytes: 16 * tb,
          device_id: 42,
        },
      },
      {
        id: 'rf2',
        path: '/data/media/tv',
        is_default: true,
        health: {
          path: '/data/media/tv',
          exists: true,
          is_dir: true,
          readable: true,
          writable: true,
          free_bytes: 4 * tb,
          total_bytes: 16 * tb,
          device_id: 42,
        },
      },
      {
        id: 'rf3',
        path: '/mnt/nvme/4k',
        is_default: false,
        health: {
          path: '/mnt/nvme/4k',
          exists: true,
          is_dir: true,
          readable: true,
          writable: true,
          free_bytes: 1 * tb,
          total_bytes: 4 * tb,
          device_id: 99,
        },
      },
      {
        id: 'rf4',
        path: '/missing/folder',
        is_default: false,
        health: {
          path: '/missing/folder',
          exists: false,
          is_dir: false,
          readable: false,
          writable: false,
          free_bytes: null,
          total_bytes: null,
          device_id: null,
        },
      },
    ]

    const summary = summarizeRootFolderSpace(folders)
    expect(summary).toEqual({
      freeBytes: 5 * tb,
      totalBytes: 20 * tb,
      usedBytes: 15 * tb,
      usedPct: 75,
      volumeCount: 2,
    })

    expect(summarizeRootFolderSpace([folders[3]])).toBeNull()
  })

  it('deduplicates Windows drive roots when device_id is unavailable', () => {
    const gb = 1024 ** 3
    const folders: LibraryRootFolder[] = [
      {
        id: 'w1',
        path: 'D:\\Media\\Movies',
        is_default: true,
        health: {
          path: 'D:\\Media\\Movies',
          exists: true,
          is_dir: true,
          readable: true,
          writable: true,
          free_bytes: 200 * gb,
          total_bytes: 1000 * gb,
          device_id: null,
        },
      },
      {
        id: 'w2',
        path: 'd:\\Media\\TV',
        is_default: true,
        health: {
          path: 'd:\\Media\\TV',
          exists: true,
          is_dir: true,
          readable: true,
          writable: true,
          free_bytes: 200 * gb,
          total_bytes: 1000 * gb,
          device_id: null,
        },
      },
    ]

    const summary = summarizeRootFolderSpace(folders)
    expect(summary).toEqual({
      freeBytes: 200 * gb,
      totalBytes: 1000 * gb,
      usedBytes: 800 * gb,
      usedPct: 80,
      volumeCount: 1,
    })
  })
})
