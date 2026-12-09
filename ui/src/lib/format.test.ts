import { describe, expect, it } from 'vitest'
import { formatDate, formatDateTime, formatNumber, formatRelativeTime, posterThumbUrl } from './format'

describe('locale-aware format helpers', () => {
  it('formats dates and returns empty string for invalid inputs', () => {
    const formatted = formatDate('2026-06-15T12:00:00Z', { year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' }, 'en-US')
    expect(formatted).toContain('2026')
    expect(formatted).toContain('15')
    expect(formatDate('not-a-date')).toBe('')
  })

  it('formats datetimes', () => {
    const formatted = formatDateTime('2026-06-15T14:30:00Z', { year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', timeZone: 'UTC' }, 'en-US')
    expect(formatted).toContain('2026')
    expect(formatted).toContain('30')
    expect(formatDateTime('invalid')).toBe('')
  })

  it('formats numbers using locale grouping', () => {
    expect(formatNumber(1234567, undefined, 'en-US')).toBe('1,234,567')
  })

  it('formats relative times', () => {
    const now = new Date('2026-06-15T12:00:00Z')
    const twoHoursAgo = new Date('2026-06-15T10:00:00Z')
    expect(formatRelativeTime(twoHoursAgo, now, 'en-US')).toBe('2 hours ago')
    expect(formatRelativeTime('invalid', now, 'en-US')).toBe('')
  })

  it('downsizes TMDB w500 poster URLs for grid thumbnails', () => {
    expect(posterThumbUrl('https://image.tmdb.org/t/p/w500/abc123.jpg')).toBe(
      'https://image.tmdb.org/t/p/w342/abc123.jpg',
    )
    expect(posterThumbUrl('https://image.tmdb.org/t/p/w500/abc123.jpg', 'w185')).toBe(
      'https://image.tmdb.org/t/p/w185/abc123.jpg',
    )
    expect(posterThumbUrl('https://example.com/poster.jpg')).toBe('https://example.com/poster.jpg')
    expect(posterThumbUrl(null)).toBeUndefined()
    expect(posterThumbUrl('')).toBeUndefined()
  })
})
