import { describe, expect, it } from 'vitest'
import {
  buildScrubberModel,
  filterLibraryItems,
  formatBytes,
  getGroupKey,
  groupLibraryItems,
  sortLibraryItems,
  type LibraryFilterState,
  type LibraryMediaItem,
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
})
